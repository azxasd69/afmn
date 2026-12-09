//! Передача артефакта по HTTP Range: куски, докачка, повтор, смена источника.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use afm_core::chunk;
use afm_core::cid as cid_mod;
use afm_core::manifest;
use afm_core::store::Node;
use anyhow::{anyhow, Result};
use serde_json::{json, Value};

use crate::{flag, flags, home, httpc};

const RETRIES: usize = 3;
const PAUSE: Duration = Duration::from_millis(250);
const DEFAULT_SOURCE: &str = "https://afmn.tech";

/// `afm pull`: манифест по CID, блоб кусками по Range, проверка и запись в узел.
pub fn cmd_pull(args: &[String]) -> Result<()> {
    let manifest_cid = args
        .iter()
        .find(|item| !item.starts_with("--") && !item.contains('/') && !item.contains('='))
        .ok_or_else(|| anyhow!("нужен CID манифеста"))?
        .to_string();
    let mut sources: Vec<String> = flags(args, "--from")
        .into_iter()
        .map(|item| item.trim_end_matches('/').to_string())
        .filter(|item| !item.is_empty())
        .collect();
    if sources.is_empty() {
        sources.push(DEFAULT_SOURCE.to_string());
    }
    let out = flag(args, "--out").map(PathBuf::from);
    let home_dir = home(args);

    let (raw, value) = fetch_manifest(&sources, &manifest_cid)?;
    let artifact = value["artifact"]
        .as_str()
        .ok_or_else(|| anyhow!("в манифесте нет artifact"))?
        .to_string();
    let size = value["size"]
        .as_u64()
        .ok_or_else(|| anyhow!("в манифесте нет size"))?;
    let root = value["chunk_root"]
        .as_str()
        .ok_or_else(|| anyhow!("в манифесте нет chunk_root"))?
        .to_string();
    let chunk_size = value
        .get("chunk_size")
        .and_then(Value::as_u64)
        .unwrap_or(chunk::CHUNK_SIZE as u64);
    if chunk_size != chunk::CHUNK_SIZE as u64 {
        return Err(anyhow!(
            "chunk_size {chunk_size} не поддержан: ядро считает куски по {}",
            chunk::CHUNK_SIZE
        ));
    }
    let part = match &out {
        Some(path) => PathBuf::from(format!("{}.part", path.display())),
        None => home_dir.join("tmp").join(format!("{artifact}.part")),
    };
    let resumed = fs::metadata(&part).map(|item| item.len()).unwrap_or(0);
    if args.iter().any(|item| item == "--no-resume") && resumed > 0 {
        fs::write(&part, b"")?;
    }

    pull_blob(&sources, &artifact, size, chunk_size as usize, &root, &part)?;

    fs::create_dir_all(home_dir.join("manifests"))?;
    let node = Node::new(&home_dir);
    fs::write(
        home_dir
            .join("manifests")
            .join(format!("{manifest_cid}.json")),
        &raw,
    )?;
    node.save_blob_file(&part, &artifact)?;
    if let Some(path) = &out {
        fs::copy(node.blob_path(&artifact), path)?;
    }
    let _ = fs::remove_file(&part);

    let name = value["name"].as_str().unwrap_or("").to_string();
    let version = value["version"].as_str().unwrap_or("").to_string();
    let license = value["license"].as_str().unwrap_or("").to_string();
    if args.iter().any(|item| item == "--json") {
        let report = json!({
            "manifest": manifest_cid,
            "artifact": artifact,
            "name": name,
            "version": version,
            "license": license,
            "size": size,
            "chunk_root": root,
            "signature": "ok",
            "resumed_from": resumed,
            "sources": sources,
            "home": home_dir.display().to_string(),
            "out": out.as_ref().map(|path| path.display().to_string()),
        });
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    println!("{name} {version} ({license})");
    println!("artifact: {artifact}");
    println!("размер: {size}, chunk_root: {root}");
    println!(
        "подпись: ok, каталог: {}, докачано с {resumed} байт",
        home_dir.display()
    );
    if let Some(path) = &out {
        println!("файл: {}", path.display());
    }
    println!(
        "прочитать: afm cat {artifact} --home {}",
        home_dir.display()
    );
    Ok(())
}

/// Берёт манифест с первого источника, где он сходится по CID и подписи.
fn fetch_manifest(sources: &[String], cid: &str) -> Result<(Vec<u8>, Value)> {
    let mut last = String::from("нет источников");
    for base in sources {
        let url = format!("{base}/v0.1/manifest/{cid}");
        match httpc::request("GET", &url, &[], None) {
            Ok(response) if (200..300).contains(&response.status) => {
                match serde_json::from_slice::<Value>(&response.body) {
                    Ok(value) => match manifest::verify(&value) {
                        Ok(computed) if computed == cid => return Ok((response.body, value)),
                        Ok(computed) => last = format!("{url}: CID {computed} вместо {cid}"),
                        Err(error) => last = format!("{url}: проверка: {error}"),
                    },
                    Err(error) => last = format!("{url}: JSON: {error}"),
                }
            }
            Ok(response) => last = format!("{url}: HTTP {}", response.status),
            Err(error) => last = format!("{url}: {error}"),
        }
    }
    Err(anyhow!("манифест не получен: {last}"))
}

struct Completion {
    digest: [u8; 32],
    root: [u8; 32],
    size: u64,
}

/// Качает блоб с докачкой. При несовпадении проверки повторяет с нуля один раз.
fn pull_blob(
    sources: &[String],
    artifact: &str,
    size: u64,
    chunk_size: usize,
    root: &str,
    part: &Path,
) -> Result<Completion> {
    let mut restarted = false;
    loop {
        let resumed = fs::metadata(part).map(|item| item.len()).unwrap_or(0);
        let done = download(sources, artifact, size, chunk_size, part)?;
        match verify(&done, artifact, size, root) {
            Ok(()) => return Ok(done),
            Err(error) => {
                if resumed > 0 && !restarted {
                    fs::write(part, b"")?;
                    restarted = true;
                    continue;
                }
                return Err(error);
            }
        }
    }
}

/// Скачивает недостающие куски по Range, считая хеши по мере записи.
fn download(
    sources: &[String],
    artifact: &str,
    size: u64,
    chunk_size: usize,
    part: &Path,
) -> Result<Completion> {
    if let Some(parent) = part.parent() {
        fs::create_dir_all(parent)?;
    }
    let existing = fs::metadata(part).map(|item| item.len()).unwrap_or(0);
    let mut offset = if existing > size {
        fs::write(part, b"")?;
        0
    } else {
        existing
    };
    let mut file = Some(OpenOptions::new().create(true).append(true).open(part)?);
    let mut chunker = chunk::StreamChunker::new();
    if offset > 0 {
        let mut prefix = fs::File::open(part)?;
        let mut buffer = [0u8; 65_536];
        loop {
            let count = prefix.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            chunker.update(&buffer[..count]);
        }
    }
    let mut failures: Vec<String> = Vec::new();
    while offset < size {
        let end = (offset + chunk_size as u64).min(size);
        let mut written = false;
        'attempts: for attempt in 0..RETRIES {
            for base in sources {
                let url = format!("{base}/blob/{artifact}");
                let range = format!("bytes={offset}-{}", end - 1);
                match httpc::request("GET", &url, &[("Range".to_string(), range)], None) {
                    Ok(response) if response.status == 206 => {
                        if response.body.is_empty() {
                            failures.push(format!("{url}: пустой кусок {offset}"));
                            continue;
                        }
                        let take = response.body.len().min((size - offset) as usize);
                        let handle = file
                            .as_mut()
                            .ok_or_else(|| anyhow!("поток записи закрыт"))?;
                        handle.write_all(&response.body[..take])?;
                        handle.flush()?;
                        chunker.update(&response.body[..take]);
                        offset += take as u64;
                        written = true;
                        break 'attempts;
                    }
                    Ok(response) if response.status == 200 => {
                        if response.body.len() as u64 == size {
                            drop(file.take());
                            fs::write(part, &response.body)?;
                            let mut whole = chunk::StreamChunker::new();
                            whole.update(&response.body);
                            let (digest, root, size) = whole.finish();
                            return Ok(Completion { digest, root, size });
                        }
                        failures.push(format!(
                            "{url}: Range не поддержан, ответ 200 на {} байт",
                            response.body.len()
                        ));
                    }
                    Ok(response) => failures.push(format!("{url}: HTTP {}", response.status)),
                    Err(error) => failures.push(format!("{url}: {error}")),
                }
            }
            if !written && attempt + 1 < RETRIES {
                std::thread::sleep(PAUSE);
            }
        }
        if !written {
            let last = failures.pop().unwrap_or_else(|| "нет ответа".to_string());
            return Err(anyhow!("кусок {offset} не получен: {last}"));
        }
    }
    let (digest, root, size) = chunker.finish();
    Ok(Completion { digest, root, size })
}

/// Сверяет размер, CID байтов и корень дерева кусков.
fn verify(done: &Completion, artifact: &str, size: u64, root: &str) -> Result<()> {
    if done.size != size {
        return Err(anyhow!(
            "размер не совпал: получено {}, ожидалось {size}",
            done.size
        ));
    }
    let actual_cid = cid_mod::cid_raw_from_sha256(&done.digest);
    if actual_cid != artifact {
        return Err(anyhow!(
            "CID байтов не совпал: {actual_cid} вместо {artifact}"
        ));
    }
    let actual_root = hex::encode(done.root);
    if actual_root != root {
        return Err(anyhow!("chunk_root не совпал: {actual_root} вместо {root}"));
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    struct Server {
        base: String,
        stop: Arc<AtomicBool>,
        starts: Arc<Mutex<Vec<u64>>>,
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
        }
    }

    fn serve(data: Vec<u8>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let starts = Arc::new(Mutex::new(Vec::new()));
        let shared = Arc::new(data);
        let (flag_stop, log) = (stop.clone(), starts.clone());
        std::thread::spawn(move || {
            while !flag_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let data = shared.clone();
                        let log = log.clone();
                        std::thread::spawn(move || {
                            let mut buffer = [0u8; 4096];
                            let count = stream.read(&mut buffer).unwrap_or(0);
                            let request = String::from_utf8_lossy(&buffer[..count]).to_string();
                            let range = request.lines().find_map(|line| {
                                let rest = line.strip_prefix("Range: bytes=")?;
                                let (first, last) = rest.split_once('-')?;
                                Some((
                                    first.trim().parse::<usize>().ok()?,
                                    last.trim().parse::<usize>().ok()?,
                                ))
                            });
                            let (start, last) = range.unwrap_or((0, data.len().saturating_sub(1)));
                            log.lock().unwrap().push(start as u64);
                            let body = &data[start.min(data.len())..(last + 1).min(data.len())];
                            let head = format!(
                                "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = stream.write_all(head.as_bytes());
                            let _ = stream.write_all(body);
                        });
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Server {
            base: format!("http://{address}"),
            stop,
            starts,
        }
    }

    fn part_path(tag: &str) -> PathBuf {
        let name = format!(
            "afm-transfer-{}-{}-{}.part",
            std::process::id(),
            tag,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        std::env::temp_dir().join(name)
    }

    fn sample(size: usize) -> Vec<u8> {
        (0..size).map(|index| (index % 251) as u8).collect()
    }

    fn assert_complete(done: &Completion, data: &[u8], part: &Path) {
        assert_eq!(done.size, data.len() as u64);
        assert_eq!(
            cid_mod::cid_raw_from_sha256(&done.digest),
            cid_mod::cid_raw(data)
        );
        assert_eq!(hex::encode(done.root), chunk::root_hex(data));
        assert_eq!(fs::read(part).unwrap(), data);
    }

    #[test]
    fn downloads_by_ranges() {
        let data = sample(700_000);
        let server = serve(data.clone());
        let part = part_path("ranges");
        let got = download(
            std::slice::from_ref(&server.base),
            "cid",
            data.len() as u64,
            262_144,
            &part,
        )
        .unwrap();
        assert_complete(&got, &data, &part);
        assert_eq!(*server.starts.lock().unwrap(), vec![0, 262_144, 524_288]);
        let _ = fs::remove_file(part);
    }

    #[test]
    fn resumes_from_partial_file() {
        let data = sample(700_000);
        let server = serve(data.clone());
        let part = part_path("resume");
        fs::write(&part, &data[..262_144]).unwrap();
        let got = download(
            std::slice::from_ref(&server.base),
            "cid",
            data.len() as u64,
            262_144,
            &part,
        )
        .unwrap();
        assert_complete(&got, &data, &part);
        assert_eq!(*server.starts.lock().unwrap(), vec![262_144, 524_288]);
        let _ = fs::remove_file(part);
    }

    #[test]
    fn falls_back_to_next_source() {
        let data = sample(300_000);
        let server = serve(data.clone());
        let dead = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            format!("http://{}", listener.local_addr().unwrap())
        };
        let part = part_path("fallback");
        let got = download(
            &[dead, server.base.clone()],
            "cid",
            data.len() as u64,
            262_144,
            &part,
        )
        .unwrap();
        assert_complete(&got, &data, &part);
        let _ = fs::remove_file(part);
    }

    #[test]
    fn restarts_after_broken_prefix() {
        let data = sample(400_000);
        let server = serve(data.clone());
        let part = part_path("restart");
        fs::write(&part, vec![0u8; 262_144]).unwrap();
        let root = chunk::root_hex(&data);
        let got = pull_blob(
            std::slice::from_ref(&server.base),
            &cid_mod::cid_raw(&data),
            data.len() as u64,
            262_144,
            &root,
            &part,
        )
        .unwrap();
        assert_complete(&got, &data, &part);
        assert_eq!(*server.starts.lock().unwrap(), vec![262_144, 0, 262_144]);
        let _ = fs::remove_file(part);
    }
}

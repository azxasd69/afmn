mod httpc;
mod ipfs;
mod matrix_cmd;
mod nostr_cmd;
mod p2p;
mod push_cmd;
mod transfer;

use std::io::{Read, Write};
use std::net::ToSocketAddrs;
use std::path::{Path, PathBuf};

use afm_core::chunk;
use afm_core::cid as cid_mod;
use afm_core::crypto;
use afm_core::dht;
use afm_core::discovery;
use afm_core::index::{self, Query};
use afm_core::manifest::{self, Meta};
use afm_core::snapshot;
use afm_core::store::Node;
use afm_core::util::now_rfc3339;
use anyhow::{anyhow, Result};
use serde_json::Value;

fn main() {
    if let Err(error) = run() {
        eprintln!("ошибка: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first() else {
        usage();
        return Ok(());
    };
    let rest = &args[1..];
    match command.as_str() {
        "init" => cmd_init(rest),
        "publish" => cmd_publish(rest),
        "verify" => cmd_verify(rest),
        "cid" => cmd_cid(rest),
        "cat" => cmd_cat(rest),
        "fetch" => cmd_cat(rest),
        "pull" => transfer::cmd_pull(rest),
        "list" => cmd_list(rest),
        "search" => cmd_search(rest),
        "provider" => cmd_provider(rest),
        "check-provider" => cmd_check_provider(rest),
        "snapshot" => cmd_snapshot(rest),
        "check-snapshot" => cmd_check_snapshot(rest),
        "dht-ping" => cmd_dht_ping(rest),
        "dht-get" => cmd_dht_get(rest),
        "dht-announce" => cmd_dht_announce(rest),
        "conform" => cmd_conform(rest),
        "merge" => cmd_merge(rest),
        "id" => cmd_id(rest),
        "nostr-key" => nostr_cmd::cmd_nostr_key(rest),
        "nostr-announce" => nostr_cmd::cmd_nostr_announce(rest),
        "nostr-find" => nostr_cmd::cmd_nostr_find(rest),
        "nostr-watch" => nostr_cmd::cmd_nostr_watch(rest),
        "nostr-import" => nostr_cmd::cmd_nostr_import(rest),
        "ipfs-provide" => cmd_ipfs_provide(rest),
        "ipfs-find" => cmd_ipfs_find(rest),
        "resolve" => cmd_resolve(rest),
        "matrix-register" => matrix_cmd::cmd_matrix_register(rest),
        "matrix-login" => matrix_cmd::cmd_matrix_login(rest),
        "matrix-room" => matrix_cmd::cmd_matrix_room(rest),
        "matrix-announce" => matrix_cmd::cmd_matrix_announce(rest),
        "matrix-find" => matrix_cmd::cmd_matrix_find(rest),
        "matrix-import" => matrix_cmd::cmd_matrix_import(rest),
        "push" => push_cmd::cmd_push(rest),
        "p2p-serve" => cmd_p2p_serve(rest),
        "p2p-send" => cmd_p2p_send(rest),
        "help" | "--help" | "-h" => {
            usage();
            Ok(())
        }
        other => Err(anyhow!("неизвестная команда: {other}")),
    }
}

fn usage() {
    println!("afm 0.1 - локальный узел AFMN");
    println!();
    println!("  afm init [--home DIR]");
    println!("  afm publish FILE [--kind TYPE] [--name NAME] [--version V] [--license L]");
    println!("                 [--description TEXT] [--tags a,b] [--media-type MIME] [--home DIR]");
    println!("  afm verify FILE | --cid CID [--home DIR]");
    println!("  afm cid FILE [--json]");
    println!("  afm cat CID [--out FILE] [--home DIR]");
    println!("  afm fetch CID [--out FILE] [--home DIR]");
    println!("  afm pull CID [--from URL] [--out FILE] [--no-resume] [--json] [--home DIR]");
    println!("  afm list [--home DIR]");
    println!("  afm search [TEXT] [--kind T] [--tag T] [--author DID] [--license L] [--limit N] [--home DIR]");
    println!("  afm provider CID --transport URL [--transport URL] [--ttl SECONDS] [--home DIR]");
    println!("  afm check-provider FILE");
    println!("  afm snapshot [--ttl SECONDS] [--home DIR]");
    println!("  afm check-snapshot FILE");
    println!("  afm dht-ping [--node HOST:PORT]");
    println!("  afm dht-get CID");
    println!("  afm dht-announce CID --port PORT");
    println!("  afm conform [--vectors DIR]");
    println!("  afm merge URL|FILE [URL|FILE ...] [--kind T] [--tag T] [--limit N]");
    println!("  afm id [--home DIR]");
    println!("  afm nostr-key [--home DIR]");
    println!("  afm nostr-announce CID --relay URL [--relay URL] [--home DIR]");
    println!("  afm nostr-find --relay URL [--cid CID] [--tag TAG] [--author HEX] [--limit N]");
    println!("  afm nostr-watch --relay URL [--tag TAG] [--seconds N]");
    println!("  afm ipfs-provide CID [--listen ADDR] [--peer ADDR] [--bootstrap] [--seconds N]");
    println!("  afm ipfs-find CID [--peer ADDR] [--bootstrap] [--seconds N]");
    println!("  afm resolve CID [--peer ADDR] [--bootstrap] [--no-bt|--no-ipfs] [--seconds N]");
    println!("  afm push CID --indexer URL --token-file F");
    println!("  afm matrix-register --homeserver URL --user U --password P --token-file F");
    println!("  afm matrix-login --homeserver URL --user U --password P");
    println!("  afm matrix-room [--alias afmn] | --join ROOM");
    println!("  afm matrix-announce CID [--room ROOM]");
    println!("  afm matrix-find [--kind K] [--tag T] [--author DID] [--limit N]");
    println!("  afm matrix-import [--room ROOM] [--limit N]");
    println!("  afm p2p-serve --listen ADDR [--listen ADDR] [--home DIR] [--seconds N]");
    println!("  afm p2p-send CID --peer ADDR [--home DIR] [--seconds N]");
    println!("  afm nostr-import --relay URL --indexer URL [--source URL]");
    println!("                    [--cid CID] [--tag TAG] [--token T | --token-file F] [--blob] [--dry-run]");
}

fn home(args: &[String]) -> PathBuf {
    flag(args, "--home")
        .map(PathBuf::from)
        .unwrap_or_else(Node::default_home)
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|item| item == name)
        .and_then(|index| args.get(index + 1))
        .map(String::as_str)
}

fn cmd_init(args: &[String]) -> Result<()> {
    let node = Node::new(home(args));
    let did = node.init()?;
    println!("каталог: {}", node.home().display());
    println!("DID: {did}");
    Ok(())
}

fn cmd_id(args: &[String]) -> Result<()> {
    let node = Node::new(home(args));
    println!("{}", node.did()?);
    Ok(())
}

fn cmd_publish(args: &[String]) -> Result<()> {
    let path = args
        .first()
        .filter(|item| !item.starts_with("--"))
        .ok_or_else(|| anyhow!("нужен путь к файлу"))?;
    let node = Node::new(home(args));
    let mut file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    let default_name = Path::new(path)
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("artifact")
        .to_string();
    let meta = Meta {
        kind: flag(args, "--kind").unwrap_or("document").to_string(),
        name: flag(args, "--name").unwrap_or(&default_name).to_string(),
        version: flag(args, "--version").unwrap_or("0.1.0").to_string(),
        license: flag(args, "--license").unwrap_or("unknown").to_string(),
        description: flag(args, "--description").map(str::to_string),
        tags: flag(args, "--tags")
            .map(|text| {
                text.split(',')
                    .map(str::trim)
                    .filter(|tag| !tag.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        media_type: flag(args, "--media-type").unwrap_or("").to_string(),
        homepage: flag(args, "--homepage").map(str::to_string),
    };
    let did = node.did()?;
    let key = node.load_key()?;
    let mut stream = node.blob_stream(size)?;
    let mut chunker = chunk::StreamChunker::new();
    let mut buffer = vec![0u8; chunk::CHUNK_SIZE];
    let mut filled = 0usize;
    loop {
        let count = file.read(&mut buffer[filled..])?;
        if count == 0 {
            break;
        }
        filled += count;
        if filled == buffer.len() {
            chunker.update(&buffer[..filled]);
            stream.write_all(&buffer[..filled])?;
            filled = 0;
        }
    }
    if filled > 0 {
        chunker.update(&buffer[..filled]);
        stream.write_all(&buffer[..filled])?;
    }
    let (digest, root, read_size) = chunker.finish();
    if read_size != size {
        return Err(anyhow!("файл изменился во время публикации"));
    }
    let artifact = cid_mod::cid_raw_from_sha256(&digest);
    let root_hex = hex::encode(root);
    stream.finish(&artifact)?;
    let manifest = manifest::build_from(size, &root_hex, &artifact, &meta, &did)?;
    let manifest = manifest::sign(manifest, &key, &did)?;
    let cid = node.save_manifest(&manifest)?;
    println!("artifact: {artifact}");
    println!("manifest: {cid}");
    println!(
        "chunk_root: {}",
        manifest["chunk_root"].as_str().unwrap_or("")
    );
    Ok(())
}

fn cmd_verify(args: &[String]) -> Result<()> {
    let node = Node::new(home(args));
    let manifest: Value = if let Some(cid) = flag(args, "--cid") {
        node.load_manifest(cid)?
    } else {
        let path = args
            .first()
            .filter(|item| !item.starts_with("--"))
            .ok_or_else(|| anyhow!("нужен путь к манифесту или --cid"))?;
        serde_json::from_str(&std::fs::read_to_string(path)?)?
    };
    let cid = manifest::verify(&manifest)?;
    println!("манифест: {cid}");
    println!("подпись: ok");
    let artifact = manifest["artifact"].as_str().unwrap_or("");
    if node.blob_exists(artifact) {
        let data = node.load_blob(artifact)?;
        let cid_ok = afm_core::cid::cid_raw(&data) == artifact;
        let root_ok =
            afm_core::chunk::root_hex(&data) == manifest["chunk_root"].as_str().unwrap_or("");
        if cid_ok && root_ok {
            println!("байты: ok");
        } else {
            println!("байты: НЕ СОВПАЛИ");
            std::process::exit(1);
        }
    } else {
        println!("байты: локально отсутствуют");
    }
    Ok(())
}

fn cmd_cid(args: &[String]) -> Result<()> {
    let path = args
        .first()
        .filter(|item| !item.starts_with("--"))
        .ok_or_else(|| anyhow!("нужен путь к файлу"))?;
    let data = std::fs::read(path)?;
    let artifact = cid_mod::cid_raw(&data);
    let root = chunk::root_hex(&data);
    if args.iter().any(|item| item == "--json") {
        println!(
            "{}",
            serde_json::json!({"artifact": artifact, "chunk_root": root, "size": data.len()})
        );
    } else {
        println!("artifact: {artifact}");
        println!("chunk_root: {root}");
        println!("size: {}", data.len());
    }
    Ok(())
}

fn cmd_cat(args: &[String]) -> Result<()> {
    let cid = args
        .first()
        .filter(|item| !item.starts_with("--"))
        .ok_or_else(|| anyhow!("нужен CID артефакта"))?;
    let node = Node::new(home(args));
    let data = node.load_blob(cid)?;
    if let Some(out) = flag(args, "--out") {
        std::fs::write(out, &data)?;
        println!("записано: {out} ({} байт)", data.len());
    } else {
        std::io::stdout().write_all(&data)?;
    }
    Ok(())
}

fn cmd_list(args: &[String]) -> Result<()> {
    let node = Node::new(home(args));
    let items = node.list()?;
    for item in &items {
        let name = item.get("name").and_then(Value::as_str).unwrap_or("");
        let version = item.get("version").and_then(Value::as_str).unwrap_or("");
        let kind = item.get("kind").and_then(Value::as_str).unwrap_or("");
        let cid = manifest::verify(item).unwrap_or_else(|_| "-".to_string());
        println!("{name:<28} {version:<10} {kind:<12} {cid}");
    }
    println!("всего: {}", items.len());
    Ok(())
}

fn cmd_search(args: &[String]) -> Result<()> {
    let node = Node::new(home(args));
    let query = Query {
        text: args.first().filter(|item| !item.starts_with("--")).cloned(),
        kind: flag(args, "--kind").map(str::to_string),
        tags: flags(args, "--tag")
            .into_iter()
            .map(str::to_string)
            .collect(),
        author: flag(args, "--author").map(str::to_string),
        license: flag(args, "--license").map(str::to_string),
        limit: flag(args, "--limit")
            .and_then(|value| value.parse().ok())
            .unwrap_or(50),
    };
    let items = index::search(&node.list()?, &query);
    for item in &items {
        let name = item.get("name").and_then(Value::as_str).unwrap_or("");
        let version = item.get("version").and_then(Value::as_str).unwrap_or("");
        let kind = item.get("kind").and_then(Value::as_str).unwrap_or("");
        let cid = manifest::verify(item).unwrap_or_else(|_| "-".to_string());
        println!("{name:<28} {version:<10} {kind:<12} {cid}");
    }
    println!("всего: {}", items.len());
    Ok(())
}

fn cmd_provider(args: &[String]) -> Result<()> {
    let cid = args
        .first()
        .filter(|item| !item.starts_with("--"))
        .ok_or_else(|| anyhow!("нужен CID артефакта"))?;
    let transports: Vec<String> = flags(args, "--transport")
        .into_iter()
        .map(str::to_string)
        .collect();
    let ttl = flag(args, "--ttl")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(3600);
    let node = Node::new(home(args));
    let did = node.did()?;
    let key = node.load_key()?;
    let record = discovery::build(cid, &transports, ttl, &did, &key)?;
    println!("{}", serde_json::to_string_pretty(&record)?);
    Ok(())
}

fn cmd_check_provider(args: &[String]) -> Result<()> {
    let path = args
        .first()
        .filter(|item| !item.starts_with("--"))
        .ok_or_else(|| anyhow!("нужен путь к записи провайдера"))?;
    let record: Value = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    let verified = discovery::verify(&record, &now_rfc3339())?;
    println!("cid: {}", verified.cid);
    println!("provider: {}", verified.provider);
    println!("expires: {}", verified.expires);
    println!("подпись: ok");
    Ok(())
}

fn cmd_snapshot(args: &[String]) -> Result<()> {
    let node = Node::new(home(args));
    let did = node.did()?;
    let key = node.load_key()?;
    let ttl = flag(args, "--ttl")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(900);
    let mut entries = Vec::new();
    for item in node.list()? {
        if let Ok(entry) = snapshot::entry_from_manifest(&item) {
            entries.push(entry);
        }
    }
    let value = snapshot::build(&did, &entries, ttl, &key)?;
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(())
}

fn cmd_check_snapshot(args: &[String]) -> Result<()> {
    let path = args
        .first()
        .filter(|item| !item.starts_with("--"))
        .ok_or_else(|| anyhow!("нужен путь к снимку"))?;
    let value: Value = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    let verified = snapshot::verify(&value, &now_rfc3339())?;
    println!("indexer: {}", verified.indexer);
    println!("created: {}", verified.created);
    println!("expires: {}", verified.expires);
    println!("записей: {}", verified.entries.len());
    println!("подпись: ok");
    Ok(())
}

fn cmd_dht_ping(args: &[String]) -> Result<()> {
    let mut client = dht::Client::new()?;
    let answered = client.bootstrap()?;
    println!("id: {}", client.id_hex());
    println!(
        "точек входа ответило: {answered}, узлов в таблице: {}",
        client.node_count()
    );
    if let Some(node) = flag(args, "--node") {
        let addr = node
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| anyhow!("плохой адрес узла"))?;
        client.ping(addr)?;
        println!("ping {addr}: ok");
    }
    Ok(())
}

fn cmd_dht_get(args: &[String]) -> Result<()> {
    let cid = args
        .first()
        .filter(|item| !item.starts_with("--"))
        .ok_or_else(|| anyhow!("нужен CID"))?;
    let mut client = dht::Client::new()?;
    let peers = client.get_peers(cid)?;
    println!("ключ DHT: {}", dht::infohash_hex(cid));
    if peers.is_empty() {
        println!(
            "провайдеры не найдены, узлов в таблице: {}",
            client.node_count()
        );
    } else {
        for peer in peers {
            println!("{peer}");
        }
    }
    Ok(())
}

fn cmd_dht_announce(args: &[String]) -> Result<()> {
    let cid = args
        .first()
        .filter(|item| !item.starts_with("--"))
        .ok_or_else(|| anyhow!("нужен CID"))?;
    let port = flag(args, "--port")
        .and_then(|value| value.parse::<u16>().ok())
        .ok_or_else(|| anyhow!("нужен --port"))?;
    let mut client = dht::Client::new()?;
    let accepted = client.announce(cid, port)?;
    println!("ключ DHT: {}", dht::infohash_hex(cid));
    println!("объявление приняли узлов: {accepted}");
    Ok(())
}

fn cmd_conform(args: &[String]) -> Result<()> {
    let dir = flag(args, "--vectors").unwrap_or("tests/vectors");
    let root = Path::new(dir);
    if !root.is_dir() {
        return Err(anyhow!("нет каталога векторов: {dir}"));
    }
    let mut passed = 0usize;
    let mut failed = 0usize;

    let cid_file: Value = serde_json::from_str(&std::fs::read_to_string(root.join("cid.json"))?)?;
    for case in cid_file["cases"].as_array().cloned().unwrap_or_default() {
        let name = case["name"].as_str().unwrap_or("");
        let data = hex::decode(case["data_hex"].as_str().unwrap_or(""))?;
        let raw_ok = cid_mod::cid_raw(&data) == case["cid_raw"].as_str().unwrap_or("");
        let json_ok = cid_mod::cid_json(&data) == case["cid_json"].as_str().unwrap_or("");
        report_line("cid", name, raw_ok && json_ok, &mut passed, &mut failed);
    }

    let jcs_file: Value = serde_json::from_str(&std::fs::read_to_string(root.join("jcs.json"))?)?;
    for case in jcs_file["cases"].as_array().cloned().unwrap_or_default() {
        let name = case["name"].as_str().unwrap_or("");
        let canonical = afm_core::util::jcs(&case["input"])?;
        report_line(
            "jcs",
            name,
            canonical == case["canonical"].as_str().unwrap_or(""),
            &mut passed,
            &mut failed,
        );
    }

    let merkle_file: Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("merkle.json"))?)?;
    for case in merkle_file["cases"].as_array().cloned().unwrap_or_default() {
        let name = case["name"].as_str().unwrap_or("");
        let length = case["length"].as_u64().unwrap_or(0) as usize;
        let data: Vec<u8> = (0..length).map(|index| (index % 251) as u8).collect();
        let root_hex = chunk::root_hex(&data);
        report_line(
            "merkle",
            name,
            root_hex == case["root_hex"].as_str().unwrap_or(""),
            &mut passed,
            &mut failed,
        );
    }

    let ed_file: Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("ed25519.json"))?)?;
    for case in ed_file["cases"].as_array().cloned().unwrap_or_default() {
        let name = case["name"].as_str().unwrap_or("");
        let seed_bytes = hex::decode(case["seed_hex"].as_str().unwrap_or(""))?;
        let seed: [u8; 32] = seed_bytes
            .try_into()
            .map_err(|_| anyhow!("seed не 32 байта"))?;
        let public = crypto::public_from_seed(seed);
        let public_ok = hex::encode(public) == case["public_hex"].as_str().unwrap_or("");
        let message = hex::decode(case["message_hex"].as_str().unwrap_or(""))?;
        let signature = hex::decode(case["signature_hex"].as_str().unwrap_or(""))?;
        let signature_ok = crypto::verify_bytes(&message, &signature, &public).is_ok();
        report_line(
            "ed25519",
            name,
            public_ok && signature_ok,
            &mut passed,
            &mut failed,
        );
    }

    println!("итог: {passed} принято, {failed} провалено");
    if failed > 0 {
        return Err(anyhow!("{failed} векторов не совпали"));
    }
    Ok(())
}

fn report_line(kind: &str, name: &str, ok: bool, passed: &mut usize, failed: &mut usize) {
    if ok {
        *passed += 1;
        println!("PASS {kind}/{name}");
    } else {
        *failed += 1;
        println!("FAIL {kind}/{name}");
    }
}

fn cmd_merge(args: &[String]) -> Result<()> {
    let urls: Vec<&String> = args
        .iter()
        .enumerate()
        .filter(|(index, item)| {
            !item.starts_with("--")
                && args
                    .get(index.wrapping_sub(1))
                    .map(|prev| !prev.starts_with("--"))
                    .unwrap_or(true)
        })
        .map(|(_, item)| item)
        .collect();
    if urls.is_empty() {
        return Err(anyhow!("нужен хотя бы один адрес снимка"));
    }
    let query = Query {
        kind: flag(args, "--kind").map(str::to_string),
        tags: flags(args, "--tag")
            .into_iter()
            .map(str::to_string)
            .collect(),
        limit: flag(args, "--limit")
            .and_then(|value| value.parse().ok())
            .unwrap_or(50),
        ..Query::default()
    };
    let mut sources = Vec::new();
    let mut unreachable = 0usize;
    let mut errors = Vec::new();
    for source in urls {
        let parsed = if source.starts_with("http://") || source.starts_with("https://") {
            http_get(source).and_then(|body| {
                serde_json::from_str::<Value>(&body).map_err(|error| anyhow!(error))
            })
        } else {
            std::fs::read_to_string(source)
                .map_err(|error| anyhow!(error))
                .and_then(|body| {
                    serde_json::from_str::<Value>(&body).map_err(|error| anyhow!(error))
                })
        };
        match parsed {
            Ok(value) => sources.push(value),
            Err(error) => {
                unreachable += 1;
                errors.push(format!("{source}: {error}"));
            }
        }
    }
    let mut report = snapshot::merge(&sources, &now_rfc3339(), &query);
    report.sources_failed += unreachable;
    report.errors.extend(errors);
    for entry in &report.entries {
        let name = entry.get("name").and_then(Value::as_str).unwrap_or("");
        let version = entry.get("version").and_then(Value::as_str).unwrap_or("");
        let kind = entry.get("kind").and_then(Value::as_str).unwrap_or("");
        let cid = entry.get("manifest").and_then(Value::as_str).unwrap_or("");
        println!("{name:<28} {version:<10} {kind:<12} {cid}");
    }
    println!(
        "источников: {} в порядке, {} с ошибкой, записей {}",
        report.sources_ok,
        report.sources_failed,
        report.entries.len()
    );
    for error in &report.errors {
        println!("  {error}");
    }
    Ok(())
}

fn multiaddrs(args: &[String], name: &str) -> anyhow::Result<Vec<libp2p::Multiaddr>> {
    let mut list = Vec::new();
    for value in flags(args, name) {
        let address: libp2p::Multiaddr = value
            .parse()
            .map_err(|error| anyhow!("адрес {value}: {error}"))?;
        list.push(address);
    }
    Ok(list)
}

fn cmd_ipfs_provide(args: &[String]) -> anyhow::Result<()> {
    let cid = args
        .iter()
        .find(|item| !item.starts_with("--") && !item.contains('/') && !item.contains('.'))
        .ok_or_else(|| anyhow!("нужен CID"))?;
    let listen = multiaddrs(args, "--listen")?;
    let mut peers = multiaddrs(args, "--peer")?;
    if args.iter().any(|item| item == "--bootstrap") {
        for value in ipfs::BOOTSTRAP {
            peers.push(value.parse()?);
        }
    }
    let seconds = flag(args, "--seconds")
        .and_then(|value| value.parse().ok())
        .unwrap_or(300);
    ipfs::provide(cid, listen, peers, seconds)
}

fn cmd_ipfs_find(args: &[String]) -> anyhow::Result<()> {
    let cid = args
        .iter()
        .find(|item| !item.starts_with("--") && !item.contains('/') && !item.contains('.'))
        .ok_or_else(|| anyhow!("нужен CID"))?;
    let listen = multiaddrs(args, "--listen")?;
    let mut peers = multiaddrs(args, "--peer")?;
    if args.iter().any(|item| item == "--bootstrap") {
        for value in ipfs::BOOTSTRAP {
            peers.push(value.parse()?);
        }
    }
    let seconds = flag(args, "--seconds")
        .and_then(|value| value.parse().ok())
        .unwrap_or(30);
    let found = ipfs::find(cid, listen, peers, seconds)?;
    println!("провайдеров: {}", found.len());
    if found.is_empty() {
        return Err(anyhow!("провайдеры не найдены"));
    }
    Ok(())
}

fn cmd_resolve(args: &[String]) -> anyhow::Result<()> {
    let cid = args
        .iter()
        .find(|item| !item.starts_with("--") && !item.contains('/') && !item.contains('.'))
        .ok_or_else(|| anyhow!("нужен CID"))?;
    let no_bt = args.iter().any(|item| item == "--no-bt");
    let no_ipfs = args.iter().any(|item| item == "--no-ipfs");
    if no_bt && no_ipfs {
        return Err(anyhow!("оба источника отключены"));
    }
    let seconds = flag(args, "--seconds")
        .and_then(|value| value.parse().ok())
        .unwrap_or(20);
    let mut total = 0usize;
    if !no_bt {
        let mut client = afm_core::dht::Client::new()?;
        client.set_limits(2500, 40);
        let result = client.bootstrap().and_then(|_| client.get_peers(cid));
        match result {
            Ok(peers) => {
                println!("BitTorrent DHT: {}", peers.len());
                for address in &peers {
                    println!("  {address}");
                }
                total += peers.len();
            }
            Err(error) => println!("BitTorrent DHT: ошибка {error}"),
        }
    }
    if !no_ipfs {
        let listen = multiaddrs(args, "--listen")?;
        let mut peers = multiaddrs(args, "--peer")?;
        if args.iter().any(|item| item == "--bootstrap") {
            for value in ipfs::BOOTSTRAP {
                peers.push(value.parse()?);
            }
        }
        match ipfs::find(cid, listen, peers, seconds) {
            Ok(found) => {
                println!("IPFS DHT: {}", found.len());
                total += found.len();
            }
            Err(error) => println!("IPFS DHT: ошибка {error}"),
        }
    }
    println!("провайдеров всего: {total}");
    if total == 0 {
        return Err(anyhow!("провайдеры не найдены"));
    }
    Ok(())
}

fn cmd_p2p_serve(args: &[String]) -> anyhow::Result<()> {
    let listen = multiaddrs(args, "--listen")?;
    if listen.is_empty() {
        return Err(anyhow!("нужен --listen ADDR"));
    }
    let seconds = flag(args, "--seconds")
        .and_then(|value| value.parse().ok())
        .unwrap_or(300);
    p2p::serve(home(args), listen, seconds)
}

fn cmd_p2p_send(args: &[String]) -> anyhow::Result<()> {
    let cid = args
        .iter()
        .find(|item| !item.starts_with("--") && !item.contains('/') && !item.contains('.'))
        .ok_or_else(|| anyhow!("нужен CID манифеста"))?;
    let peers = multiaddrs(args, "--peer")?;
    if peers.is_empty() {
        return Err(anyhow!("нужен --peer ADDR"));
    }
    let seconds = flag(args, "--seconds")
        .and_then(|value| value.parse().ok())
        .unwrap_or(30);
    p2p::send(home(args), cid.to_string(), peers, seconds)
}

fn http_get(url: &str) -> Result<String> {
    let rest = url.strip_prefix("http://").ok_or_else(|| {
        anyhow!("поддерживается только http://; для https скачайте снимок и передайте файл")
    })?;
    let (authority, path) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, "/"),
    };
    let address = if authority.contains(':') {
        authority.to_string()
    } else {
        format!("{authority}:80")
    };
    let mut stream = std::net::TcpStream::connect(&address)?;
    let request = format!("GET {path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes())?;
    let mut response = String::new();
    std::io::Read::read_to_string(&mut stream, &mut response)?;
    let (head, body) = response
        .split_once("\r\n\r\n")
        .ok_or_else(|| anyhow!("ответ без заголовков"))?;
    let status = head.lines().next().unwrap_or("");
    if !status.contains(" 200") {
        return Err(anyhow!("ответ: {status}"));
    }
    Ok(body.to_string())
}

fn flags<'a>(args: &'a [String], name: &str) -> Vec<&'a str> {
    let mut values = Vec::new();
    for (index, item) in args.iter().enumerate() {
        if item == name {
            if let Some(value) = args.get(index + 1) {
                values.push(value.as_str());
            }
        }
    }
    values
}

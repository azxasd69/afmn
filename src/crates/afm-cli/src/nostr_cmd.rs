//! Команды Nostr: ключ, объявление, поиск, подписка и импорт в индексер.

use std::collections::BTreeMap;
use std::collections::HashSet;
use std::net::TcpStream;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use afm_core::nostr::{self, Announcement};
use afm_core::store::Node;
use afm_core::util::now_rfc3339;
use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{connect, Message, WebSocket};

use crate::httpc;
use crate::{flag, flags, home};

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_secs())
        .unwrap_or(0)
}

fn init_crypto() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

fn relays(args: &[String]) -> Vec<String> {
    flags(args, "--relay")
        .into_iter()
        .map(str::to_string)
        .collect()
}

fn publish(relay: &str, event: &Value) -> Result<String> {
    init_crypto();
    let (mut socket, _) = connect(relay).map_err(|error| anyhow!("{relay}: {error}"))?;
    let payload = json!(["EVENT", event]).to_string();
    socket.send(Message::Text(payload.into()))?;
    let id = event.get("id").and_then(Value::as_str).unwrap_or_default();
    for _ in 0..8 {
        let message = socket.read()?;
        if let Message::Text(text) = message {
            let value: Value = serde_json::from_str(&text)?;
            if value.get(0).and_then(Value::as_str) == Some("OK") {
                let ok = value.get(2).and_then(Value::as_bool).unwrap_or(false);
                let reason = value.get(3).and_then(Value::as_str).unwrap_or("");
                let _ = socket.close(None);
                if ok {
                    return Ok(format!("{relay}: принято"));
                }
                return Err(anyhow!("{relay}: отклонено {reason}"));
            }
        }
    }
    let _ = socket.close(None);
    Err(anyhow!("{relay}: нет ответа OK для {id}"))
}

pub fn cmd_nostr_key(args: &[String]) -> Result<()> {
    let node = Node::new(home(args));
    let secret = nostr::load_or_create_key(node.home())?;
    println!("pubkey: {}", nostr::public_key_hex(&secret));
    println!("ключ: {}/keys/nostr.secp256k1", node.home().display());
    Ok(())
}

pub fn cmd_nostr_announce(args: &[String]) -> Result<()> {
    let cid = args
        .first()
        .filter(|item| !item.starts_with("--"))
        .ok_or_else(|| anyhow!("нужен CID манифеста"))?;
    let list = relays(args);
    if list.is_empty() {
        return Err(anyhow!("нужен --relay wss://..."));
    }
    let node = Node::new(home(args));
    let manifest = node.load_manifest(cid)?;
    let announcement = Announcement::from_manifest(&manifest)?;
    let secret = nostr::load_or_create_key(node.home())?;
    let event = nostr::build_event(&secret, now_unix(), &announcement);
    nostr::verify_event(&event)?;
    println!("событие: {}", event["id"].as_str().unwrap_or_default());
    println!("pubkey:  {}", event["pubkey"].as_str().unwrap_or_default());
    println!("создано: {}", now_rfc3339());
    let mut errors = 0;
    for relay in &list {
        match publish(relay, &event) {
            Ok(text) => println!("{text}"),
            Err(error) => {
                errors += 1;
                println!("ошибка: {error}");
            }
        }
    }
    if errors == list.len() {
        return Err(anyhow!("ни один релей не принял событие"));
    }
    Ok(())
}

fn filter(args: &[String]) -> Value {
    let mut filter = json!({"kinds": [nostr::KIND_FILE], "#t": ["afm-0.1"]});
    if let Some(tag) = flag(args, "--tag") {
        filter["#t"] = json!([tag]);
    }
    let limit = flag(args, "--limit")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(50);
    filter["limit"] = json!(limit);
    filter
}

fn collect(relay: &str, filter: &Value, limit: usize) -> Result<Vec<Value>> {
    init_crypto();
    let (mut socket, _) = connect(relay).map_err(|error| anyhow!("{relay}: {error}"))?;
    let request = json!(["REQ", "afm", filter]).to_string();
    if std::env::var("AFM_NOSTR_DEBUG").is_ok() {
        eprintln!("-> {request}");
    }
    socket.send(Message::Text(request.into()))?;
    let mut events = Vec::new();
    for _ in 0..(limit + 10) {
        let message = socket.read()?;
        let text = match message {
            Message::Text(text) => text.to_string(),
            Message::Close(_) => break,
            _ => continue,
        };
        if std::env::var("AFM_NOSTR_DEBUG").is_ok() {
            eprintln!("<- {text}");
        }
        let value: Value = serde_json::from_str(&text)?;
        match value.get(0).and_then(Value::as_str) {
            Some("EVENT") => {
                if let Some(event) = value.get(2) {
                    events.push(event.clone());
                }
            }
            Some("EOSE") => break,
            Some("CLOSED") | Some("NOTICE") => break,
            _ => {}
        }
        if events.len() >= limit {
            break;
        }
    }
    let _ = socket.close(None);
    Ok(events)
}

/// Собирает объявления из нескольких релеев: проверка подписи, дедупликация по `id`
/// и по CID манифеста, отбор по `--cid`, `--tag` и `--author`.
fn gather(args: &[String]) -> Result<BTreeMap<String, Announcement>> {
    let list = relays(args);
    if list.is_empty() {
        return Err(anyhow!("нужен --relay wss://..."));
    }
    let cid = flag(args, "--cid");
    let tag = flag(args, "--tag");
    let author = flag(args, "--author");
    let limit = flag(args, "--limit")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(50);
    let filter = filter(args);
    let mut seen = HashSet::new();
    let mut found: BTreeMap<String, Announcement> = BTreeMap::new();
    let mut invalid = 0;
    for relay in &list {
        let events = match collect(relay, &filter, limit) {
            Ok(events) => events,
            Err(error) => {
                println!("ошибка: {error}");
                continue;
            }
        };
        println!("{relay}: событий {}", events.len());
        for event in events {
            let id = event
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if !seen.insert(id.clone()) {
                continue;
            }
            if let Some(wanted) = author {
                if event.get("pubkey").and_then(Value::as_str) != Some(wanted) {
                    continue;
                }
            }
            if let Err(error) = nostr::verify_event(&event) {
                invalid += 1;
                println!("  событие {id}: подпись неверна ({error})");
                continue;
            }
            let content = event
                .get("content")
                .and_then(Value::as_str)
                .and_then(|text| serde_json::from_str::<Value>(text).ok())
                .and_then(|value| Announcement::from_content(&value).ok());
            let item = match content {
                Some(item) => item,
                None => {
                    println!("  событие {id}: не объявление AFM");
                    continue;
                }
            };
            if let Some(wanted) = cid {
                if item.manifest != wanted {
                    continue;
                }
            }
            if let Some(wanted) = tag {
                if !item.tags.iter().any(|value| value == wanted) {
                    continue;
                }
            }
            found
                .entry(item.manifest.clone())
                .and_modify(|current| {
                    if item.version > current.version {
                        *current = item.clone();
                    }
                })
                .or_insert(item);
        }
    }
    if invalid > 0 {
        println!("событий с неверной подписью: {invalid}");
    }
    Ok(found)
}

pub fn cmd_nostr_find(args: &[String]) -> Result<()> {
    let found = gather(args)?;
    for item in found.values() {
        println!(
            "  {} {} {} {} подпись ok",
            item.name, item.version, item.license, item.manifest
        );
    }
    println!("всего: {}", found.len());
    if found.is_empty() {
        return Err(anyhow!("объявлений не найдено"));
    }
    Ok(())
}

fn set_read_timeout(socket: &mut WebSocket<MaybeTlsStream<TcpStream>>, duration: Duration) {
    match socket.get_mut() {
        MaybeTlsStream::Plain(stream) => {
            let _ = stream.set_read_timeout(Some(duration));
        }
        MaybeTlsStream::Rustls(stream) => {
            let _ = stream.sock.set_read_timeout(Some(duration));
        }
        _ => {}
    }
}

pub fn cmd_nostr_watch(args: &[String]) -> Result<()> {
    let list = relays(args);
    if list.is_empty() {
        return Err(anyhow!("нужен --relay wss://..."));
    }
    let seconds = flag(args, "--seconds")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(60);
    let filter = filter(args);
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut seen: HashSet<String> = HashSet::new();
    println!("подписка на {seconds} с, фильтр {filter}");
    for relay in &list {
        init_crypto();
        let (mut socket, _) = match connect(relay) {
            Ok(value) => value,
            Err(error) => {
                println!("ошибка: {relay}: {error}");
                continue;
            }
        };
        set_read_timeout(&mut socket, Duration::from_millis(500));
        let request = json!(["REQ", "afm", filter]).to_string();
        socket.send(Message::Text(request.into()))?;
        println!("{relay}: подписка открыта");
        while Instant::now() < deadline {
            match socket.read() {
                Ok(Message::Text(text)) => {
                    let value: Value = match serde_json::from_str(&text) {
                        Ok(value) => value,
                        Err(_) => continue,
                    };
                    if value.get(0).and_then(Value::as_str) != Some("EVENT") {
                        continue;
                    }
                    let event = match value.get(2) {
                        Some(event) => event.clone(),
                        None => continue,
                    };
                    let id = event
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if !seen.insert(id.clone()) {
                        continue;
                    }
                    if nostr::verify_event(&event).is_err() {
                        println!("  событие {id}: подпись неверна");
                        continue;
                    }
                    let item = event
                        .get("content")
                        .and_then(Value::as_str)
                        .and_then(|text| serde_json::from_str::<Value>(text).ok())
                        .and_then(|value| Announcement::from_content(&value).ok());
                    match item {
                        Some(item) => println!(
                            "  {} {} {} {}",
                            item.name, item.version, item.license, item.manifest
                        ),
                        None => println!("  событие {id}: не объявление AFM"),
                    }
                }
                Ok(Message::Close(_)) => break,
                Ok(_) => {}
                Err(tungstenite::Error::Io(error))
                    if error.kind() == std::io::ErrorKind::WouldBlock
                        || error.kind() == std::io::ErrorKind::TimedOut =>
                {
                    continue;
                }
                Err(error) => {
                    println!("{relay}: {error}");
                    break;
                }
            }
        }
        let _ = socket.close(None);
    }
    println!("событий: {}", seen.len());
    Ok(())
}

fn base(url: &str) -> String {
    url.trim_end_matches('/').to_string()
}

fn status_ok(status: u16) -> bool {
    (200..300).contains(&status)
}

pub fn cmd_nostr_import(args: &[String]) -> Result<()> {
    let indexer = flag(args, "--indexer").ok_or_else(|| anyhow!("нужен --indexer URL"))?;
    let source = flag(args, "--source").map(str::to_string);
    let token = match (flag(args, "--token"), flag(args, "--token-file")) {
        (Some(token), _) => Some(token.to_string()),
        (_, Some(path)) => Some(std::fs::read_to_string(path)?.trim().to_string()),
        _ => None,
    };
    let dry = args.iter().any(|item| item == "--dry-run");
    let with_blob = args.iter().any(|item| item == "--blob");
    if token.is_none() && !dry {
        return Err(anyhow!("нужен --token или --token-file"));
    }
    let found = gather(args)?;
    if found.is_empty() {
        return Err(anyhow!("объявлений не найдено"));
    }
    let indexer = base(indexer);
    let mut imported = 0;
    let mut known = 0;
    let mut failed = 0;
    for (manifest_cid, item) in &found {
        let head = httpc::request(
            "GET",
            &format!("{indexer}/v0.1/manifest/{manifest_cid}"),
            &[],
            None,
        )?;
        if head.status == 200 {
            known += 1;
            println!("уже есть: {} {} {manifest_cid}", item.name, item.version);
            continue;
        }
        if head.status != 404 {
            failed += 1;
            println!("индексер ответил {}: {}", head.status, head.text());
            continue;
        }
        let source = match &source {
            Some(source) => base(source),
            None => {
                failed += 1;
                println!("нет --source для {manifest_cid}");
                continue;
            }
        };
        let got = httpc::request(
            "GET",
            &format!("{source}/v0.1/manifest/{manifest_cid}"),
            &[],
            None,
        )?;
        if got.status != 200 {
            failed += 1;
            println!("источник {source}: {}", got.status);
            continue;
        }
        let value: Value = match serde_json::from_slice(&got.body) {
            Ok(value) => value,
            Err(error) => {
                failed += 1;
                println!("манифест не JSON: {error}");
                continue;
            }
        };
        let computed = match afm_core::manifest::verify(&value) {
            Ok(computed) => computed,
            Err(error) => {
                failed += 1;
                println!("манифест не прошёл проверку: {error}");
                continue;
            }
        };
        if &computed != manifest_cid {
            failed += 1;
            println!("CID манифеста не совпал: {computed} вместо {manifest_cid}");
            continue;
        }
        if dry {
            imported += 1;
            println!("к импорту: {} {} {manifest_cid}", item.name, item.version);
            continue;
        }
        let token = token.clone().unwrap_or_default();
        let put = httpc::request(
            "PUT",
            &format!("{indexer}/v0.1/manifests/{manifest_cid}"),
            &[
                ("X-AFM-Token".to_string(), token.clone()),
                ("Content-Type".to_string(), "application/json".to_string()),
            ],
            Some(&got.body),
        )?;
        if !status_ok(put.status) {
            failed += 1;
            println!("импорт отклонён {}: {}", put.status, put.text());
            continue;
        }
        imported += 1;
        println!(
            "импортирован: {} {} {manifest_cid}",
            item.name, item.version
        );
        if with_blob {
            let blob = httpc::request(
                "GET",
                &format!("{source}/blob/{}", item.artifact),
                &[],
                None,
            )?;
            if blob.status != 200 {
                failed += 1;
                println!("блоб {}: источник ответил {}", item.artifact, blob.status);
                continue;
            }
            if afm_core::cid::cid_raw(&blob.body) != item.artifact {
                failed += 1;
                println!("блоб {}: CID не совпал", item.artifact);
                continue;
            }
            let put_blob = httpc::request(
                "PUT",
                &format!("{indexer}/v0.1/blobs/{}", item.artifact),
                &[
                    ("X-AFM-Token".to_string(), token.clone()),
                    (
                        "Content-Type".to_string(),
                        "application/octet-stream".to_string(),
                    ),
                ],
                Some(&blob.body),
            )?;
            if !status_ok(put_blob.status) {
                failed += 1;
                println!("блоб {}: отказ {}", item.artifact, put_blob.status);
                continue;
            }
            println!("блоб: {} байт", blob.body.len());
        }
    }
    println!(
        "объявлений: {}, импортировано: {imported}, уже было: {known}, ошибок: {failed}",
        found.len()
    );
    if imported + known == 0 {
        return Err(anyhow!("ни одно объявление не перенесено"));
    }
    Ok(())
}

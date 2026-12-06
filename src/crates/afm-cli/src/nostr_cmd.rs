//! Команды Nostr: ключ, объявление, поиск объявлений.

use afm_core::nostr::{self, Announcement};
use afm_core::store::Node;
use afm_core::util::now_rfc3339;
use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};
use tungstenite::{connect, Message};

use crate::{flag, home};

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
    let mut list = Vec::new();
    let mut index = 0;
    while index < args.len() {
        if args[index] == "--relay" && index + 1 < args.len() {
            list.push(args[index + 1].clone());
            index += 1;
        }
        index += 1;
    }
    list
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
    if let Some(limit) = flag(args, "--limit").and_then(|value| value.parse::<u64>().ok()) {
        filter["limit"] = json!(limit);
    }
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

pub fn cmd_nostr_find(args: &[String]) -> Result<()> {
    let list = relays(args);
    if list.is_empty() {
        return Err(anyhow!("нужен --relay wss://..."));
    }
    let cid = flag(args, "--cid");
    let tag = flag(args, "--tag");
    let limit = flag(args, "--limit")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(20);
    let filter = filter(args);
    let mut total = 0;
    for relay in &list {
        match collect(relay, &filter, limit) {
            Ok(events) => {
                println!("{relay}: событий {}", events.len());
                for event in events {
                    let id = event.get("id").and_then(Value::as_str).unwrap_or("");
                    let valid = nostr::verify_event(&event).is_ok();
                    let content = event
                        .get("content")
                        .and_then(Value::as_str)
                        .and_then(|text| serde_json::from_str::<Value>(text).ok())
                        .and_then(|value| Announcement::from_content(&value).ok());
                    if let Some(wanted) = cid {
                        if content.as_ref().map(|item| item.manifest.as_str()) != Some(wanted) {
                            continue;
                        }
                    }
                    if let Some(wanted) = tag {
                        if !content
                            .as_ref()
                            .map(|item| item.tags.iter().any(|value| value == wanted))
                            .unwrap_or(false)
                        {
                            continue;
                        }
                    }
                    match content {
                        Some(item) => println!(
                            "  {} {} {} {} подпись {}",
                            item.name,
                            item.version,
                            item.license,
                            item.manifest,
                            if valid { "ok" } else { "НЕВЕРНА" }
                        ),
                        None => println!("  событие {id}: не объявление AFM"),
                    }
                    total += 1;
                }
            }
            Err(error) => println!("ошибка: {error}"),
        }
    }
    println!("всего: {total}");
    if total == 0 {
        return Err(anyhow!("объявлений не найдено"));
    }
    Ok(())
}

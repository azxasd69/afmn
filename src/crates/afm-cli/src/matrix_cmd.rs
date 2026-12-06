//! Команды Matrix: регистрация и вход, комната, объявление артефакта, поиск и импорт.
//!
//! Обмен идёт конвертом 8.1 в теле пользовательского события `tech.afmn.announce`,
//! поэтому семантика совпадает с HTTP, Nostr и libp2p (ADR-0020).

use std::path::{Path, PathBuf};

use afm_core::message;
use afm_core::store::Node;
use anyhow::{anyhow, Result};
use serde_json::{json, Value};

use crate::httpc;
use crate::{flag, home};

const EVENT_TYPE: &str = "tech.afmn.announce";

fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn config_path(home: &Path) -> PathBuf {
    home.join("matrix.json")
}

fn load_config(home: &Path) -> Result<Value> {
    let path = config_path(home);
    let text = std::fs::read_to_string(&path)
        .map_err(|_| anyhow!("нет входа в Matrix: выполните afm matrix-login"))?;
    Ok(serde_json::from_str(&text)?)
}

fn save_config(home: &Path, value: &Value) -> Result<()> {
    std::fs::create_dir_all(home)?;
    std::fs::write(config_path(home), serde_json::to_vec_pretty(value)?)?;
    Ok(())
}

fn call(
    homeserver: &str,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&Value>,
) -> Result<Value> {
    let url = format!("{}{}", homeserver.trim_end_matches('/'), path);
    let mut headers = vec![("Content-Type".to_string(), "application/json".to_string())];
    if let Some(token) = token {
        headers.push(("Authorization".to_string(), format!("Bearer {token}")));
    }
    let payload = body.map(serde_json::to_vec).transpose()?;
    let response = httpc::request(method, &url, &headers, payload.as_deref())?;
    if !(200..300).contains(&response.status) {
        return Err(anyhow!(
            "Matrix ответил {}: {}",
            response.status,
            response.text()
        ));
    }
    let text = response.text();
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).map_err(|error| anyhow!("разбор ответа Matrix: {error}: {text}"))
}

fn login(homeserver: &str, user: &str, password: &str) -> Result<Value> {
    call(
        homeserver,
        "POST",
        "/_matrix/client/v3/login",
        None,
        Some(&json!({
            "type": "m.login.password",
            "identifier": {"type": "m.id.user", "user": user},
            "password": password,
            "initial_device_display_name": "afm-cli",
        })),
    )
}

pub fn cmd_matrix_register(args: &[String]) -> Result<()> {
    let homeserver = flag(args, "--homeserver").ok_or_else(|| anyhow!("нужен --homeserver URL"))?;
    let user = flag(args, "--user").ok_or_else(|| anyhow!("нужен --user"))?;
    let password = flag(args, "--password").ok_or_else(|| anyhow!("нужен --password"))?;
    let token = match (flag(args, "--token"), flag(args, "--token-file")) {
        (Some(token), _) => token.to_string(),
        (_, Some(path)) => std::fs::read_to_string(path)?.trim().to_string(),
        _ => return Err(anyhow!("нужен --token или --token-file")),
    };
    let short = user.rsplit(':').next().unwrap_or(user);
    let short = short.trim_start_matches('@');
    let body = json!({
        "username": short,
        "password": password,
        "auth": {"type": "m.login.registration_token", "token": token},
        "initial_device_display_name": "afm-cli",
    });
    let path = "/_matrix/client/v3/register?kind=user";
    match call(homeserver, "POST", path, None, Some(&body)) {
        Ok(value) => {
            let mut config = json!({
                "homeserver": homeserver.trim_end_matches('/'),
                "user": value["user_id"],
                "access_token": value["access_token"],
            });
            if let Some(room) = flag(args, "--room") {
                config["room"] = json!(room);
            }
            save_config(&home(args), &config)?;
            println!("пользователь: {}", value["user_id"]);
        }
        Err(error) => {
            let text = error.to_string();
            if !text.contains("401") && !text.contains("M_UNKNOWN") {
                return Err(error);
            }
            let session = call(
                homeserver,
                "POST",
                "/_matrix/client/v3/register?kind=user",
                None,
                Some(&json!({
                    "username": short,
                    "password": password,
                })),
            )
            .err()
            .and_then(|error| {
                let text = error.to_string();
                let start = text.find('{')?;
                let value: Value = serde_json::from_str(&text[start..]).ok()?;
                value
                    .get("session")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .ok_or_else(|| anyhow!("нет session в ответе регистрации: {text}"))?;
            let body = json!({
                "username": short,
                "password": password,
                "auth": {"type": "m.login.registration_token", "token": token, "session": session},
                "initial_device_display_name": "afm-cli",
            });
            let value = call(homeserver, "POST", path, None, Some(&body))?;
            let mut config = json!({
                "homeserver": homeserver.trim_end_matches('/'),
                "user": value["user_id"],
                "access_token": value["access_token"],
            });
            if let Some(room) = flag(args, "--room") {
                config["room"] = json!(room);
            }
            save_config(&home(args), &config)?;
            println!("пользователь: {}", value["user_id"]);
        }
    }
    Ok(())
}

pub fn cmd_matrix_login(args: &[String]) -> Result<()> {
    let homeserver = flag(args, "--homeserver").ok_or_else(|| anyhow!("нужен --homeserver URL"))?;
    let user = flag(args, "--user").ok_or_else(|| anyhow!("нужен --user"))?;
    let password = flag(args, "--password").ok_or_else(|| anyhow!("нужен --password"))?;
    let value = login(homeserver, user, password)?;
    let mut config = json!({
        "homeserver": homeserver.trim_end_matches('/'),
        "user": value["user_id"],
        "access_token": value["access_token"],
    });
    if let Some(room) = flag(args, "--room") {
        config["room"] = json!(room);
    }
    save_config(&home(args), &config)?;
    println!("вход: {} ({})", value["user_id"], homeserver);
    Ok(())
}

pub fn cmd_matrix_room(args: &[String]) -> Result<()> {
    let mut config = load_config(&home(args))?;
    let homeserver = config["homeserver"]
        .as_str()
        .ok_or_else(|| anyhow!("в конфиге нет homeserver"))?
        .to_string();
    let token = config["access_token"]
        .as_str()
        .ok_or_else(|| anyhow!("в конфиге нет access_token"))?
        .to_string();
    if let Some(room) = flag(args, "--join") {
        let path = format!("/_matrix/client/v3/join/{}", encode(room));
        let value = call(&homeserver, "POST", &path, Some(&token), Some(&json!({})))?;
        config["room"] = value["room_id"].clone();
        save_config(&home(args), &config)?;
        println!("вошёл в {}", value["room_id"]);
        return Ok(());
    }
    let alias = flag(args, "--alias").unwrap_or("afmn");
    let name = flag(args, "--name").unwrap_or("AFMN pilot");
    let body = json!({
        "room_alias_name": alias,
        "name": name,
        "topic": "Обмен артефактами AFMN: конверт 8.1 в событии tech.afmn.announce",
        "preset": "public_chat",
        "visibility": "private",
        "creation_content": {"m.federate": false},
    });
    match call(
        &homeserver,
        "POST",
        "/_matrix/client/v3/createRoom",
        Some(&token),
        Some(&body),
    ) {
        Ok(value) => {
            config["room"] = value["room_id"].clone();
            save_config(&home(args), &config)?;
            println!("комната: {} (alias #{alias})", value["room_id"]);
            Ok(())
        }
        Err(error) if error.to_string().contains("M_ROOM_IN_USE") => {
            let path = format!(
                "/_matrix/client/v3/directory/room/{}",
                encode(&format!("#{alias}"))
            );
            let value = call(&homeserver, "GET", &path, Some(&token), None)?;
            let room = value["room_id"].clone();
            let join = format!(
                "/_matrix/client/v3/join/{}",
                encode(room.as_str().unwrap_or(""))
            );
            call(&homeserver, "POST", &join, Some(&token), Some(&json!({})))?;
            config["room"] = room.clone();
            save_config(&home(args), &config)?;
            println!("комната уже есть, вошёл: {}", room);
            Ok(())
        }
        Err(error) => Err(error),
    }
}

fn room_of(args: &[String]) -> Result<(Value, String, String, String)> {
    let config = load_config(&home(args))?;
    let homeserver = config["homeserver"]
        .as_str()
        .ok_or_else(|| anyhow!("в конфиге нет homeserver"))?
        .to_string();
    let token = config["access_token"]
        .as_str()
        .ok_or_else(|| anyhow!("в конфиге нет access_token"))?
        .to_string();
    let room = match flag(args, "--room") {
        Some(room) => room.to_string(),
        None => config["room"]
            .as_str()
            .ok_or_else(|| anyhow!("нет комнаты: укажите --room или выполните afm matrix-room"))?
            .to_string(),
    };
    Ok((config, homeserver, token, room))
}

pub fn cmd_matrix_announce(args: &[String]) -> Result<()> {
    let cid = args
        .iter()
        .find(|item| !item.starts_with("--") && !item.contains('/') && !item.contains('='))
        .ok_or_else(|| anyhow!("нужен CID манифеста"))?
        .to_string();
    let node = Node::new(home(args));
    let manifest = node.load_manifest(&cid)?;
    let did = node.did()?;
    let key = node.load_key()?;
    let payload = json!({"cid": cid, "manifest": manifest, "transports": []});
    let envelope = message::build("ANNOUNCE", &did, &payload, &key)?;
    let (_, homeserver, token, room) = room_of(args)?;
    let txn = envelope["id"].as_str().unwrap_or("0");
    let path = format!(
        "/_matrix/client/v3/rooms/{}/send/{EVENT_TYPE}/{}",
        encode(&room),
        encode(txn)
    );
    let value = call(&homeserver, "PUT", &path, Some(&token), Some(&envelope))?;
    println!("объявлено: {cid}");
    println!("событие: {}", value["event_id"]);
    Ok(())
}

fn messages(homeserver: &str, token: &str, room: &str, limit: usize) -> Result<Vec<Value>> {
    let path = format!(
        "/_matrix/client/v3/rooms/{}/messages?dir=b&limit={limit}",
        encode(room)
    );
    let value = call(homeserver, "GET", &path, Some(token), None)?;
    Ok(value["chunk"].as_array().cloned().unwrap_or_default())
}

fn announcements(events: &[Value]) -> Vec<(String, Value)> {
    let mut found = Vec::new();
    for event in events {
        if event["type"].as_str() != Some(EVENT_TYPE) {
            continue;
        }
        let envelope = &event["content"];
        match message::verify(envelope) {
            Ok((kind, payload)) if kind == "ANNOUNCE" => {
                if let Some(manifest) = payload.get("manifest") {
                    let cid = payload["cid"].as_str().unwrap_or("").to_string();
                    found.push((cid, manifest.clone()));
                }
            }
            _ => continue,
        }
    }
    found
}

fn matches(manifest: &Value, args: &[String]) -> bool {
    if let Some(kind) = flag(args, "--kind") {
        if manifest["kind"].as_str() != Some(kind) {
            return false;
        }
    }
    if let Some(author) = flag(args, "--author") {
        if manifest["author"].as_str() != Some(author) {
            return false;
        }
    }
    if let Some(tag) = flag(args, "--tag") {
        let tags = manifest["tags"].as_array().cloned().unwrap_or_default();
        if !tags.iter().any(|item| item.as_str() == Some(tag)) {
            return false;
        }
    }
    true
}

pub fn cmd_matrix_find(args: &[String]) -> Result<()> {
    let (_, homeserver, token, room) = room_of(args)?;
    let limit = flag(args, "--limit")
        .and_then(|value| value.parse().ok())
        .unwrap_or(100);
    let events = messages(&homeserver, &token, &room, limit)?;
    let found = announcements(&events);
    let mut shown = 0;
    for (cid, manifest) in &found {
        if !matches(manifest, args) {
            continue;
        }
        shown += 1;
        println!(
            "{} {} {} {} {}",
            manifest["name"].as_str().unwrap_or("-"),
            manifest["version"].as_str().unwrap_or("-"),
            manifest["kind"].as_str().unwrap_or("-"),
            manifest["license"].as_str().unwrap_or("-"),
            cid
        );
    }
    println!("найдено: {shown} из {limit} событий");
    Ok(())
}

pub fn cmd_matrix_import(args: &[String]) -> Result<()> {
    let node = Node::new(home(args));
    node.init()?;
    let (_, homeserver, token, room) = room_of(args)?;
    let limit = flag(args, "--limit")
        .and_then(|value| value.parse().ok())
        .unwrap_or(100);
    let events = messages(&homeserver, &token, &room, limit)?;
    let found = announcements(&events);
    let mut saved = 0;
    let mut known = 0;
    let mut failed = 0;
    for (cid, manifest) in &found {
        if cid.is_empty() {
            failed += 1;
            continue;
        }
        if node.load_manifest(cid).is_ok() {
            known += 1;
            continue;
        }
        let computed = match afm_core::manifest::verify(manifest) {
            Ok(value) => value,
            Err(error) => {
                failed += 1;
                println!("отклонено {cid}: {error}");
                continue;
            }
        };
        if &computed != cid {
            failed += 1;
            println!("отклонено {cid}: cid не совпадает с манифестом");
            continue;
        }
        node.save_manifest(manifest)?;
        saved += 1;
        println!(
            "принято: {} {} {cid}",
            manifest["name"], manifest["version"]
        );
    }
    println!("сохранено: {saved}, уже было: {known}, отклонено: {failed}");
    Ok(())
}

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use afm_core::index::{self, Query};
use afm_core::manifest;
use afm_core::snapshot;
use afm_core::store::Node;
use afm_core::util::now_rfc3339;
use serde_json::{json, Value};

struct State {
    node: Node,
    entries: BTreeMap<String, Value>,
    token: Option<String>,
    ttl: u64,
}

type Shared = Arc<Mutex<State>>;

fn main() {
    if let Err(error) = run() {
        eprintln!("ошибка: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|item| item == "--help" || item == "-h") {
        usage();
        return Ok(());
    }
    let addr = flag(&args, "--addr").unwrap_or_else(|| "127.0.0.1:8081".to_string());
    let home = flag(&args, "--home").unwrap_or_else(|| "afm-index".to_string());
    let ttl: u64 = flag(&args, "--ttl")
        .and_then(|value| value.parse().ok())
        .unwrap_or(900);
    let token = flag(&args, "--token").or_else(|| std::env::var("AFM_TOKEN").ok());
    let node = Node::new(PathBuf::from(&home));
    node.init().map_err(|error| error.to_string())?;
    let did = node.did().map_err(|error| error.to_string())?;

    let mut entries = BTreeMap::new();
    for item in node.list().map_err(|error| error.to_string())? {
        if let Ok(entry) = snapshot::entry_from_manifest(&item) {
            if let Some(cid) = entry.get("manifest").and_then(Value::as_str) {
                entries.insert(cid.to_string(), entry);
            }
        }
    }
    let count = entries.len();
    let state: Shared = Arc::new(Mutex::new(State {
        node,
        entries,
        token,
        ttl,
    }));

    if args.iter().any(|item| item == "--self-test") {
        println!("did: {did}");
        println!("записей: {count}");
        let guard = state.lock().map_err(|error| error.to_string())?;
        let snapshot = build_snapshot(&guard)?;
        let verified =
            snapshot::verify(&snapshot, &now_rfc3339()).map_err(|error| error.to_string())?;
        println!(
            "снимок: {} записей, индексер {}",
            verified.entries.len(),
            verified.indexer
        );
        return Ok(());
    }

    let listener = TcpListener::bind(&addr).map_err(|error| format!("{addr}: {error}"))?;
    println!("afm-indexer слушает http://{addr}, записей {count}, did {did}");
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let state = Arc::clone(&state);
                std::thread::spawn(move || {
                    if let Err(error) = handle(stream, state) {
                        eprintln!("запрос: {error}");
                    }
                });
            }
            Err(error) => eprintln!("соединение: {error}"),
        }
    }
    Ok(())
}

fn usage() {
    println!("afm-indexer 0.1 - федеративный индексер AFMN");
    println!("  afm-indexer [--addr 127.0.0.1:8081] [--home DIR] [--ttl SECONDS]");
    println!("              [--token TOKEN] [--self-test]");
    println!("  маршруты: GET /health, GET /snapshot, GET /search, GET /manifest/<cid>,");
    println!("            POST /announce с заголовком X-AFM-Token");
}

fn build_snapshot(state: &State) -> Result<Value, String> {
    let did = state.node.did().map_err(|error| error.to_string())?;
    let key = state.node.load_key().map_err(|error| error.to_string())?;
    let entries: Vec<Value> = state.entries.values().cloned().collect();
    snapshot::build(&did, &entries, state.ttl, &key).map_err(|error| error.to_string())
}

fn handle(mut stream: TcpStream, state: Shared) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("/").to_string();

    let mut content_length = 0usize;
    let mut token = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':') {
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim();
            if name == "content-length" {
                content_length = value.parse().unwrap_or(0);
            } else if name == "x-afm-token" {
                token = value.to_string();
            }
        }
    }
    let mut body = vec![0u8; content_length.min(4 * 1024 * 1024)];
    if !body.is_empty() {
        reader.read_exact(&mut body)?;
    }

    let (status, payload) = route(&method, &target, &body, &token, &state);
    let text = payload.to_string();
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        text.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(text.as_bytes())?;
    stream.flush()
}

fn route(
    method: &str,
    target: &str,
    body: &[u8],
    token: &str,
    state: &Shared,
) -> (&'static str, Value) {
    let (path, query) = match target.split_once('?') {
        Some((path, query)) => (path, query),
        None => (target, ""),
    };
    match (method, path) {
        ("GET", "/health") => {
            let count = state.lock().map(|guard| guard.entries.len()).unwrap_or(0);
            (
                "200 OK",
                json!({"status": "ok", "afm": "0.1", "entries": count}),
            )
        }
        ("GET", "/snapshot") => match state.lock() {
            Ok(guard) => match build_snapshot(&guard) {
                Ok(value) => ("200 OK", value),
                Err(error) => ("500 Internal Server Error", json!({"error": error})),
            },
            Err(error) => (
                "500 Internal Server Error",
                json!({"error": error.to_string()}),
            ),
        },
        ("GET", "/search") => {
            let params = parse_query(query);
            let query = Query {
                text: params.get("text").cloned(),
                kind: params.get("kind").cloned(),
                tags: params
                    .get("tag")
                    .map(|value| vec![value.clone()])
                    .unwrap_or_default(),
                author: params.get("author").cloned(),
                license: params.get("license").cloned(),
                limit: params
                    .get("limit")
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(50),
            };
            match state.lock() {
                Ok(guard) => {
                    let entries: Vec<Value> = guard.entries.values().cloned().collect();
                    let found = index::search(&entries, &query);
                    (
                        "200 OK",
                        json!({"afm": "0.1", "count": found.len(), "entries": found}),
                    )
                }
                Err(error) => (
                    "500 Internal Server Error",
                    json!({"error": error.to_string()}),
                ),
            }
        }
        ("GET", path) if path.starts_with("/manifest/") => {
            let cid = &path["/manifest/".len()..];
            match state.lock() {
                Ok(guard) => match guard.node.load_manifest(cid) {
                    Ok(value) => ("200 OK", value),
                    Err(_) => ("404 Not Found", json!({"error": "манифест не найден"})),
                },
                Err(error) => (
                    "500 Internal Server Error",
                    json!({"error": error.to_string()}),
                ),
            }
        }
        ("POST", "/announce") => announce(body, token, state),
        _ => ("404 Not Found", json!({"error": "маршрут не найден"})),
    }
}

fn announce(body: &[u8], token: &str, state: &Shared) -> (&'static str, Value) {
    let mut guard = match state.lock() {
        Ok(guard) => guard,
        Err(error) => {
            return (
                "500 Internal Server Error",
                json!({"error": error.to_string()}),
            )
        }
    };
    match &guard.token {
        Some(expected) if expected.as_str() == token => {}
        _ => return ("403 Forbidden", json!({"error": "нужен верный токен"})),
    }
    let request: Value = match serde_json::from_slice(body) {
        Ok(value) => value,
        Err(error) => return ("400 Bad Request", json!({"error": error.to_string()})),
    };
    let (manifest_value, transports) = match request.get("manifest") {
        Some(Value::Object(_)) => (
            request["manifest"].clone(),
            request.get("transports").cloned(),
        ),
        Some(Value::String(cid)) => match guard.node.load_manifest(cid.as_str()) {
            Ok(value) => (value, request.get("transports").cloned()),
            Err(_) => return ("404 Not Found", json!({"error": "манифест не найден"})),
        },
        _ => (request.clone(), None),
    };
    if manifest::verify(&manifest_value).is_err() {
        return (
            "400 Bad Request",
            json!({"error": "подпись манифеста неверна"}),
        );
    }
    let mut entry = match snapshot::entry_from_manifest(&manifest_value) {
        Ok(entry) => entry,
        Err(error) => return ("400 Bad Request", json!({"error": error.to_string()})),
    };
    if let Some(Value::Array(items)) = transports {
        entry["transports"] = Value::Array(items);
    }
    let cid = entry
        .get("manifest")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if guard.node.save_manifest(&manifest_value).is_err() {
        return (
            "500 Internal Server Error",
            json!({"error": "не удалось сохранить манифест"}),
        );
    }
    guard.entries.insert(cid.clone(), entry);
    ("200 OK", json!({"status": "accepted", "manifest": cid}))
}

fn parse_query(query: &str) -> BTreeMap<String, String> {
    let mut params = BTreeMap::new();
    for pair in query.split('&').filter(|item| !item.is_empty()) {
        let (name, value) = match pair.split_once('=') {
            Some((name, value)) => (name, value),
            None => (pair, ""),
        };
        params.insert(percent_decode(name), percent_decode(value));
    }
    params
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(byte) => {
                        out.push(byte);
                        index += 3;
                    }
                    Err(_) => {
                        out.push(bytes[index]);
                        index += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|item| item == name)
        .and_then(|index| args.get(index + 1))
        .cloned()
}

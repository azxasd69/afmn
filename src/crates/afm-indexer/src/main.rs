use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use afm_core::cid;
use afm_core::dht;
use afm_core::index::{self, Query};
use afm_core::manifest;
use afm_core::snapshot;
use afm_core::store::Node;
use afm_core::util::now_rfc3339;
use serde_json::{json, Value};

const MAX_BODY: usize = 4 * 1024 * 1024;
const MAX_BLOB_BODY: u64 = 16 * 1024 * 1024 * 1024;
const MAX_CONNECTIONS: usize = 32;

struct State {
    node: Node,
    entries: BTreeMap<String, Value>,
    token: Option<String>,
    ttl: u64,
    prefix: String,
    spec: Option<PathBuf>,
    site: String,
    peers: HashMap<String, (Instant, Vec<String>)>,
}

type Shared = Arc<Mutex<State>>;

struct Response {
    status: &'static str,
    content_type: &'static str,
    body: Vec<u8>,
    stream: Option<(std::fs::File, u64)>,
    extra: Vec<(&'static str, String)>,
}

impl Response {
    fn json(status: &'static str, value: Value) -> Self {
        Self {
            status,
            content_type: "application/json; charset=utf-8",
            body: value.to_string().into_bytes(),
            stream: None,
            extra: Vec::new(),
        }
    }

    fn html(body: String) -> Self {
        Self {
            status: "200 OK",
            content_type: "text/html; charset=utf-8",
            body: body.into_bytes(),
            stream: None,
            extra: Vec::new(),
        }
    }

    fn text(body: String) -> Self {
        Self {
            status: "200 OK",
            content_type: "text/plain; charset=utf-8",
            body: body.into_bytes(),
            stream: None,
            extra: Vec::new(),
        }
    }

    fn bytes(body: Vec<u8>) -> Self {
        Self {
            status: "200 OK",
            content_type: "application/octet-stream",
            body,
            stream: None,
            extra: Vec::new(),
        }
    }
}

struct ActiveGuard(Arc<AtomicUsize>);

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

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
    let prefix = flag(&args, "--prefix").unwrap_or_default();
    let site = flag(&args, "--site").unwrap_or_else(|| "AFMN pilot".to_string());
    let spec = flag(&args, "--spec").map(PathBuf::from);
    let announce_port: u16 = flag(&args, "--dht-announce-port")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let announce_interval: u64 = flag(&args, "--dht-interval")
        .and_then(|value| value.parse().ok())
        .unwrap_or(600)
        .max(60);
    let announce_workers: usize = flag(&args, "--dht-workers")
        .and_then(|value| value.parse().ok())
        .unwrap_or(4)
        .clamp(1, 8);
    let announce_timeout_ms: u64 = flag(&args, "--dht-timeout-ms")
        .and_then(|value| value.parse().ok())
        .unwrap_or(700)
        .clamp(200, 5000);
    let announce_queries: usize = flag(&args, "--dht-queries")
        .and_then(|value| value.parse().ok())
        .unwrap_or(16)
        .clamp(1, 40);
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
        prefix,
        spec,
        site,
        peers: HashMap::new(),
    }));

    if announce_port > 0 {
        let shared = Arc::clone(&state);
        let plan = DhtPlan {
            port: announce_port,
            workers: announce_workers,
            timeout_ms: announce_timeout_ms,
            queries: announce_queries,
            interval: announce_interval,
        };
        std::thread::spawn(move || loop {
            let started = Instant::now();
            announce_pass(&shared, plan);
            let pass = started.elapsed().as_secs();
            let pause = plan.interval.saturating_sub(pass).max(60);
            println!(
                "dht: пауза {pause} с (проход {pass} с, интервал {})",
                plan.interval
            );
            std::thread::sleep(Duration::from_secs(pause));
        });
    }

    if args.iter().any(|item| item == "--self-test") {
        println!("did: {did}");
        println!("записей: {count}");
        let guard = state.lock().map_err(|error| error.to_string())?;
        let value = build_snapshot(&guard)?;
        let verified =
            snapshot::verify(&value, &now_rfc3339()).map_err(|error| error.to_string())?;
        println!(
            "снимок: {} записей, индексер {}",
            verified.entries.len(),
            verified.indexer
        );
        return Ok(());
    }

    let listener = TcpListener::bind(&addr).map_err(|error| format!("{addr}: {error}"))?;
    println!("afm-indexer слушает http://{addr}, записей {count}, did {did}");
    let active = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        match stream {
            Ok(mut stream) => {
                if active.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                    active.fetch_sub(1, Ordering::SeqCst);
                    let response =
                        Response::json("503 Service Unavailable", json!({"error": "busy"}));
                    let _ = write_response(&mut stream, response);
                    continue;
                }
                let state = Arc::clone(&state);
                let guard = ActiveGuard(Arc::clone(&active));
                std::thread::spawn(move || {
                    let _guard = guard;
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
    println!("afm-indexer 0.1 - узел AFMN: индекс, портал, блобы");
    println!("  afm-indexer [--addr 127.0.0.1:8081] [--home DIR] [--ttl SECONDS] [--prefix /afm]");
    println!("              [--spec FILE] [--site NAME] [--token TOKEN] [--self-test]");
    println!("              [--dht-announce-port PORT] [--dht-interval SECONDS]");
    println!("  публичные маршруты: GET /, /healthz, /v0.1/search, /v0.1/manifest/<cid>,");
    println!("                      /artifact/<cid>, /blob/<cid> с Range, /spec");
    println!("  индекс: GET /health, /snapshot, /search, /providers/<cid>, POST /announce");
    println!("  запись: PUT /v0.1/manifests/<cid>, PUT /v0.1/blobs/<cid> с X-AFM-Token");
}

fn build_snapshot(state: &State) -> Result<Value, String> {
    let did = state.node.did().map_err(|error| error.to_string())?;
    let key = state.node.load_key().map_err(|error| error.to_string())?;
    let entries: Vec<Value> = state.entries.values().cloned().collect();
    snapshot::build(&did, &entries, state.ttl, &key).map_err(|error| error.to_string())
}

/// Объявляет все CID узла в публичном BitTorrent DHT. Ошибки только логируются:
/// без DHT узел продолжает работать как обычный индексер.
#[derive(Clone, Copy)]
struct DhtPlan {
    port: u16,
    workers: usize,
    timeout_ms: u64,
    queries: usize,
    interval: u64,
}

/// Полоса CID для одного воркера: каждый CID достаётся ровно одному.
fn shard(cids: &[String], workers: usize, worker: usize) -> Vec<String> {
    cids.iter().skip(worker).step_by(workers).cloned().collect()
}

/// Один проход объявлений: CIDs делятся между воркерами, свежие идут первыми.
fn announce_pass(state: &Shared, plan: DhtPlan) {
    let cids: Vec<String> = match state.lock() {
        Ok(guard) => {
            let mut list: Vec<(String, String)> = guard
                .entries
                .iter()
                .map(|(cid, entry)| {
                    (
                        cid.clone(),
                        entry
                            .get("created_at")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                    )
                })
                .collect();
            list.sort_by(|left, right| right.1.cmp(&left.1));
            list.into_iter().map(|(cid, _)| cid).collect()
        }
        Err(_) => return,
    };
    if cids.is_empty() {
        return;
    }
    let total = cids.len();
    let workers = plan.workers.clamp(1, 8).min(total);
    let accepted = AtomicUsize::new(0);
    let failed = AtomicUsize::new(0);
    let started = Instant::now();
    std::thread::scope(|scope| {
        for worker in 0..workers {
            let slice = shard(&cids, workers, worker);
            let accepted = &accepted;
            let failed = &failed;
            scope.spawn(move || {
                let mut client = match dht::Client::new() {
                    Ok(client) => client,
                    Err(error) => {
                        println!("dht[{worker}]: клиент не создан: {error}");
                        return;
                    }
                };
                client.set_limits(plan.timeout_ms, plan.queries);
                if let Err(error) = client.bootstrap() {
                    println!("dht[{worker}]: точки входа недоступны: {error}");
                    failed.fetch_add(slice.len(), Ordering::Relaxed);
                    return;
                }
                for cid in slice {
                    match client.announce(&cid, plan.port) {
                        Ok(count) if count > 0 => {
                            accepted.fetch_add(1, Ordering::Relaxed);
                        }
                        Ok(_) => {
                            failed.fetch_add(1, Ordering::Relaxed);
                            println!("dht[{worker}]: {cid} никто не принял");
                        }
                        Err(error) => {
                            failed.fetch_add(1, Ordering::Relaxed);
                            println!("dht[{worker}]: {cid} ошибка: {error}");
                        }
                    }
                }
            });
        }
    });
    println!(
        "dht: проход {total} CID, принято {}, отказов {}, {:.1} с, потоков {workers}",
        accepted.load(Ordering::Relaxed),
        failed.load(Ordering::Relaxed),
        started.elapsed().as_secs_f64()
    );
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
    let mut range = String::new();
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
            } else if name == "range" {
                range = value.to_string();
            }
        }
    }
    if method == "PUT" && target.contains("/v0.1/blobs/") {
        let response = put_blob_stream(&mut reader, &target, content_length as u64, &token, &state);
        return write_response(&mut stream, response);
    }
    if content_length > MAX_BODY {
        let response = Response::json("413 Payload Too Large", json!({"error": "bad_size"}));
        return write_response(&mut stream, response);
    }
    let mut body = vec![0u8; content_length];
    if !body.is_empty() {
        reader.read_exact(&mut body)?;
    }

    let response = route(&method, &target, &body, &token, &range, &state);
    write_response(&mut stream, response)
}

fn write_response(stream: &mut TcpStream, response: Response) -> std::io::Result<()> {
    let length = match &response.stream {
        Some((_, length)) => *length,
        None => response.body.len() as u64,
    };
    let mut header = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\n",
        response.status,
        response.content_type,
        length
    );
    for (name, value) in &response.extra {
        header.push_str(&format!("{name}: {value}\r\n"));
    }
    if response.content_type.starts_with("text/html") {
        header
            .push_str("Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\n");
    }
    header.push_str("\r\n");
    stream.write_all(header.as_bytes())?;
    match response.stream {
        Some((mut file, length)) => {
            std::io::copy(&mut (&mut file).take(length), stream)?;
        }
        None => stream.write_all(&response.body)?,
    }
    stream.flush()
}

fn route(
    method: &str,
    target: &str,
    body: &[u8],
    token: &str,
    range: &str,
    state: &Shared,
) -> Response {
    let (raw_path, query) = match target.split_once('?') {
        Some((path, query)) => (path, query),
        None => (target, ""),
    };
    let params = parse_query(query);
    let path = match state.lock() {
        Ok(guard) => strip_prefix(raw_path, &guard.prefix),
        Err(error) => {
            return Response::json(
                "500 Internal Server Error",
                json!({"error": error.to_string()}),
            )
        }
    };
    match (method, path.as_str()) {
        ("GET", "/") => portal(&params, state),
        ("GET", "/health") => health(state),
        ("GET", "/healthz") => Response::json(
            "200 OK",
            json!({"status": "ok", "afm": "0.1", "time": now_rfc3339()}),
        ),
        ("GET", "/snapshot") => match state.lock() {
            Ok(guard) => match build_snapshot(&guard) {
                Ok(value) => Response::json("200 OK", value),
                Err(error) => Response::json("500 Internal Server Error", json!({"error": error})),
            },
            Err(error) => Response::json(
                "500 Internal Server Error",
                json!({"error": error.to_string()}),
            ),
        },
        ("GET", "/search") => search_entries(&params, state),
        ("GET", "/v0.1/search") => search_json(&params, state),
        ("GET", path) if path.starts_with("/providers/") => providers(path, state),
        ("GET", path) if path.starts_with("/manifest/") || path.starts_with("/v0.1/manifest/") => {
            manifest_file(path, state)
        }
        ("GET", path) if path.starts_with("/artifact/") => artifact(path, state),
        ("GET", path) if path.starts_with("/blob/") => blob(path, range, state),
        ("GET", "/spec") => spec_file(state),
        ("PUT", path) if path.starts_with("/v0.1/manifests/") => {
            put_manifest(path, body, token, state)
        }
        ("POST", "/announce") => announce(body, token, state),
        ("POST", "/") => Response::json("202 Accepted", json!({"status": "ignored"})),
        _ => Response::json("404 Not Found", json!({"error": "not_found"})),
    }
}

fn strip_prefix(path: &str, prefix: &str) -> String {
    if prefix.is_empty() {
        return path.to_string();
    }
    if path == prefix {
        return "/".to_string();
    }
    if let Some(rest) = path.strip_prefix(prefix) {
        if rest.starts_with('/') {
            return rest.to_string();
        }
    }
    path.to_string()
}

fn health(state: &Shared) -> Response {
    match state.lock() {
        Ok(guard) => Response::json(
            "200 OK",
            json!({"status": "ok", "afm": "0.1", "entries": guard.entries.len()}),
        ),
        Err(error) => Response::json(
            "500 Internal Server Error",
            json!({"error": error.to_string()}),
        ),
    }
}

fn search_entries(params: &BTreeMap<String, String>, state: &Shared) -> Response {
    let query = query_from(params);
    match state.lock() {
        Ok(guard) => {
            let entries: Vec<Value> = guard.entries.values().cloned().collect();
            let found = index::search(&entries, &query);
            Response::json(
                "200 OK",
                json!({"afm": "0.1", "count": found.len(), "entries": found}),
            )
        }
        Err(error) => Response::json(
            "500 Internal Server Error",
            json!({"error": error.to_string()}),
        ),
    }
}

fn search_json(params: &BTreeMap<String, String>, state: &Shared) -> Response {
    let query = query_from(params);
    match state.lock() {
        Ok(guard) => {
            let entries: Vec<Value> = guard.entries.values().cloned().collect();
            let found = index::search(&entries, &query);
            let items: Vec<Value> = found
                .iter()
                .map(|entry| {
                    json!({
                        "cid": entry.get("manifest").cloned().unwrap_or(Value::Null),
                        "artifact": entry.get("artifact").cloned().unwrap_or(Value::Null),
                        "name": entry.get("name").cloned().unwrap_or(Value::Null),
                        "version": entry.get("version").cloned().unwrap_or(Value::Null),
                        "kind": entry.get("kind").cloned().unwrap_or(Value::Null),
                        "license": entry.get("license").cloned().unwrap_or(Value::Null),
                        "size": entry.get("size").cloned().unwrap_or(Value::Null),
                        "author": entry.get("author").cloned().unwrap_or(Value::Null),
                        "description": entry.get("description").cloned().unwrap_or(Value::Null),
                        "tags": entry.get("tags").cloned().unwrap_or_else(|| json!([])),
                    })
                })
                .collect();
            Response::json("200 OK", json!({"total": items.len(), "items": items}))
        }
        Err(error) => Response::json(
            "500 Internal Server Error",
            json!({"error": error.to_string()}),
        ),
    }
}

fn query_from(params: &BTreeMap<String, String>) -> Query {
    Query {
        text: params.get("q").or_else(|| params.get("text")).cloned(),
        kind: params
            .get("kind")
            .cloned()
            .filter(|value| !value.is_empty()),
        tags: params
            .get("tag")
            .map(|value| vec![value.clone()])
            .unwrap_or_default(),
        author: params.get("author").cloned(),
        license: params.get("license").cloned(),
        limit: params
            .get("limit")
            .and_then(|value| value.parse().ok())
            .unwrap_or(50)
            .min(200),
    }
}

/// Адреса провайдеров CID по данным публичного DHT. Кэш 60 секунд,
/// чтобы браузер и проверки не заваливали узел запросами.
fn providers(path: &str, state: &Shared) -> Response {
    let cid = path.rsplit('/').next().unwrap_or("");
    if !afm_core::cid::is_cid(cid) {
        return Response::json("400 Bad Request", json!({"error": "bad_cid"}));
    }
    if let Ok(guard) = state.lock() {
        if let Some((at, peers)) = guard.peers.get(cid) {
            if at.elapsed() < Duration::from_secs(60) {
                return Response::json(
                    "200 OK",
                    json!({"cid": cid, "count": peers.len(), "peers": peers, "cached": true}),
                );
            }
        }
    }
    let mut client = match dht::Client::new() {
        Ok(client) => client,
        Err(error) => {
            return Response::json(
                "503 Service Unavailable",
                json!({"error": error.to_string()}),
            )
        }
    };
    client.set_limits(800, 16);
    if let Err(error) = client.bootstrap() {
        return Response::json(
            "503 Service Unavailable",
            json!({"error": error.to_string()}),
        );
    }
    match client.get_peers(cid) {
        Ok(peers) => {
            let list: Vec<String> = peers.iter().map(|peer| peer.to_string()).collect();
            if let Ok(mut guard) = state.lock() {
                guard
                    .peers
                    .insert(cid.to_string(), (Instant::now(), list.clone()));
            }
            Response::json(
                "200 OK",
                json!({"cid": cid, "count": list.len(), "peers": list, "cached": false}),
            )
        }
        Err(error) => Response::json(
            "503 Service Unavailable",
            json!({"error": error.to_string()}),
        ),
    }
}

fn manifest_file(path: &str, state: &Shared) -> Response {
    let cid = path.rsplit('/').next().unwrap_or("");
    if !cid::is_cid(cid) {
        return Response::json("400 Bad Request", json!({"error": "bad_cid"}));
    }
    let guard = match state.lock() {
        Ok(guard) => guard,
        Err(error) => {
            return Response::json(
                "500 Internal Server Error",
                json!({"error": error.to_string()}),
            )
        }
    };
    match std::fs::read(
        guard
            .node
            .home()
            .join("manifests")
            .join(format!("{cid}.json")),
    ) {
        Ok(bytes) => Response {
            status: "200 OK",
            content_type: "application/json; charset=utf-8",
            body: bytes,
            stream: None,
            extra: Vec::new(),
        },
        Err(_) => Response::json("404 Not Found", json!({"error": "not_found"})),
    }
}

fn artifact(path: &str, state: &Shared) -> Response {
    let cid = path.rsplit('/').next().unwrap_or("");
    let guard = match state.lock() {
        Ok(guard) => guard,
        Err(error) => {
            return Response::json(
                "500 Internal Server Error",
                json!({"error": error.to_string()}),
            )
        }
    };
    let manifest = match guard.node.load_manifest(cid) {
        Ok(value) => value,
        Err(_) => {
            return Response {
                status: "404 Not Found",
                content_type: "text/html; charset=utf-8",
                body: page(
                    "Не найдено",
                    "<p>Артефакт не найден.</p>",
                    &guard.site,
                    &guard.prefix,
                )
                .into_bytes(),
                stream: None,
                extra: Vec::new(),
            }
        }
    };
    let name = manifest.get("name").and_then(Value::as_str).unwrap_or("");
    let version = manifest
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("");
    let kind = manifest.get("kind").and_then(Value::as_str).unwrap_or("");
    let license = manifest
        .get("license")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let artifact_cid = manifest
        .get("artifact")
        .and_then(Value::as_str)
        .unwrap_or("");
    let size = manifest.get("size").and_then(Value::as_u64).unwrap_or(0);
    let description = manifest
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut rows = String::new();
    if let Some(object) = manifest.as_object() {
        for (key, value) in object {
            if key == "signatures" {
                continue;
            }
            rows.push_str(&format!(
                "<tr><td>{}</td><td><code>{}</code></td></tr>",
                escape(key),
                escape(&value.to_string())
            ));
        }
    }
    let body = format!(
        "<p><a href=\"{base}/\">назад</a></p><h2>{name} {version}</h2>\
         <p class=\"meta\">{kind} · {license} · {size} байт</p><p>{description}</p>\
         <p><a href=\"{base}/blob/{artifact}\">скачать артефакт</a> · \
         <a href=\"{base}/v0.1/manifest/{cid}\">манифест JSON</a></p>\
         <table style=\"width:100%;border-collapse:collapse\">{rows}</table>\
         <p class=\"meta\">Проверка: CID артефакта считается по всем байтам, подпись Ed25519 проверена при индексации.</p>",
        base = guard.prefix,
        name = escape(name),
        version = escape(version),
        kind = escape(kind),
        license = escape(license),
        size = size,
        description = escape(&description),
        artifact = escape(artifact_cid),
        cid = escape(cid),
    );
    Response::html(page(name, &body, &guard.site, &guard.prefix))
}

fn blob(path: &str, range: &str, state: &Shared) -> Response {
    let cid = path.rsplit('/').next().unwrap_or("");
    if !afm_core::cid::is_cid(cid) {
        return Response::json("400 Bad Request", json!({"error": "bad_cid"}));
    }
    let guard = match state.lock() {
        Ok(guard) => guard,
        Err(error) => {
            return Response::json(
                "500 Internal Server Error",
                json!({"error": error.to_string()}),
            )
        }
    };
    let file_path = guard.node.blob_path(cid);
    let mut file = match std::fs::File::open(&file_path) {
        Ok(file) => file,
        Err(_) => return Response::json("404 Not Found", json!({"error": "not_found"})),
    };
    let size = match file.metadata() {
        Ok(meta) => meta.len(),
        Err(_) => return Response::json("500 Internal Server Error", json!({"error": "meta"})),
    };
    if size == 0 {
        return Response::bytes(Vec::new());
    }
    let (start, end) = match parse_range(range, size) {
        Ok(values) => values,
        Err(()) => {
            return Response::json("416 Range Not Satisfiable", json!({"error": "bad_range"}))
        }
    };
    if file.seek(SeekFrom::Start(start)).is_err() {
        return Response::json("500 Internal Server Error", json!({"error": "seek"}));
    }
    let length = end - start + 1;
    let partial = !range.is_empty() && range.starts_with("bytes=");
    Response {
        status: if partial {
            "206 Partial Content"
        } else {
            "200 OK"
        },
        content_type: "application/octet-stream",
        body: Vec::new(),
        stream: Some((file, length)),
        extra: vec![
            ("Accept-Ranges", "bytes".to_string()),
            ("Content-Range", format!("bytes {start}-{end}/{size}")),
        ],
    }
}

fn parse_range(header: &str, size: u64) -> Result<(u64, u64), ()> {
    if header.is_empty() || !header.starts_with("bytes=") {
        return Ok((0, size - 1));
    }
    let spec = header[6..].split(',').next().unwrap_or("").trim();
    let (left, right) = spec.split_once('-').ok_or(())?;
    let to_u64 = |text: &str| text.parse::<u64>().map_err(|_| ());
    if left.is_empty() && right.is_empty() {
        return Err(());
    }
    if left.is_empty() {
        let length = to_u64(right)?;
        if length == 0 {
            return Err(());
        }
        let start = size.saturating_sub(length);
        return Ok((start, size - 1));
    }
    let start = to_u64(left)?;
    if start >= size {
        return Err(());
    }
    let end = if right.is_empty() {
        size - 1
    } else {
        to_u64(right)?.min(size - 1)
    };
    if end < start {
        return Err(());
    }
    Ok((start, end))
}

fn spec_file(state: &Shared) -> Response {
    let guard = match state.lock() {
        Ok(guard) => guard,
        Err(error) => {
            return Response::json(
                "500 Internal Server Error",
                json!({"error": error.to_string()}),
            )
        }
    };
    match &guard.spec {
        Some(path) if Path::new(path).exists() => match std::fs::read_to_string(path) {
            Ok(text) => Response::text(text),
            Err(_) => Response::json("500 Internal Server Error", json!({"error": "read"})),
        },
        _ => Response::text("spec not installed".to_string()),
    }
}

fn put_manifest(path: &str, body: &[u8], token: &str, state: &Shared) -> Response {
    let cid = path.rsplit('/').next().unwrap_or("");
    if !afm_core::cid::is_cid(cid) {
        return Response::json("400 Bad Request", json!({"error": "bad_cid"}));
    }
    let mut guard = match state.lock() {
        Ok(guard) => guard,
        Err(error) => {
            return Response::json(
                "500 Internal Server Error",
                json!({"error": error.to_string()}),
            )
        }
    };
    if !authorized(&guard, token) {
        return Response::json("403 Forbidden", json!({"error": "forbidden"}));
    }
    let value: Value = match serde_json::from_slice(body) {
        Ok(value) => value,
        Err(error) => {
            return Response::json("400 Bad Request", json!({"error": error.to_string()}))
        }
    };
    let computed = match manifest::verify(&value) {
        Ok(computed) => computed,
        Err(error) => {
            return Response::json("400 Bad Request", json!({"error": error.to_string()}))
        }
    };
    if computed != cid {
        return Response::json("400 Bad Request", json!({"error": "cid_mismatch"}));
    }
    if guard.node.save_manifest(&value).is_err() {
        return Response::json("500 Internal Server Error", json!({"error": "save"}));
    }
    if let Ok(entry) = snapshot::entry_from_manifest(&value) {
        guard.entries.insert(computed.clone(), entry);
    }
    Response::json(
        "201 Created",
        json!({"status": "stored", "manifest": computed}),
    )
}

fn put_blob_stream(
    reader: &mut impl Read,
    path: &str,
    size: u64,
    token: &str,
    state: &Shared,
) -> Response {
    let cid = path.rsplit('/').next().unwrap_or("");
    if !cid::is_cid(cid) {
        return Response::json("400 Bad Request", json!({"error": "bad_cid"}));
    }
    if size == 0 {
        return Response::json("413 Payload Too Large", json!({"error": "bad_size"}));
    }
    if size > MAX_BLOB_BODY {
        return Response::json("413 Payload Too Large", json!({"error": "bad_size"}));
    }
    let home = match state.lock() {
        Ok(guard) => {
            if !authorized(&guard, token) {
                return Response::json("403 Forbidden", json!({"error": "forbidden"}));
            }
            guard.node.home().to_path_buf()
        }
        Err(error) => {
            return Response::json(
                "500 Internal Server Error",
                json!({"error": error.to_string()}),
            )
        }
    };
    let node = Node::new(home);
    let mut stream = match node.blob_stream(size) {
        Ok(stream) => stream,
        Err(error) => {
            return Response::json(
                "500 Internal Server Error",
                json!({"error": error.to_string()}),
            )
        }
    };
    let mut chunker = afm_core::chunk::StreamChunker::new();
    let mut buffer = vec![0u8; 65_536];
    let mut left = size;
    while left > 0 {
        let want = left.min(buffer.len() as u64) as usize;
        if reader.read_exact(&mut buffer[..want]).is_err() {
            return Response::json("400 Bad Request", json!({"error": "short_body"}));
        }
        chunker.update(&buffer[..want]);
        if stream.write_all(&buffer[..want]).is_err() {
            return Response::json("500 Internal Server Error", json!({"error": "save"}));
        }
        left -= want as u64;
    }
    let (digest, _root, read) = chunker.finish();
    if read != size {
        return Response::json("400 Bad Request", json!({"error": "short_body"}));
    }
    let artifact = cid::cid_raw_from_sha256(&digest);
    if artifact != cid {
        return Response::json("400 Bad Request", json!({"error": "cid_mismatch"}));
    }
    if stream.finish(&artifact).is_err() {
        return Response::json("500 Internal Server Error", json!({"error": "save"}));
    }
    Response::json(
        "201 Created",
        json!({"status": "stored", "artifact": artifact}),
    )
}
fn announce(body: &[u8], token: &str, state: &Shared) -> Response {
    let mut guard = match state.lock() {
        Ok(guard) => guard,
        Err(error) => {
            return Response::json(
                "500 Internal Server Error",
                json!({"error": error.to_string()}),
            )
        }
    };
    if !authorized(&guard, token) {
        return Response::json("403 Forbidden", json!({"error": "нужен верный токен"}));
    }
    let request: Value = match serde_json::from_slice(body) {
        Ok(value) => value,
        Err(error) => {
            return Response::json("400 Bad Request", json!({"error": error.to_string()}))
        }
    };
    let manifest_value = match request.get("manifest") {
        Some(Value::Object(_)) => request["manifest"].clone(),
        Some(Value::String(cid)) => match guard.node.load_manifest(cid.as_str()) {
            Ok(value) => value,
            Err(_) => {
                return Response::json("404 Not Found", json!({"error": "манифест не найден"}))
            }
        },
        _ => request.clone(),
    };
    if manifest::verify(&manifest_value).is_err() {
        return Response::json(
            "400 Bad Request",
            json!({"error": "подпись манифеста неверна"}),
        );
    }
    let mut entry = match snapshot::entry_from_manifest(&manifest_value) {
        Ok(entry) => entry,
        Err(error) => {
            return Response::json("400 Bad Request", json!({"error": error.to_string()}))
        }
    };
    if let Some(Value::Array(items)) = request.get("transports") {
        entry["transports"] = Value::Array(items.clone());
    }
    let cid = entry
        .get("manifest")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if guard.node.save_manifest(&manifest_value).is_err() {
        return Response::json("500 Internal Server Error", json!({"error": "save"}));
    }
    guard.entries.insert(cid.clone(), entry);
    Response::json("200 OK", json!({"status": "accepted", "manifest": cid}))
}

fn authorized(state: &State, token: &str) -> bool {
    match &state.token {
        Some(expected) => expected == token,
        None => false,
    }
}

fn portal(params: &BTreeMap<String, String>, state: &Shared) -> Response {
    let guard = match state.lock() {
        Ok(guard) => guard,
        Err(error) => {
            return Response::json(
                "500 Internal Server Error",
                json!({"error": error.to_string()}),
            )
        }
    };
    let text = params.get("q").cloned().unwrap_or_default();
    let kind = params.get("kind").cloned().unwrap_or_default();
    let query = Query {
        text: if text.is_empty() {
            None
        } else {
            Some(text.clone())
        },
        kind: if kind.is_empty() {
            None
        } else {
            Some(kind.clone())
        },
        limit: 100,
        ..Query::default()
    };
    let entries: Vec<Value> = guard.entries.values().cloned().collect();
    let found = index::search(&entries, &query);
    let mut kinds: Vec<String> = entries
        .iter()
        .filter_map(|entry| {
            entry
                .get("kind")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
    kinds.sort();
    kinds.dedup();
    let mut options = String::new();
    for item in &kinds {
        let selected = if *item == kind { " selected" } else { "" };
        options.push_str(&format!(
            "<option value=\"{}\"{}>{}</option>",
            escape(item),
            selected,
            escape(item)
        ));
    }
    let form = format!(
        "<form method=\"get\" action=\"{base}/\"><input name=\"q\" value=\"{text}\" \
         placeholder=\"поиск по имени, тегам, описанию\">\
         <select name=\"kind\"><option value=\"\">все типы</option>{options}</select>\
         <button>Найти</button></form>",
        base = guard.prefix,
        text = escape(&text),
    );
    let body = format!(
        "{form}<p class=\"sub\">Артефактов: {count}</p>{list}",
        count = found.len(),
        list = render_list(&found, &guard.prefix)
    );
    Response::html(page(&guard.site, &body, &guard.site, &guard.prefix))
}

fn render_list(items: &[Value], base: &str) -> String {
    if items.is_empty() {
        return "<p class=\"sub\">Ничего не найдено.</p>".to_string();
    }
    let mut out = String::new();
    for item in items {
        let get = |field: &str| item.get(field).and_then(Value::as_str).unwrap_or("");
        let size = item.get("size").and_then(Value::as_u64).unwrap_or(0);
        let tags = item
            .get("tags")
            .and_then(Value::as_array)
            .map(|values| {
                values
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        out.push_str(&format!(
            "<article class=\"card\"><h2><a href=\"{base}/artifact/{cid}\">{name}</a> \
             <span class=\"meta\">{version}</span></h2>\
             <div class=\"meta\">{kind} · {license} · {tags} · {size} байт</div>\
             <div class=\"meta\">{description}</div>\
             <div class=\"meta\"><code>{cid}</code></div></article>",
            base = base,
            cid = escape(get("manifest")),
            name = escape(get("name")),
            version = escape(get("version")),
            kind = escape(get("kind")),
            license = escape(get("license")),
            tags = escape(&tags),
            size = size,
            description = escape(get("description")),
        ));
    }
    out
}

fn page(title: &str, body: &str, site: &str, base: &str) -> String {
    format!(
        "<!doctype html><html lang=\"ru\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>{title}</title><style>{css}</style></head><body>\
         <header><h1>{title}</h1><div class=\"sub\">Пилотный узел AFMN: подписанные артефакты, проверка CID, HTTP Range</div></header>\
         <main>{body}</main>\
         <footer>{site}: узел не является центром доверия, лицензии указаны в манифестах. \
         Протокол: <a href=\"{base}/spec\">спецификация</a>.</footer></body></html>",
        title = escape(title),
        css = CSS,
        body = body,
        site = escape(site),
        base = base,
    )
}

const CSS: &str = ":root{--bg:#0f1216;--panel:#161b22;--line:#2a323d;--text:#e6edf3;--muted:#9aa7b4;--accent:#8ab4f8}\
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--text);font:16px/1.5 system-ui,Segoe UI,Roboto,sans-serif}\
header{padding:24px 20px 8px}h1{margin:0 0 6px;font-size:26px}.sub{color:var(--muted)}\
main{padding:8px 20px 32px;max-width:900px}form{display:flex;gap:8px;margin:12px 0}\
input,select{flex:1;padding:10px;border-radius:6px;border:1px solid var(--line);background:var(--panel);color:var(--text)}\
button{padding:10px 16px;border:0;border-radius:6px;background:var(--accent);color:#14181c;font-weight:600;cursor:pointer}\
.card{border:1px solid var(--line);border-radius:8px;padding:14px 16px;margin:12px 0;background:var(--panel)}\
.card h2{margin:0 0 4px;font-size:18px}.meta{color:var(--muted);font-size:14px}\
code{font-family:ui-monospace,Consolas,monospace;font-size:13px;word-break:break-all}\
footer{color:var(--muted);padding:24px 20px;border-top:1px solid var(--line);font-size:14px}\
table td{border-top:1px solid var(--line);padding:6px 8px;vertical-align:top}";

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_is_stripped() {
        assert_eq!(strip_prefix("/afm/health", "/afm"), "/health");
        assert_eq!(strip_prefix("/afm", "/afm"), "/");
        assert_eq!(strip_prefix("/health", "/afm"), "/health");
        assert_eq!(strip_prefix("/health", ""), "/health");
    }

    #[test]
    fn range_parsing() {
        assert_eq!(parse_range("", 100), Ok((0, 99)));
        assert_eq!(parse_range("bytes=0-9", 100), Ok((0, 9)));
        assert_eq!(parse_range("bytes=90-", 100), Ok((90, 99)));
        assert_eq!(parse_range("bytes=-10", 100), Ok((90, 99)));
        assert!(parse_range("bytes=100-", 100).is_err());
        assert!(parse_range("bytes=9-1", 100).is_err());
    }

    #[test]
    fn shards_cover_all_cids_once() {
        let cids: Vec<String> = (0..10).map(|index| format!("cid{index}")).collect();
        let mut seen: Vec<String> = Vec::new();
        for worker in 0..3 {
            for cid in shard(&cids, 3, worker) {
                assert!(!seen.contains(&cid), "дубль {cid}");
                seen.push(cid);
            }
        }
        assert_eq!(seen.len(), 10);
    }

    #[test]
    fn html_is_escaped() {
        assert_eq!(escape("<a&b>"), "&lt;a&amp;b&gt;");
    }
}

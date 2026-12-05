#!/usr/bin/env python3
"""AFM pilot node: минимальный узел для проверки протокола на реальных файлах.

Это не эталонная реализация. Пилотный мост на Python, чтобы проверить
форматы, подпись, куски, индекс и портал до появления Rust-ядра.
Решение и границы: docs/decisions/ADR-0010-pilot-python.md.

Зависимости: стандартная библиотека плюс cryptography (Ed25519).
"""

from __future__ import annotations

import argparse
import base64
import hashlib
import html
import json
import mimetypes
import os
import re
import secrets
import sqlite3
import sys
import threading
import time
import uuid
from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlparse
from urllib.request import Request, urlopen

CHUNK = 262144
B58 = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
CID_RE = re.compile(r"^b[a-z2-7]{20,}$")
MAX_MANIFEST = 1024 * 1024
MAX_MESSAGE = 256 * 1024
MAX_BLOB = 64 * 1024 * 1024
DOMAIN_MANIFEST = "afm-manifest-v0.1"
DOMAIN_MESSAGE = "afm-msg-v0.1"

REQUIRED = (
    "afm",
    "artifact",
    "kind",
    "name",
    "version",
    "media_type",
    "size",
    "chunk_root",
    "chunk_size",
    "license",
    "author",
    "created_at",
    "signatures",
)


# ---------- канонизация и идентификаторы ----------


def jcs(obj) -> str:
    """JCS по RFC 8785 для подмножества типов, которое использует AFM."""
    if obj is None:
        return "null"
    if obj is True:
        return "true"
    if obj is False:
        return "false"
    if isinstance(obj, int):
        return str(obj)
    if isinstance(obj, str):
        return json.dumps(obj, ensure_ascii=False)
    if isinstance(obj, list):
        return "[" + ",".join(jcs(x) for x in obj) + "]"
    if isinstance(obj, dict):
        items = sorted(obj.items(), key=lambda kv: kv[0].encode("utf-16-be"))
        return "{" + ",".join(json.dumps(k, ensure_ascii=False) + ":" + jcs(v) for k, v in items) + "}"
    raise ValueError("unsupported type in JCS: %r" % type(obj))


def b64u(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).decode("ascii").rstrip("=")


def b64u_dec(text: str) -> bytes:
    pad = "=" * ((4 - len(text) % 4) % 4)
    return base64.urlsafe_b64decode(text + pad)


def b58encode(data: bytes) -> str:
    n = int.from_bytes(data, "big")
    out = ""
    while n:
        n, r = divmod(n, 58)
        out = B58[r] + out
    pad = 0
    for byte in data:
        if byte == 0:
            pad += 1
        else:
            break
    return "1" * pad + (out or "")


def b58decode(text: str) -> bytes:
    n = 0
    for ch in text:
        n = n * 58 + B58.index(ch)
    body = n.to_bytes((n.bit_length() + 7) // 8, "big") if n else b""
    pad = 0
    for ch in text:
        if ch == "1":
            pad += 1
        else:
            break
    return b"\x00" * pad + body


def cid_raw(data: bytes) -> str:
    raw = bytes([0x01, 0x55, 0x12, 0x20]) + hashlib.sha256(data).digest()
    return "b" + base64.b32encode(raw).decode("ascii").lower().rstrip("=")


def cid_json(data: bytes) -> str:
    raw = bytes([0x01, 0x80, 0x04, 0x12, 0x20]) + hashlib.sha256(data).digest()
    return "b" + base64.b32encode(raw).decode("ascii").lower().rstrip("=")


def chunk_hashes(path: Path):
    hashes = []
    size = 0
    with path.open("rb") as fh:
        while True:
            block = fh.read(CHUNK)
            if not block:
                break
            size += len(block)
            hashes.append(hashlib.sha256(b"\x00" + block).digest())
    if not hashes:
        hashes.append(hashlib.sha256(b"\x00").digest())
    return hashes, size


def merkle_root(hashes):
    level = list(hashes)
    while len(level) > 1:
        nxt = []
        for i in range(0, len(level) - 1, 2):
            nxt.append(hashlib.sha256(b"\x01" + level[i] + level[i + 1]).digest())
        if len(level) % 2:
            nxt.append(level[-1])
        level = nxt
    return level[0]


def verify_chunks(path: Path, root_hex: str) -> bool:
    hashes, _ = chunk_hashes(path)
    return merkle_root(hashes).hex() == root_hex


# ---------- ключи и подписи ----------


def now_rfc3339() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def home_dir(value: str | None) -> Path:
    return Path(value) if value else Path.home() / ".afm"


def ensure_home(home: Path) -> None:
    for name in ("keys", "manifests", "blobs"):
        (home / name).mkdir(parents=True, exist_ok=True)


def load_seed(home: Path) -> bytes:
    path = home / "keys" / "author.ed25519"
    if not path.exists():
        raise SystemExit("нет ключа: выполните afm init")
    return bytes.fromhex(path.read_text(encoding="ascii").strip())


def load_pub(home: Path) -> bytes:
    from cryptography.hazmat.primitives import serialization

    seed = load_seed(home)
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

    key = Ed25519PrivateKey.from_private_bytes(seed)
    return key.public_key().public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw)


def load_config(home: Path) -> dict:
    path = home / "config.json"
    if not path.exists():
        raise SystemExit("нет конфигурации: выполните afm init")
    return json.loads(path.read_text(encoding="utf-8"))


def pub_from_did(did: str):
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

    if not did.startswith("did:key:z"):
        raise ValueError("поддерживается только did:key")
    raw = b58decode(did[len("did:key:z") :])
    if raw[:2] != b"\xed\x01":
        raise ValueError("не Ed25519 did:key")
    return Ed25519PublicKey.from_public_bytes(raw[2:])


def sign_object(obj: dict, tag: str, did: str, seed: bytes) -> dict:
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

    protected = jcs({"alg": "Ed25519", "created": now_rfc3339(), "kid": did + "#" + did.split(":")[-1]})
    protected_b64 = b64u(protected.encode("utf-8"))
    message = tag.encode("ascii") + b"\x00" + protected_b64.encode("ascii") + b"." + jcs(obj).encode("utf-8")
    signature = Ed25519PrivateKey.from_private_bytes(seed).sign(message)
    return {"protected": protected_b64, "signature": b64u(signature)}


def verify_object(obj: dict, entry: dict, tag: str, did: str) -> None:
    protected_b64 = entry["protected"]
    header = json.loads(b64u_dec(protected_b64).decode("utf-8"))
    if header.get("alg") != "Ed25519":
        raise ValueError("alg must be Ed25519")
    kid = header.get("kid", "")
    if not (kid == did or kid.startswith(did + "#")):
        raise ValueError("kid does not match author")
    message = tag.encode("ascii") + b"\x00" + protected_b64.encode("ascii") + b"." + jcs(obj).encode("utf-8")
    pub_from_did(did).verify(b64u_dec(entry["signature"]), message)


def manifest_cid(manifest: dict) -> str:
    return cid_json(jcs(manifest).encode("utf-8"))


def verify_manifest(manifest: dict) -> str:
    missing = [key for key in REQUIRED if key not in manifest]
    if missing:
        raise ValueError("нет обязательных полей: " + ", ".join(missing))
    signatures = manifest.get("signatures")
    if not isinstance(signatures, list) or not signatures:
        raise ValueError("нет подписи")
    body = {k: v for k, v in manifest.items() if k != "signatures"}
    verify_object(body, signatures[0], DOMAIN_MANIFEST, manifest["author"])
    if not CID_RE.match(manifest["artifact"]):
        raise ValueError("artifact не CID")
    if not re.fullmatch(r"[0-9a-f]{64}", manifest["chunk_root"]):
        raise ValueError("chunk_root должен быть 64 hex")
    if manifest["chunk_size"] != CHUNK:
        raise ValueError("chunk_size должен быть 262144")
    return manifest_cid(manifest)


# ---------- хранилище ----------


def db_path(home: Path) -> Path:
    return home / "index.db"


def db_open(home: Path) -> sqlite3.Connection:
    conn = sqlite3.connect(db_path(home), timeout=10)
    conn.row_factory = sqlite3.Row
    conn.execute("PRAGMA journal_mode=WAL")
    conn.execute("PRAGMA foreign_keys=ON")
    conn.executescript(
        """
        CREATE TABLE IF NOT EXISTS manifests (
          cid TEXT PRIMARY KEY,
          artifact TEXT NOT NULL,
          kind TEXT NOT NULL,
          name TEXT NOT NULL,
          version TEXT NOT NULL,
          description TEXT,
          tags TEXT,
          license TEXT,
          author TEXT,
          size INTEGER,
          media_type TEXT,
          chunk_root TEXT,
          created_at TEXT,
          body TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_kind ON manifests(kind);
        CREATE INDEX IF NOT EXISTS idx_name ON manifests(name);
        CREATE TABLE IF NOT EXISTS providers (
          cid TEXT NOT NULL,
          provider TEXT NOT NULL,
          transports TEXT NOT NULL,
          expires TEXT,
          PRIMARY KEY (cid, provider)
        );
        """
    )
    return conn


def index_manifest(conn: sqlite3.Connection, manifest: dict, cid: str) -> None:
    conn.execute(
        "INSERT OR REPLACE INTO manifests (cid, artifact, kind, name, version, description, tags, license, author, size, media_type, chunk_root, created_at, body)"
        " VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        (
            cid,
            manifest["artifact"],
            manifest["kind"],
            manifest["name"],
            manifest["version"],
            manifest.get("description", ""),
            ",".join(manifest.get("tags", [])),
            manifest.get("license", "unknown"),
            manifest["author"],
            manifest.get("size", 0),
            manifest.get("media_type", "application/octet-stream"),
            manifest.get("chunk_root", ""),
            manifest.get("created_at", ""),
            json.dumps(manifest, ensure_ascii=False, indent=2),
        ),
    )
    conn.commit()


def reindex(home: Path) -> int:
    conn = db_open(home)
    count = 0
    for path in sorted((home / "manifests").glob("*.json")):
        try:
            manifest = json.loads(path.read_text(encoding="utf-8"))
            cid = verify_manifest(manifest)
        except Exception as exc:  # noqa: BLE001
            print("пропуск %s: %s" % (path.name, exc), file=sys.stderr)
            continue
        if path.stem != cid:
            print("имя файла не совпадает с CID: %s" % path.name, file=sys.stderr)
        index_manifest(conn, manifest, cid)
        count += 1
    conn.close()
    return count


def index_one(home: Path, manifest: dict, cid: str) -> None:
    conn = db_open(home)
    try:
        index_manifest(conn, manifest, cid)
    finally:
        conn.close()


def save_manifest(home: Path, manifest: dict) -> str:
    cid = verify_manifest(manifest)
    (home / "manifests" / (cid + ".json")).write_text(
        json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    return cid


def blob_path(home: Path, cid: str) -> Path:
    return home / "blobs" / (cid + ".bin")


def install_blob(home: Path, cid: str, source: Path) -> None:
    target = blob_path(home, cid)
    if target.exists():
        return
    tmp = target.with_suffix(".tmp")
    tmp.write_bytes(source.read_bytes())
    os.replace(tmp, target)


# ---------- команды ----------


def cmd_init(args) -> int:
    home = home_dir(args.home)
    ensure_home(home)
    key = home / "keys" / "author.ed25519"
    if key.exists() and not args.force:
        print("ключ уже есть: %s" % key)
    else:
        seed = os.urandom(32)
        key.write_text(seed.hex() + "\n", encoding="ascii")
        try:
            os.chmod(key, 0o600)
        except OSError:
            pass
        print("ключ создан: %s" % key)
    pub = load_pub(home)
    did = "did:key:z" + b58encode(b"\xed\x01" + pub)
    config_path = home / "config.json"
    config = json.loads(config_path.read_text(encoding="utf-8")) if config_path.exists() else {}
    config.update({"afm": "0.1", "did": did, "home": str(home)})
    if args.ingest_token:
        config["ingest_token"] = args.ingest_token
    config_path.write_text(json.dumps(config, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    db_open(home).close()
    print("DID: %s" % did)
    return 0


def cmd_publish(args) -> int:
    home = home_dir(args.home)
    source = Path(args.path)
    if not source.is_file():
        raise SystemExit("нужен обычный файл: %s" % source)
    data = source.read_bytes()
    artifact = cid_raw(data)
    hashes, size = chunk_hashes(source)
    root = merkle_root(hashes).hex()
    manifest = {
        "afm": "0.1",
        "artifact": artifact,
        "kind": args.kind,
        "name": args.name or source.stem,
        "version": args.version,
        "media_type": args.media_type or (mimetypes.guess_type(source.name)[0] or "application/octet-stream"),
        "size": size,
        "chunk_root": root,
        "chunk_size": CHUNK,
        "license": args.license,
        "author": load_config(home)["did"],
        "created_at": now_rfc3339(),
        "access": "public",
    }
    if args.description:
        manifest["description"] = args.description
    if args.tags:
        manifest["tags"] = [tag.strip() for tag in args.tags.split(",") if tag.strip()]
    if args.homepage:
        manifest["homepage"] = args.homepage
    seed = load_seed(home)
    manifest["signatures"] = [sign_object(manifest, DOMAIN_MANIFEST, manifest["author"], seed)]
    cid = save_manifest(home, manifest)
    install_blob(home, artifact, source)
    index_one(home, manifest, cid)
    print("artifact: %s" % artifact)
    print("manifest: %s" % cid)
    print("chunk_root: %s" % root)
    if args.indexer:
        base = args.indexer.rstrip("/")
        token = args.token or load_config(home).get("ingest_token", "")
        put_json(base + "/afm/v0.1/manifests/" + cid, manifest, token)
        if args.upload:
            put_bytes(base + "/afm/v0.1/blobs/" + artifact, data, token)
        announce(base + "/afm/v0.1/messages", base, manifest, artifact, seed, token)
        print("объявлено: %s" % base)
    return 0


def http_json(url: str, payload: dict | None = None, token: str = "", method: str = "GET"):
    data = json.dumps(payload, ensure_ascii=False).encode("utf-8") if payload is not None else None
    request = Request(url, data=data, method=method)
    request.add_header("Content-Type", "application/json")
    if token:
        request.add_header("X-AFM-Token", token)
    with urlopen(request, timeout=20) as response:
        body = response.read()
    return json.loads(body.decode("utf-8")) if body else {}


def put_json(url: str, payload: dict, token: str) -> None:
    data = json.dumps(payload, ensure_ascii=False).encode("utf-8")
    request = Request(url, data=data, method="PUT")
    request.add_header("Content-Type", "application/json")
    request.add_header("X-AFM-Token", token)
    with urlopen(request, timeout=20) as response:
        response.read()


def put_bytes(url: str, data: bytes, token: str) -> None:
    request = Request(url, data=data, method="PUT")
    request.add_header("Content-Type", "application/octet-stream")
    request.add_header("X-AFM-Token", token)
    with urlopen(request, timeout=60) as response:
        response.read()


def announce(url: str, base: str, manifest: dict, artifact: str, seed: bytes, token: str) -> None:
    did = manifest["author"]
    envelope = {
        "afm": "0.1",
        "type": "ANNOUNCE",
        "id": str(uuid.uuid4()),
        "sender": did,
        "created_at": now_rfc3339(),
        "payload": {
            "manifest": manifest_cid(manifest),
            "artifact": artifact,
            "transports": [base],
            "ttl": 3600,
        },
    }
    envelope["signature"] = sign_object(envelope, DOMAIN_MESSAGE, did, seed)
    request = Request(url, data=json.dumps(envelope, ensure_ascii=False).encode("utf-8"), method="POST")
    request.add_header("Content-Type", "application/json")
    with urlopen(request, timeout=20) as response:
        response.read()


def cmd_verify(args) -> int:
    home = home_dir(args.home)
    if args.cid:
        path = home / "manifests" / (args.cid + ".json")
        if not path.exists():
            raise SystemExit("манифест не найден: %s" % args.cid)
    else:
        path = Path(args.path)
    manifest = json.loads(path.read_text(encoding="utf-8"))
    cid = verify_manifest(manifest)
    print("манифест: %s" % cid)
    print("подпись: ok")
    print("артефакт: %s" % manifest["artifact"])
    blob = blob_path(home, manifest["artifact"])
    if blob.exists():
        ok = verify_chunks(blob, manifest["chunk_root"]) and cid_raw(blob.read_bytes()) == manifest["artifact"]
        print("байты: %s" % ("ok" if ok else "НЕ СОВПАЛИ"))
        return 0 if ok else 1
    print("байты: локально отсутствуют")
    return 0


def cmd_reindex(args) -> int:
    count = reindex(home_dir(args.home))
    print("проиндексировано: %d" % count)
    return 0


def cmd_search(args) -> int:
    base = args.indexer.rstrip("/")
    query = "/afm/v0.1/search?" + "q=" + (args.query or "") + "&limit=" + str(args.limit)
    if args.kind:
        query += "&kind=" + args.kind
    data = http_json(base + query)
    for item in data.get("items", []):
        print("%-28s %-10s %-12s %s" % (item["name"][:28], item["version"][:10], item["kind"][:12], item["cid"]))
    print("всего: %d" % data.get("total", 0))
    return 0


# ---------- сервер ----------


CSS = """
:root { --bg:#0f1216; --panel:#171c22; --text:#e6e8ea; --muted:#9aa4af; --accent:#e8a33d; --line:#242c35; }
* { box-sizing: border-box; }
body { margin:0; background:var(--bg); color:var(--text); font:16px/1.55 -apple-system,Segoe UI,Roboto,sans-serif; }
a { color:var(--accent); text-decoration:none; }
a:hover { text-decoration:underline; }
header { padding:28px 20px 18px; border-bottom:1px solid var(--line); }
main { max-width:900px; margin:0 auto; padding:20px; }
h1 { margin:0 0 6px; font-size:26px; }
.sub { color:var(--muted); }
form { display:flex; gap:8px; margin:18px 0; }
input { flex:1; padding:10px 12px; border:1px solid var(--line); border-radius:6px; background:var(--panel); color:var(--text); }
button { padding:10px 16px; border:0; border-radius:6px; background:var(--accent); color:#14181c; font-weight:600; cursor:pointer; }
.card { border:1px solid var(--line); border-radius:8px; padding:14px 16px; margin:12px 0; background:var(--panel); }
.card h2 { margin:0 0 4px; font-size:18px; }
.meta { color:var(--muted); font-size:14px; }
code { font-family:ui-monospace,Consolas,monospace; font-size:13px; word-break:break-all; }
footer { color:var(--muted); padding:24px 20px; border-top:1px solid var(--line); font-size:14px; }
""".strip()


def split_base(path: str):
    """Отделяет внешний префикс размещения (/afm) от внутреннего маршрута."""
    if path == "/afm" or path.startswith("/afm/"):
        return "/afm", path[4:] or "/"
    return "", path


def page(title: str, body: str, site: str, base: str = "") -> bytes:
    doc = (
        "<!doctype html><html lang=\"ru\"><head><meta charset=\"utf-8\">"
        "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">"
        "<title>%s</title><style>%s</style></head><body>"
        "<header><h1>%s</h1><div class=\"sub\">Пилотный узел AFM: подписанные артефакты, проверка CID, HTTP Range</div></header>"
        "<main>%s</main>"
        "<footer>Пилотный контур. Лицензии артефактов указаны в манифестах. "
        "Протокол: <a href=\"%s/spec\">спецификация</a>. Не является эталонной реализацией.</footer>"
        "</body></html>"
    ) % (html.escape(title), CSS, html.escape(site), body, base)
    return doc.encode("utf-8")


def render_list(items, base: str) -> str:
    if not items:
        return "<p class=\"sub\">Ничего не найдено.</p>"
    out = []
    for item in items:
        tags = item["tags"] or ""
        out.append(
            "<article class=\"card\"><h2><a href=\"%s/artifact/%s\">%s</a> <span class=\"meta\">%s</span></h2>"
            "<div class=\"meta\">%s · %s · %s · %s байт</div>"
            "<div class=\"meta\">%s</div>"
            "<div class=\"meta\"><code>%s</code></div></article>"
            % (
                base,
                item["cid"],
                html.escape(item["name"]),
                html.escape(item["version"]),
                html.escape(item["kind"]),
                html.escape(item["license"] or "unknown"),
                html.escape(tags),
                item["size"],
                html.escape(item["description"] or ""),
                item["cid"],
            )
        )
    return "".join(out)


class Handler(BaseHTTPRequestHandler):
    server_version = "afm-pilot/0.1"
    home: Path = Path(".")
    site: str = "AFM pilot"
    token: str = ""

    def log_message(self, fmt, *args):  # noqa: A003
        sys.stderr.write("%s %s\n" % (self.address_string(), fmt % args))

    def _send(self, code: int, body: bytes, ctype: str, extra=None):
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("X-Content-Type-Options", "nosniff")
        if ctype.startswith("text/html"):
            self.send_header("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'")
        for key, value in (extra or {}).items():
            self.send_header(key, value)
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)

    def _json(self, code: int, payload: dict):
        self._send(code, json.dumps(payload, ensure_ascii=False).encode("utf-8"), "application/json; charset=utf-8")

    def _auth(self) -> bool:
        if not self.token:
            return True
        return secrets.compare_digest(self.headers.get("X-AFM-Token", ""), self.token)

    def do_HEAD(self):  # noqa: N802
        self.do_GET()

    def do_GET(self):  # noqa: N802
        parsed = urlparse(self.path)
        base, path = split_base(parsed.path)
        if path in ("/", "/index.html"):
            return self._portal(parse_qs(parsed.query), base)
        if path == "/healthz":
            return self._json(200, {"status": "ok", "afm": "0.1", "time": now_rfc3339()})
        if path.startswith("/v0.1/manifest/"):
            return self._manifest(path.rsplit("/", 1)[-1])
        if path.startswith("/v0.1/search"):
            return self._search(parse_qs(parsed.query))
        if path.startswith("/artifact/"):
            return self._artifact(path.rsplit("/", 1)[-1], base)
        if path.startswith("/blob/"):
            return self._blob(path.rsplit("/", 1)[-1])
        if path == "/spec":
            return self._spec()
        return self._json(404, {"error": "not_found"})

    def do_PUT(self):  # noqa: N802
        parsed = urlparse(self.path)
        base, path = split_base(parsed.path)
        if not self._auth():
            return self._json(403, {"error": "forbidden"})
        if path.startswith("/v0.1/manifests/"):
            return self._put_manifest(path.rsplit("/", 1)[-1])
        if path.startswith("/v0.1/blobs/"):
            return self._put_blob(path.rsplit("/", 1)[-1])
        return self._json(404, {"error": "not_found"})

    def do_POST(self):  # noqa: N802
        base, path = split_base(urlparse(self.path).path)
        if path != "/v0.1/messages":
            return self._json(404, {"error": "not_found"})
        if not self._auth():
            return self._json(403, {"error": "forbidden"})
        length = int(self.headers.get("Content-Length", "0"))
        if length <= 0 or length > MAX_MESSAGE:
            return self._json(413, {"error": "bad_size"})
        try:
            envelope = json.loads(self.rfile.read(length).decode("utf-8"))
            body = {k: v for k, v in envelope.items() if k != "signature"}
            verify_object(body, envelope["signature"], DOMAIN_MESSAGE, envelope["sender"])
        except Exception as exc:  # noqa: BLE001
            return self._json(400, {"error": "bad_envelope", "detail": str(exc)})
        if envelope.get("type") == "ANNOUNCE":
            payload = envelope.get("payload", {})
            cid = payload.get("manifest", "")
            if not CID_RE.match(cid):
                return self._json(400, {"error": "bad_cid"})
            conn = db_open(self.home)
            conn.execute(
                "INSERT OR REPLACE INTO providers (cid, provider, transports, expires) VALUES (?,?,?,?)",
                (cid, envelope["sender"], json.dumps(payload.get("transports", [])), payload.get("expires", "")),
            )
            conn.commit()
            conn.close()
            return self._json(202, {"status": "accepted", "cid": cid})
        return self._json(202, {"status": "ignored", "type": envelope.get("type")})

    # --- handlers ---

    def _portal(self, query, base: str):
        q = (query.get("q") or [""])[0]
        kind = (query.get("kind") or [""])[0]
        conn = db_open(self.home)
        sql = "SELECT * FROM manifests"
        where, params = [], []
        if q:
            where.append("(name LIKE ? OR description LIKE ? OR tags LIKE ?)")
            params += ["%%%s%%" % q] * 3
        if kind:
            where.append("kind = ?")
            params.append(kind)
        if where:
            sql += " WHERE " + " AND ".join(where)
        sql += " ORDER BY created_at DESC LIMIT 100"
        rows = conn.execute(sql, params).fetchall()
        kinds = [r["kind"] for r in conn.execute("SELECT DISTINCT kind FROM manifests ORDER BY kind")]
        conn.close()
        options = "".join(
            "<option value=\"%s\"%s>%s</option>" % (html.escape(k), " selected" if k == kind else "", html.escape(k))
            for k in kinds
        )
        form = (
            "<form method=\"get\" action=\"%s/\"><input name=\"q\" value=\"%s\" placeholder=\"поиск по имени, тегам, описанию\">"
            "<select name=\"kind\" style=\"padding:10px;border-radius:6px;border:1px solid var(--line);background:var(--panel);color:var(--text)\">"
            "<option value=\"\">все типы</option>%s</select><button>Найти</button></form>"
        ) % (base, html.escape(q), options)
        total = len(rows)
        body = form + "<p class=\"sub\">Артефактов: %d</p>" % total + render_list(rows, base)
        self._send(200, page("AFM pilot", body, self.site, base), "text/html; charset=utf-8")

    def _artifact(self, cid, base: str):
        conn = db_open(self.home)
        row = conn.execute("SELECT * FROM manifests WHERE cid = ?", (cid,)).fetchone()
        conn.close()
        if not row:
            return self._send(404, page("Не найдено", "<p>Артефакт не найден.</p>", self.site, base), "text/html; charset=utf-8")
        manifest = json.loads(row["body"])
        rows = "".join(
            "<tr><td>%s</td><td><code>%s</code></td></tr>" % (html.escape(k), html.escape(str(v)))
            for k, v in sorted(manifest.items())
            if k not in ("signatures",)
        )
        body = (
            "<p><a href=\"%s/\">назад</a></p><h2>%s %s</h2>"
            "<p class=\"meta\">%s · %s · %s байт · лицензия %s</p>"
            "<p>%s</p>"
            "<p><a href=\"%s/blob/%s\">скачать артефакт</a> · <a href=\"%s/v0.1/manifest/%s\">манифест JSON</a></p>"
            "<table style=\"width:100%%;border-collapse:collapse\">%s</table>"
            "<p class=\"meta\">Проверка: CID артефакта считается по всем байтам, подпись Ed25519 проверена при индексации.</p>"
        ) % (
            base,
            html.escape(row["name"]),
            html.escape(row["version"]),
            html.escape(row["kind"]),
            html.escape(row["license"] or "unknown"),
            row["size"],
            html.escape(row["license"] or "unknown"),
            html.escape(row["description"] or ""),
            base,
            html.escape(row["artifact"]),
            base,
            html.escape(cid),
            rows,
        )
        self._send(200, page(row["name"], body, self.site, base), "text/html; charset=utf-8")

    def _manifest(self, cid):
        if not CID_RE.match(cid):
            return self._json(400, {"error": "bad_cid"})
        path = self.home / "manifests" / (cid + ".json")
        if not path.exists():
            return self._json(404, {"error": "not_found"})
        self._send(200, path.read_bytes(), "application/json; charset=utf-8")

    def _search(self, query):
        q = (query.get("q") or [""])[0]
        kind = (query.get("kind") or [""])[0]
        limit = min(int((query.get("limit") or ["50"])[0] or 50), 200)
        conn = db_open(self.home)
        sql = "SELECT cid, artifact, name, version, kind, license, size, author, description, tags FROM manifests"
        where, params = [], []
        if q:
            where.append("(name LIKE ? OR description LIKE ? OR tags LIKE ?)")
            params += ["%%%s%%" % q] * 3
        if kind:
            where.append("kind = ?")
            params.append(kind)
        if where:
            sql += " WHERE " + " AND ".join(where)
        sql += " ORDER BY created_at DESC LIMIT ?"
        params.append(limit)
        rows = conn.execute(sql, params).fetchall()
        conn.close()
        self._json(200, {"total": len(rows), "items": [dict(r) for r in rows]})

    def _blob(self, cid):
        if not CID_RE.match(cid):
            return self._json(400, {"error": "bad_cid"})
        path = blob_path(self.home, cid)
        if not path.exists():
            return self._json(404, {"error": "not_found"})
        size = path.stat().st_size
        start, end = 0, size - 1
        header = self.headers.get("Range")
        code = 200
        extra = {"Accept-Ranges": "bytes"}
        if header and header.startswith("bytes="):
            spec = header[6:].split(",")[0].strip()
            left, _, right = spec.partition("-")
            try:
                if left:
                    start = int(left)
                    if right:
                        end = min(int(right), size - 1)
                elif right:
                    start = max(0, size - int(right))
                code = 206
                extra["Content-Range"] = "bytes %d-%d/%d" % (start, end, size)
            except ValueError:
                return self._json(416, {"error": "bad_range"})
        length = max(0, end - start + 1)
        self.send_response(code)
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Content-Length", str(length))
        for key, value in extra.items():
            self.send_header(key, value)
        self.send_header("X-Content-Type-Options", "nosniff")
        self.end_headers()
        if self.command == "HEAD":
            return
        with path.open("rb") as fh:
            fh.seek(start)
            left = length
            while left > 0:
                block = fh.read(min(65536, left))
                if not block:
                    break
                self.wfile.write(block)
                left -= len(block)

    def _spec(self):
        spec = Path("/opt/afm/spec/afm-v0.1.md")
        if not spec.exists():
            return self._send(404, b"spec not installed", "text/plain; charset=utf-8")
        self._send(200, spec.read_bytes(), "text/plain; charset=utf-8")

    def _put_manifest(self, cid):
        if not CID_RE.match(cid):
            return self._json(400, {"error": "bad_cid"})
        length = int(self.headers.get("Content-Length", "0"))
        if length <= 0 or length > MAX_MANIFEST:
            return self._json(413, {"error": "bad_size"})
        try:
            manifest = json.loads(self.rfile.read(length).decode("utf-8"))
            actual = verify_manifest(manifest)
        except Exception as exc:  # noqa: BLE001
            return self._json(400, {"error": "bad_manifest", "detail": str(exc)})
        if actual != cid:
            return self._json(409, {"error": "cid_mismatch", "actual": actual})
        (self.home / "manifests" / (cid + ".json")).write_text(
            json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )
        index_one(self.home, manifest, cid)
        return self._json(201, {"status": "stored", "cid": cid})

    def _put_blob(self, cid):
        if not CID_RE.match(cid):
            return self._json(400, {"error": "bad_cid"})
        length = int(self.headers.get("Content-Length", "0"))
        if length <= 0 or length > MAX_BLOB:
            return self._json(413, {"error": "bad_size"})
        data = self.rfile.read(length)
        if cid_raw(data) != cid:
            return self._json(409, {"error": "cid_mismatch"})
        target = blob_path(self.home, cid)
        tmp = target.with_suffix(".tmp")
        tmp.write_bytes(data)
        os.replace(tmp, target)
        return self._json(201, {"status": "stored", "bytes": len(data)})


def cmd_serve(args) -> int:
    home = home_dir(args.home)
    ensure_home(home)
    config = load_config(home)
    reindex(home)
    Handler.home = home
    Handler.site = args.site_name
    Handler.token = os.environ.get("AFM_TOKEN", config.get("ingest_token", ""))
    server = ThreadingHTTPServer((args.host, args.port), Handler)
    print("слушаю http://%s:%d, каталог: %s" % (args.host, args.port, home))
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
    return 0


def cmd_selftest(args) -> int:
    example = Path(args.example)
    manifest = json.loads(example.read_text(encoding="utf-8"))
    cid = verify_manifest(manifest)
    hashes, size = chunk_hashes(Path(args.demo)) if args.demo else ([], 0)
    print("манифест: %s" % cid)
    print("подпись: ok")
    if args.demo:
        print("размер: %d (в манифесте %d)" % (size, manifest["size"]))
        print("chunk_root: %s" % merkle_root(hashes).hex())
        print("artifact: %s" % cid_raw(Path(args.demo).read_bytes()))
    return 0


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(prog="afm", description="AFM pilot node")
    parser.add_argument("--home", default=None, help="каталог узла, по умолчанию ~/.afm")
    common = argparse.ArgumentParser(add_help=False)
    common.add_argument("--home", default=argparse.SUPPRESS, help="каталог узла")
    sub = parser.add_subparsers(dest="command", required=True)

    p = sub.add_parser("init", help="создать ключ и каталог узла", parents=[common])
    p.add_argument("--force", action="store_true")
    p.add_argument("--ingest-token", default="")
    p.set_defaults(func=cmd_init)

    p = sub.add_parser("publish", help="опубликовать файл", parents=[common])
    p.add_argument("path")
    p.add_argument("--kind", default="document")
    p.add_argument("--name", default="")
    p.add_argument("--version", default="0.1.0")
    p.add_argument("--license", default="unknown")
    p.add_argument("--description", default="")
    p.add_argument("--tags", default="")
    p.add_argument("--media-type", default="")
    p.add_argument("--homepage", default="")
    p.add_argument("--indexer", default="")
    p.add_argument("--token", default="")
    p.add_argument("--upload", action="store_true")
    p.set_defaults(func=cmd_publish)

    p = sub.add_parser("verify", help="проверить манифест и байты", parents=[common])
    p.add_argument("path", nargs="?", default="")
    p.add_argument("--cid", default="")
    p.set_defaults(func=cmd_verify)

    p = sub.add_parser("reindex", help="перестроить индекс из манифестов", parents=[common])
    p.set_defaults(func=cmd_reindex)

    p = sub.add_parser("search", help="поиск на индексере", parents=[common])
    p.add_argument("query", nargs="?", default="")
    p.add_argument("--indexer", required=True)
    p.add_argument("--kind", default="")
    p.add_argument("--limit", type=int, default=20)
    p.set_defaults(func=cmd_search)

    p = sub.add_parser("serve", help="запустить узел и портал", parents=[common])
    p.add_argument("--host", default="127.0.0.1")
    p.add_argument("--port", type=int, default=8081)
    p.add_argument("--site-name", default="AFM pilot")
    p.set_defaults(func=cmd_serve)

    p = sub.add_parser("selftest", help="проверка на эталонном примере", parents=[common])
    p.add_argument("--example", required=True)
    p.add_argument("--demo", default="")
    p.set_defaults(func=cmd_selftest)

    args = parser.parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    raise SystemExit(main())

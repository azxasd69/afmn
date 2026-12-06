"""Публикация корпуса AFMN: локальная подпись, затем запись в узел по HTTP.

Корпус описан в corpus/corpus.json. Инструмент идемпотентен: повторная
публикация тех же байтов даёт тот же CID, запись в узел перезаписывает
манифест и блоб.

Примеры:
    py314 tools/publish/publish_corpus.py --dry-run
    py314 tools/publish/publish_corpus.py --only afm-spec --only afm-quickstart
    py314 tools/publish/publish_corpus.py --report corpus-report.json
"""
from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_HOME = ROOT / ".publish"
DEFAULT_BASE = "https://afmn.tech"
DEFAULT_TOKEN = Path(r"D:\dev\keys\afm-indexer.token")
DEFAULT_AFM = Path(r"D:\dev\cache\afm-target\release\afm.exe")

CID_LINE = re.compile(r"^(artifact|manifest|chunk_root|cid):\s*(\S+)$", re.MULTILINE)


def load_corpus(path: Path) -> list[dict]:
    data = json.loads(path.read_text(encoding="utf-8"))
    defaults = data.get("defaults", {})
    items = []
    for raw in data.get("items", []):
        item = dict(defaults)
        item.update(raw)
        for field in ("name", "path", "version", "kind", "license"):
            if not item.get(field):
                raise SystemExit(f"в записи {raw} нет поля {field}")
        items.append(item)
    return items


def publish_local(afm: Path, item: dict, home: Path) -> dict:
    file_path = ROOT / item["path"]
    if not file_path.is_file():
        raise SystemExit(f"нет файла {file_path}")
    command = [
        str(afm), "publish", str(file_path),
        "--kind", item["kind"],
        "--name", item["name"],
        "--version", item["version"],
        "--license", item["license"],
        "--description", item["description"],
        "--media-type", item["media_type"],
        "--tags", ",".join(item["tags"]),
        "--home", str(home),
    ]
    result = subprocess.run(command, capture_output=True, text=True, encoding="utf-8")
    if result.returncode != 0:
        raise SystemExit(f"{item['name']}: ошибка публикации\n{result.stdout}\n{result.stderr}")
    found = dict(CID_LINE.findall(result.stdout))
    if "artifact" not in found or "manifest" not in found:
        raise SystemExit(f"{item['name']}: не разобран вывод\n{result.stdout}")
    return found


def put(url: str, body: bytes, token: str, content_type: str) -> tuple[int, str]:
    request = urllib.request.Request(url, data=body, method="PUT")
    request.add_header("X-AFM-Token", token)
    request.add_header("Content-Type", content_type)
    try:
        with urllib.request.urlopen(request, timeout=60) as response:
            return response.status, response.read(200).decode("utf-8", "replace")
    except urllib.error.HTTPError as error:
        return error.code, error.read(200).decode("utf-8", "replace")


def main() -> int:
    parser = argparse.ArgumentParser(description="Публикация корпуса AFMN")
    parser.add_argument("--corpus", default=str(ROOT / "corpus" / "corpus.json"))
    parser.add_argument("--afm", default=str(DEFAULT_AFM))
    parser.add_argument("--home", default=str(DEFAULT_HOME))
    parser.add_argument("--base", default=DEFAULT_BASE)
    parser.add_argument("--token-file", default=str(DEFAULT_TOKEN))
    parser.add_argument("--only", action="append", default=[])
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("--report", default="")
    args = parser.parse_args()

    items = load_corpus(Path(args.corpus))
    if args.only:
        wanted = set(args.only)
        items = [item for item in items if item["name"] in wanted]
        missing = wanted - {item["name"] for item in items}
        if missing:
            raise SystemExit(f"не найдены записи: {', '.join(sorted(missing))}")

    afm = Path(args.afm)
    home = Path(args.home)
    base = args.base.rstrip("/")
    token = ""
    token_path = Path(args.token_file)
    if not args.dry_run:
        if not token_path.is_file():
            raise SystemExit(f"нет файла токена {token_path}")
        token = token_path.read_text(encoding="utf-8").strip()
        if not token_ok(token):
            raise SystemExit("токен пустой")
    if not afm.is_file():
        raise SystemExit(f"нет бинаря {afm}: соберите cargo build --release -p afm-cli")

    home.mkdir(parents=True, exist_ok=True)
    report = []
    failures = 0
    print(f"{'имя':32} {'версия':9} {'манифест':<58} {'байт':>9}")
    for item in items:
        cids = publish_local(afm, item, home)
        manifest_cid = cids["manifest"]
        artifact_cid = cids["artifact"]
        manifest_path = home / "manifests" / f"{manifest_cid}.json"
        blob_path = home / "blobs" / f"{artifact_cid}.bin"
        size = blob_path.stat().st_size
        record = {
            "name": item["name"],
            "version": item["version"],
            "license": item["license"],
            "path": item["path"],
            "artifact": artifact_cid,
            "manifest": manifest_cid,
            "size": size,
            "status": "local",
        }
        if not args.dry_run:
            status_manifest, body_manifest = put(
                f"{base}/v0.1/manifests/{manifest_cid}",
                manifest_path.read_bytes(), token, "application/json")
            status_blob, body_blob = put(
                f"{base}/v0.1/blobs/{artifact_cid}",
                blob_path.read_bytes(), token, "application/octet-stream")
            record["manifest_status"] = status_manifest
            record["blob_status"] = status_blob
            if status_manifest == 201 and status_blob == 201:
                record["status"] = "published"
            else:
                record["status"] = "failed"
                record["error"] = f"{body_manifest} {body_blob}".strip()
                failures += 1
        report.append(record)
        print(f"{item['name']:32} {item['version']:9} {manifest_cid:<58} {size:>9} {record['status']}")

    print(f"\nвсего: {len(report)}, опубликовано: {sum(1 for r in report if r['status'] == 'published')}, "
          f"ошибок: {failures}, режим: {'dry-run' if args.dry_run else base}")
    if args.report:
        Path(args.report).write_text(
            json.dumps({"base": base, "items": report}, ensure_ascii=False, indent=2) + "\n",
            encoding="utf-8", newline="\n")
        print(f"отчёт: {args.report}")
    return 1 if failures else 0


def token_ok(value: str) -> bool:
    return bool(value) and len(value) >= 8


if __name__ == "__main__":
    sys.exit(main())

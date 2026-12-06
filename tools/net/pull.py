"""Скачивание артефакта AFMN из сети с проверкой CID и дерева Меркла.

Порядок: манифест по CID, блоб кусками по Range, сверка размера, CID байтов
и chunk_root, запись в локальный узел, затем проверка подписи через afm verify.

Примеры:
    py314 tools/net/pull.py bagaaiera23voptwqzlqwcjcq3b3evtugcivfwzpfc6t4ynsws6zhm7veazcq
    py314 tools/net/pull.py <manifest-cid> --from https://afmn.tech --home %USERPROFILE%\\.afm
    py314 tools/net/pull.py <manifest-cid> --out D:\\tmp\\quickstart.md
"""
from __future__ import annotations

import argparse
import base64
import hashlib
import json
import shutil
import subprocess
import sys
import urllib.error
import urllib.request
from pathlib import Path

CHUNK_SIZE = 262_144
DEFAULT_BASE = "https://afmn.tech"
DEFAULT_HOME = Path.home() / ".afm"
DEFAULT_AFM = Path(r"D:\dev\cache\afm-target\release\afm.exe")


def get(url: str, headers: dict | None = None) -> bytes:
    request = urllib.request.Request(url, headers=headers or {})
    with urllib.request.urlopen(request, timeout=60) as response:
        return response.read()


def cid_raw(data: bytes) -> str:
    digest = hashlib.sha256(data).digest()
    return "b" + base64.b32encode(b"\x01\x55\x12\x20" + digest).decode().lower().rstrip("=")


def chunk_hashes(data: bytes) -> list[bytes]:
    hashes = []
    for offset in range(0, len(data), CHUNK_SIZE):
        chunk = data[offset:offset + CHUNK_SIZE]
        hashes.append(hashlib.sha256(b"\x00" + chunk).digest())
    if not hashes:
        hashes.append(hashlib.sha256(b"\x00").digest())
    return hashes


def merkle_root(hashes: list[bytes]) -> bytes:
    level = list(hashes)
    while len(level) > 1:
        next_level = []
        index = 0
        while index + 1 < len(level):
            next_level.append(hashlib.sha256(b"\x01" + level[index] + level[index + 1]).digest())
            index += 2
        if index < len(level):
            next_level.append(level[index])
        level = next_level
    return level[0]


def download(base: str, artifact: str, size: int) -> bytes:
    parts: list[bytes] = []
    offset = 0
    while offset < size:
        end = min(offset + CHUNK_SIZE - 1, size - 1)
        headers = {"Range": f"bytes={offset}-{end}"}
        try:
            piece = get(f"{base}/blob/{artifact}", headers)
        except urllib.error.HTTPError as error:
            if error.code == 206 or error.code == 200:
                piece = error.read()
            else:
                raise
        if not piece:
            raise SystemExit(f"пустой ответ на кусок {offset}")
        parts.append(piece)
        offset += len(piece)
    return b"".join(parts)


def main() -> int:
    parser = argparse.ArgumentParser(description="Скачивание артефакта AFMN с проверкой")
    parser.add_argument("cid", help="CID манифеста")
    parser.add_argument("--from", dest="base", default=DEFAULT_BASE, help="адрес узла")
    parser.add_argument("--home", default=str(DEFAULT_HOME), help="локальный узел")
    parser.add_argument("--afm", default=str(DEFAULT_AFM), help="бинарь afm для проверки подписи")
    parser.add_argument("--out", default="", help="сохранить блоб отдельным файлом")
    parser.add_argument("--check", default="", help="проверить локальный файл вместо скачивания")
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args()

    base = args.base.rstrip("/")
    home = Path(args.home)

    try:
        manifest_bytes = get(f"{base}/v0.1/manifest/{args.cid}")
    except urllib.error.HTTPError as error:
        print(f"манифест не получен: HTTP {error.code}")
        return 1
    manifest = json.loads(manifest_bytes.decode("utf-8"))

    artifact = manifest.get("artifact", "")
    size = int(manifest.get("size", 0))
    expected_root = manifest.get("chunk_root", "")
    if not artifact or not expected_root:
        print("в манифесте нет artifact или chunk_root")
        return 1

    if args.check:
        data = Path(args.check).read_bytes()
    else:
        data = download(base, artifact, size)
    if len(data) != size:
        print(f"размер не совпал: получено {len(data)}, ожидалось {size}")
        return 1
    actual_cid = cid_raw(data)
    if actual_cid != artifact:
        print(f"CID байтов не совпал: {actual_cid} вместо {artifact}")
        return 1
    actual_root = merkle_root(chunk_hashes(data)).hex()
    if actual_root != expected_root:
        print(f"chunk_root не совпал: {actual_root} вместо {expected_root}")
        return 1

    if args.check:
        print(f"файл: {args.check}")
        cid_state = "совпадает" if actual_cid == artifact else "НЕ совпадает"
        root_state = "совпадает" if actual_root == expected_root else "НЕ совпадает"
        print(f"artifact: {actual_cid} ({cid_state})")
        print(f"chunk_root: {root_state}")
        return 0 if actual_cid == artifact and actual_root == expected_root else 1

    (home / "manifests").mkdir(parents=True, exist_ok=True)
    (home / "blobs").mkdir(parents=True, exist_ok=True)
    (home / "manifests" / f"{args.cid}.json").write_bytes(manifest_bytes)
    (home / "blobs" / f"{artifact}.bin").write_bytes(data)
    if args.out:
        Path(args.out).write_bytes(data)

    signature = "не проверялась"
    afm = Path(args.afm)
    if afm.is_file():
        result = subprocess.run([str(afm), "verify", "--cid", args.cid, "--home", str(home)],
                                capture_output=True, text=True, encoding="utf-8")
        signature = "ok" if result.returncode == 0 else "ОШИБКА"
        if result.returncode != 0:
            print(result.stdout.strip())
            print(result.stderr.strip())

    summary = {
        "manifest": args.cid,
        "artifact": artifact,
        "name": manifest.get("name"),
        "version": manifest.get("version"),
        "license": manifest.get("license"),
        "size": size,
        "chunk_root": actual_root,
        "signature": signature,
        "home": str(home),
    }
    if args.json:
        print(json.dumps(summary, ensure_ascii=False, indent=2))
    else:
        print(f"{summary['name']} {summary['version']} ({summary['license']})")
        print(f"artifact: {artifact}")
        print(f"размер: {size}, chunk_root: {actual_root}")
        print(f"подпись: {signature}, каталог: {home}")
        print(f"прочитать: afm cat {artifact} --home {home}")
    return 0 if signature in ("ok", "не проверялась") else 1


if __name__ == "__main__":
    sys.exit(main())

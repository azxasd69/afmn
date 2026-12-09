"""Сверка каталога узла с корпусом в репозитории.

Для каждой записи corpus/corpus.json считает CID файла и сравнивает с тем,
что отдаёт узел по имени артефакта. Проверяет также версию и лицензию.

Пример:
    py314 tools/publish/check_corpus.py
    py314 tools/publish/check_corpus.py --base https://afmn.tech
"""
from __future__ import annotations

import argparse
import json
import subprocess
import sys
import urllib.parse
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_AFM = Path(r"D:\dev\cache\afm-target\release\afm.exe")


def load(path: Path) -> list[dict]:
    data = json.loads(path.read_text(encoding="utf-8"))
    defaults = data.get("defaults", {})
    items = []
    for raw in data.get("items", []):
        item = dict(defaults)
        item.update(raw)
        items.append(item)
    return items


def local_cid(afm: Path, path: Path) -> str:
    result = subprocess.run([str(afm), "cid", str(path)], capture_output=True, text=True, encoding="utf-8")
    if result.returncode != 0:
        raise SystemExit(f"{path}: {result.stderr.strip()}")
    for line in result.stdout.splitlines():
        if line.startswith("artifact:"):
            return line.split(":", 1)[1].strip()
    raise SystemExit(f"{path}: нет строки artifact")


def version_key(value: str) -> tuple:
    parts = []
    for part in str(value).split("."):
        try:
            parts.append(int(part))
        except ValueError:
            parts.append(0)
    return tuple(parts)


def fetch(base: str, name: str) -> dict | None:
    query = urllib.parse.urlencode({"q": name, "limit": 50})
    with urllib.request.urlopen(f"{base}/v0.1/search?{query}", timeout=30) as response:
        data = json.loads(response.read().decode("utf-8"))
    matches = [item for item in data.get("items", []) if item.get("name") == name]
    if not matches:
        return None
    return max(matches, key=lambda item: version_key(item.get("version", "")))


def main() -> int:
    parser = argparse.ArgumentParser(description="Сверка каталога с корпусом")
    parser.add_argument("--corpus", default=str(ROOT / "corpus" / "corpus.json"))
    parser.add_argument("--afm", default=str(DEFAULT_AFM))
    parser.add_argument("--base", default="https://afmn.tech")
    args = parser.parse_args()

    items = load(Path(args.corpus))
    afm = Path(args.afm)
    base = args.base.rstrip("/")
    problems = 0
    print(f"{'имя':28} {'версия':8} {'CID':6} {'лицензия':6}")
    for item in items:
        path = ROOT / item["path"]
        cid = local_cid(afm, path)
        remote = fetch(base, item["name"])
        if remote is None:
            print(f"{item['name']:28} {item['version']:8} нет в каталоге")
            problems += 1
            continue
        cid_ok = remote.get("artifact") == cid
        version_ok = remote.get("version") == item["version"]
        license_ok = remote.get("license") == item["license"]
        if not (cid_ok and version_ok and license_ok):
            problems += 1
            details = []
            if not cid_ok:
                details.append(f"cid {remote.get('artifact')}")
            if not version_ok:
                details.append(f"версия {remote.get('version')}")
            if not license_ok:
                details.append(f"лицензия {remote.get('license')}")
            print(f"{item['name']:28} {item['version']:8} РАСХОЖДЕНИЕ: {', '.join(details)}")
        else:
            print(f"{item['name']:28} {item['version']:8} ok     ok")
    print(f"\nвсего: {len(items)}, расхождений: {problems}")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())

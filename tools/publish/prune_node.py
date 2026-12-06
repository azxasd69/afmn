#!/usr/bin/env python3
"""Удаление устаревших манифестов и осиротевших блобов из хранилища узла.

Аргументы: список CID манифестов. Каждый файл и связанный блоб переносятся
в каталог резервной копии, затем печатается итог. Служба перезапускается
отдельно.
"""
import json
import shutil
import sys
import time
from pathlib import Path

HOME = Path("/var/lib/afm")
MANIFESTS = HOME / "manifests"
BLOBS = HOME / "blobs"
BACKUP = Path(f"/root/afm-removed-{time.strftime('%Y%m%d-%H%M%S')}")

targets = [arg.strip() for arg in sys.argv[1:] if arg.strip()]
if not targets:
    raise SystemExit("укажите CID манифестов")

BACKUP.mkdir(parents=True, exist_ok=True)
(BACKUP / "manifests").mkdir(exist_ok=True)
(BACKUP / "blobs").mkdir(exist_ok=True)

removed = []
for cid in targets:
    path = MANIFESTS / f"{cid}.json"
    if not path.is_file():
        print(f"нет манифеста {cid}")
        continue
    value = json.loads(path.read_text(encoding="utf-8"))
    artifact = value.get("artifact", "")
    shutil.move(str(path), str(BACKUP / "manifests" / path.name))
    removed.append((cid, artifact, value.get("name"), value.get("version")))

referenced = set()
for path in MANIFESTS.iterdir():
    if path.suffix != ".json":
        continue
    try:
        referenced.add(json.loads(path.read_text(encoding="utf-8")).get("artifact", ""))
    except Exception:
        continue

orphans = []
for cid, artifact, name, version in removed:
    if artifact and artifact not in referenced:
        blob = BLOBS / f"{artifact}.bin"
        if blob.is_file():
            shutil.move(str(blob), str(BACKUP / "blobs" / blob.name))
            orphans.append(artifact)
    print(f"удалён манифест {name} {version}: {cid}")

print(f"осиротевших блобов перенесено: {len(orphans)}")
print(f"резервная копия: {BACKUP}")
print(f"осталось манифестов: {sum(1 for p in MANIFESTS.iterdir() if p.suffix == '.json')}")

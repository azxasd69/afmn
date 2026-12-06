#!/usr/bin/env python3
"""Проверка узла AFMN на VPS: health, зеркало, снимки, provider record, TLS, DHT.

Пишет /var/lib/afm-monitor/status.json и завершается кодом 1 при сбое.
Алерты не отправляет: Gmail отклоняет почту с этого IP (421). Письма отправляет
локальный чекер tools/monitor/check.py с рабочей машины.

CID для проверки DHT берётся из самого свежего манифеста узла, а не из константы:
после снятия старой версии константа указывала бы на удалённый манифест и давала
ложный сбой (так и случилось 06.12.2026).
"""
import json
import socket
import ssl
import subprocess
import sys
import urllib.request
from datetime import datetime, timedelta, timezone
from pathlib import Path

HOME = Path("/var/lib/afm")
STATUS = Path("/var/lib/afm-monitor/status.json")
NODE = "91.188.222.193"
TIMEOUT = 15


def get(url: str):
    request = urllib.request.Request(url, headers={"User-Agent": "afmn-monitor/0.1"})
    with urllib.request.urlopen(request, timeout=TIMEOUT) as response:
        return response.status, response.read()


def check_json(url: str, failures: list, name: str):
    try:
        status, body = get(url)
        if status != 200:
            failures.append(f"{name}: код {status}")
            return None
        return json.loads(body.decode("utf-8"))
    except Exception as error:  # noqa: BLE001
        failures.append(f"{name}: {error}")
        return None


def check_snapshot(url: str, failures: list, name: str):
    data = check_json(url, failures, name)
    if not data:
        return
    try:
        expires = datetime.strptime(data["expires"], "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc)
        if expires < datetime.now(timezone.utc) + timedelta(minutes=1):
            failures.append(f"{name}: снимок просрочен ({data['expires']})")
        if not data.get("entries"):
            failures.append(f"{name}: пустой каталог")
    except Exception as error:  # noqa: BLE001
        failures.append(f"{name}: плохой снимок ({error})")


def check_tls(failures: list):
    try:
        context = ssl.create_default_context()
        with socket.create_connection(("afmn.tech", 443), timeout=TIMEOUT) as raw:
            with context.wrap_socket(raw, server_hostname="afmn.tech") as tls:
                cert = tls.getpeercert()
        expires = datetime.strptime(cert["notAfter"], "%b %d %H:%M:%S %Y %Z").replace(tzinfo=timezone.utc)
        days = (expires - datetime.now(timezone.utc)).days
        if days < 14:
            failures.append(f"TLS: осталось {days} дней")
    except Exception as error:  # noqa: BLE001
        failures.append(f"TLS: {error}")


def current_cid() -> str | None:
    best = None
    for path in HOME.glob("manifests/*.json"):
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
        except Exception:  # noqa: BLE001
            continue
        created = data.get("created_at", "")
        if best is None or created > best[0]:
            best = (created, path.stem)
    return best[1] if best else None


def check_dht(failures: list):
    cid = current_cid()
    if not cid:
        failures.append("DHT: нет манифестов для проверки")
        return
    try:
        result = subprocess.run(
            ["/opt/afm/bin/afm", "dht-get", cid],
            capture_output=True, text=True, timeout=60,
        )
        if NODE not in result.stdout:
            failures.append(f"DHT: узел не находится по CID {cid}")
    except Exception as error:  # noqa: BLE001
        failures.append(f"DHT: {error}")


def main() -> int:
    failures = []
    health = check_json("https://afmn.tech/health", failures, "main health")
    if health and health.get("entries", 0) < 1:
        failures.append("main health: каталог пуст")
    check_json("https://afmn.tech/mirror/health", failures, "mirror health")
    check_snapshot("https://afmn.tech/snapshot", failures, "main snapshot")
    check_snapshot("https://afmn.tech/mirror/snapshot", failures, "mirror snapshot")

    record = check_json("https://afmn.tech/.well-known/afm.json", failures, "well-known")
    if record:
        try:
            did = json.loads((HOME / "config.json").read_text(encoding="utf-8"))["did"]
            if record.get("provider") != did:
                failures.append("well-known: provider не совпадает с DID узла")
            if record.get("transports") != ["https://afmn.tech"]:
                failures.append("well-known: transports не canonical")
        except Exception as error:  # noqa: BLE001
            failures.append(f"well-known: {error}")

    check_tls(failures)
    check_dht(failures)

    status = {
        "checked_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "ok": not failures,
        "failures": failures,
    }
    STATUS.parent.mkdir(parents=True, exist_ok=True)
    STATUS.write_text(json.dumps(status, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(status, ensure_ascii=False))
    return 0 if not failures else 1


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3
"""Локальная проверка узла AFMN с письмом при сбое.

Запускается планировщиком Windows. Письмо уходит только при ошибке и не чаще
раза в 6 часов; с рабочей машины почта проходит (с VPS Gmail отвечает 421).
"""
import argparse
import glob
import json
import os
import socket
import ssl
import subprocess
import sys
import urllib.request
from datetime import datetime, timedelta, timezone
from pathlib import Path

BASE = "https://afmn.tech"
STATE = Path(__file__).resolve().parents[2] / ".monitor" / "state.json"
AFM = Path(r"D:\dev\cache\afm-target\debug\afm.exe")
TIMEOUT = 20


def get_json(url: str):
    request = urllib.request.Request(url, headers={"User-Agent": "afmn-check/0.1"})
    with urllib.request.urlopen(request, timeout=TIMEOUT) as response:
        return json.loads(response.read().decode("utf-8"))


def check(base: str, failures: list) -> None:
    try:
        health = get_json(f"{base}/health")
        if health.get("status") != "ok" or health.get("entries", 0) < 1:
            failures.append(f"health: {health}")
    except Exception as error:  # noqa: BLE001
        failures.append(f"health: {error}")

    try:
        get_json(f"{base}/mirror/health")
    except Exception as error:  # noqa: BLE001
        failures.append(f"mirror health: {error}")

    for name, url in (("snapshot", f"{base}/snapshot"), ("mirror snapshot", f"{base}/mirror/snapshot")):
        try:
            data = get_json(url)
            expires = datetime.strptime(data["expires"], "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc)
            if expires < datetime.now(timezone.utc) + timedelta(minutes=1):
                failures.append(f"{name}: просрочен {data['expires']}")
        except Exception as error:  # noqa: BLE001
            failures.append(f"{name}: {error}")

    try:
        record = get_json(f"{base}/.well-known/afm.json")
        if record.get("transports") != [base]:
            failures.append(f"well-known: transports {record.get('transports')}")
    except Exception as error:  # noqa: BLE001
        failures.append(f"well-known: {error}")

    try:
        context = ssl.create_default_context()
        with socket.create_connection(("afmn.tech", 443), timeout=TIMEOUT) as raw:
            with context.wrap_socket(raw, server_hostname="afmn.tech") as tls:
                cert = tls.getpeercert()
        expires = datetime.strptime(cert["notAfter"], "%b %d %H:%M:%S %Y %Z").replace(tzinfo=timezone.utc)
        if (expires - datetime.now(timezone.utc)).days < 14:
            failures.append(f"TLS: осталось {(expires - datetime.now(timezone.utc)).days} дней")
    except Exception as error:  # noqa: BLE001
        failures.append(f"TLS: {error}")

    if AFM.exists():
        try:
            data = get_json(f"{base}/snapshot")
            entries = data.get("entries") or []
            if not entries:
                failures.append("DHT: снимок пуст, нечего проверять")
            else:
                newest = max(entries, key=lambda item: item.get("created_at", ""))
                cid = newest.get("manifest", "")
                result = subprocess.run([str(AFM), "dht-get", cid], capture_output=True, text=True, timeout=90)
                if "91.188.222.193:443" not in result.stdout:
                    failures.append(f"DHT: узел не находится по CID {cid}")
        except Exception as error:  # noqa: BLE001
            failures.append(f"DHT: {error}")


def mailer() -> Path | None:
    appdata = os.environ.get("APPDATA") or str(Path.home() / "AppData" / "Roaming")
    pattern = os.path.join(
        appdata,
        "AutoClaw-oversea-official", "accounts", "*", "projects", "Default", "tools", "mail", "mail.py",
    )
    matches = sorted(glob.glob(pattern), key=os.path.getmtime, reverse=True)
    return Path(matches[0]) if matches else None


def send_alert(failures: list, dry_run: bool) -> None:
    tool = mailer()
    if tool is None:
        print("mail.py не найден, алерт не отправлен", file=sys.stderr)
        return
    body = "Проверка узла AFMN выявила сбои:\n\n" + "\n".join(f"- {item}" for item in failures)
    command = [
        sys.executable, str(tool), "send",
        "--to", "azxasd69@gmail.com",
        "--subject", "AFMN: сбой проверки узла",
        "--body", body,
    ]
    if dry_run:
        command.append("--dry-run")
    subprocess.run(command, check=False, timeout=120)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--mail", action="store_true", help="отправить письмо при сбое")
    parser.add_argument("--dry-run", action="store_true", help="письмо без отправки")
    parser.add_argument("--base", default=BASE, help="адрес узла для проверки")
    options = parser.parse_args()

    failures: list[str] = []
    check(options.base, failures)
    now = datetime.now(timezone.utc)
    previous = {}
    if STATE.exists():
        try:
            previous = json.loads(STATE.read_text(encoding="utf-8"))
        except Exception:  # noqa: BLE001
            previous = {}

    if failures and options.mail:
        last_sent = previous.get("last_mail_at")
        can_send = True
        if last_sent:
            try:
                sent_at = datetime.strptime(last_sent, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc)
                can_send = now - sent_at > timedelta(hours=6)
            except Exception:  # noqa: BLE001
                can_send = True
        if can_send:
            send_alert(failures, options.dry_run)
            if not options.dry_run:
                previous["last_mail_at"] = now.strftime("%Y-%m-%dT%H:%M:%SZ")

    STATE.parent.mkdir(parents=True, exist_ok=True)
    STATE.write_text(json.dumps({
        "checked_at": now.strftime("%Y-%m-%dT%H:%M:%SZ"),
        "ok": not failures,
        "failures": failures,
        "last_mail_at": previous.get("last_mail_at"),
    }, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

    print(json.dumps({"ok": not failures, "failures": failures}, ensure_ascii=False))
    return 0 if not failures else 1


if __name__ == "__main__":
    sys.exit(main())

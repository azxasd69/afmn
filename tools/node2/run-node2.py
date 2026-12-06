"""Второй узел AFMN на этой машине: индексер плюс обратный SSH-туннель до VPS.

Запускается планировщиком при входе. Держит afm-indexer на 127.0.0.1:18082 и
пробрасывает его на VPS как 127.0.0.1:18082, откуда nginx отдаёт /node2/.
"""
import base64
import hashlib
import json
import socket
import subprocess
import sys
import threading
import time
from pathlib import Path

import paramiko

ROOT = Path(__file__).resolve().parents[2]
HOME = ROOT / "node2"
LOG = ROOT / ".node2" / "node2.log"
INDEXER = Path(r"D:\dev\cache\afm-target\debug\afm-indexer.exe")
PORT = 18082
VPS = ("91.188.222.193", 22)
VPS_USER = "root"
VPS_KEY = Path(r"D:\dev\keys\vps_testib_ed25519")
HOST_FINGERPRINT = "SHA256:3mOH8YX2K++SfNb2fI0t/FBZ3RMXgxFzRnAHZ8BXzOs"
REMOTE_BIND = ("127.0.0.1", 18082)


def log(message: str) -> None:
    LOG.parent.mkdir(parents=True, exist_ok=True)
    line = f"{time.strftime('%Y-%m-%dT%H:%M:%S')} {message}\n"
    with LOG.open("a", encoding="utf-8") as handle:
        handle.write(line)
    if len(LOG.read_text(encoding="utf-8", errors="replace").splitlines()) > 2000:
        lines = LOG.read_text(encoding="utf-8", errors="replace").splitlines()[-1000:]
        LOG.write_text("\n".join(lines) + "\n", encoding="utf-8")


def port_open(port: int) -> bool:
    try:
        with socket.create_connection(("127.0.0.1", port), timeout=1):
            return True
    except OSError:
        return False


def ensure_indexer() -> subprocess.Popen | None:
    if port_open(PORT):
        return None
    if not INDEXER.exists():
        log(f"нет бинаря {INDEXER}")
        return None
    process = subprocess.Popen(
        [str(INDEXER), "--addr", f"127.0.0.1:{PORT}", "--home", str(HOME),
         "--prefix", "/node2", "--site", "AFMN node2"],
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
    )
    log(f"индексер запущен pid={process.pid}")
    for _ in range(30):
        if port_open(PORT):
            return process
        time.sleep(0.5)
    log("индексер не поднялся")
    return process


def pump(channel: paramiko.Channel) -> None:
    try:
        local = socket.create_connection(("127.0.0.1", PORT), timeout=5)
    except OSError as error:
        log(f"локальный порт недоступен: {error}")
        channel.close()
        return
    try:
        while True:
            import select
            readable, _, _ = select.select([channel, local], [], [], 30)
            if channel in readable:
                data = channel.recv(65536)
                if not data:
                    break
                local.sendall(data)
            if local in readable:
                data = local.recv(65536)
                if not data:
                    break
                channel.sendall(data)
    except Exception as error:  # noqa: BLE001
        log(f"обрыв канала: {error}")
    finally:
        channel.close()
        local.close()


def check_fingerprint(transport: paramiko.Transport) -> None:
    key = transport.get_remote_server_key()
    digest = base64.b64encode(hashlib.sha256(key.asbytes()).digest()).decode().rstrip("=")
    if f"SHA256:{digest}" != HOST_FINGERPRINT:
        raise SystemExit(f"host key не совпал: SHA256:{digest}")


def tunnel() -> None:
    key = paramiko.Ed25519Key.from_private_key_file(str(VPS_KEY))
    transport = paramiko.Transport(VPS)
    transport.connect(username=VPS_USER, pkey=key)
    check_fingerprint(transport)
    transport.request_port_forward(*REMOTE_BIND)
    log(f"туннель поднят: VPS {REMOTE_BIND[0]}:{REMOTE_BIND[1]} -> локальный {PORT}")
    while True:
        channel = transport.accept(1)
        if channel is None:
            if not transport.is_active():
                raise ConnectionError("туннель закрыт")
            continue
        threading.Thread(target=pump, args=(channel,), daemon=True).start()


def main() -> int:
    log("запуск узла node2")
    indexer = ensure_indexer()
    while True:
        try:
            if indexer is None or indexer.poll() is not None:
                indexer = ensure_indexer()
            tunnel()
        except Exception as error:  # noqa: BLE001
            log(f"ошибка: {error}")
            time.sleep(10)
            try:
                if indexer is not None and indexer.poll() is None:
                    indexer.terminate()
            except Exception:  # noqa: BLE001
                pass
            indexer = None


if __name__ == "__main__":
    sys.exit(main())

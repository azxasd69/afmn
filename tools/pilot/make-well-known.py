#!/usr/bin/env python3
"""Собирает provider record AFM (раздел 7.1 спецификации) для /.well-known/afm.json.

Подпись делается ключом узла из /var/lib/afm/keys/author.ed25519, тег afm-provider-v0.1.
Запись кладется в каталог сайта afmn.tech, nginx отдает ее статикой.
Запуск: python3 /opt/afm/make-well-known.py
"""
import json
import sys
from datetime import datetime, timedelta, timezone
from pathlib import Path

sys.path.insert(0, "/opt/afm")
import afm  # noqa: E402

HOME = Path("/var/lib/afm")
SPEC_CID = "bagaaieracptcih3bkqcfignt2u2ryaxgoj2uy2vuxml4qymymtshwnxav2dq"
TRANSPORTS = ["https://afmn.tech", "https://testib.ru/afm"]
OUT = Path("/var/www/sites/afmn.tech/.well-known/afm.json")
TAG = "afm-provider-v0.1"


def main() -> int:
    cfg = json.loads((HOME / "config.json").read_text(encoding="utf-8"))
    did = cfg["did"]
    seed = bytes.fromhex((HOME / "keys" / "author.ed25519").read_text(encoding="utf-8").strip())

    now = datetime.now(timezone.utc).replace(microsecond=0)
    record = {
        "afm": "0.1",
        "cid": SPEC_CID,
        "provider": did,
        "transports": TRANSPORTS,
        "expires": (now + timedelta(days=7)).strftime("%Y-%m-%dT%H:%M:%SZ"),
    }
    record["signature"] = afm.sign_object(record, TAG, did, seed)

    body = {key: value for key, value in record.items() if key != "signature"}
    afm.verify_object(body, record["signature"], TAG, did)

    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(record, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print("written:", OUT)
    print("expires:", record["expires"])
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

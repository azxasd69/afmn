"""Проверка DNS-записей afmn.tech по ожиданиям из docs/dns-afmn-records.md.

Запросы идут через DNS-over-HTTPS Cloudflare, поэтому нужен только исходящий
HTTPS и никаких зависимостей. Код 0 - все ожидания выполнены, 1 - есть
расхождения, 2 - не удалось получить ответ.

Пример:
    py314 tools/net/check_dns.py
    py314 tools/net/check_dns.py --json
"""
from __future__ import annotations

import argparse
import json
import sys
import urllib.parse
import urllib.request

ENDPOINT = "https://cloudflare-dns.com/dns-query"
DOMAIN = "afmn.tech"
EXPECTED_A = {"91.188.222.193"}
SPF_HINT = "ip4:91.188.222.193"
DKIM_SELECTOR = "mail"
DMARC_PREFIX = "v=DMARC1"


def query(name: str, rtype: str) -> list[str]:
    params = urllib.parse.urlencode({"name": name, "type": rtype, "ct": "application/dns-json"})
    request = urllib.request.Request(f"{ENDPOINT}?{params}", headers={"Accept": "application/dns-json"})
    with urllib.request.urlopen(request, timeout=15) as response:
        data = json.loads(response.read().decode("utf-8"))
    answers = []
    for record in data.get("Answer", []):
        if record.get("type") == 16:
            answers.append(clean_txt(record.get("data", "")))
        else:
            answers.append(record.get("data", "").strip('"'))
    return answers


def clean_txt(value: str) -> str:
    return value.replace('" "', "").strip('"')


def main() -> int:
    parser = argparse.ArgumentParser(description="Проверка DNS afmn.tech")
    parser.add_argument("--json", action="store_true")
    parser.add_argument("--dnssec", action="store_true", help="проверять DS и DNSKEY")
    args = parser.parse_args()

    checks: list[dict] = []

    def check(label: str, name: str, rtype: str, ok, detail: str) -> None:
        try:
            values = query(name, rtype)
            passed = bool(values) and ok(values)
            checks.append({"label": label, "name": name, "type": rtype, "values": values,
                           "status": "ok" if passed else "fail", "detail": detail})
        except Exception as error:  # noqa: BLE001
            checks.append({"label": label, "name": name, "type": rtype, "values": [],
                           "status": "error", "detail": f"{detail}; ошибка: {error}"})

    check("A apex", DOMAIN, "A", lambda v: EXPECTED_A.issubset(set(v)), "A = 91.188.222.193")
    check("A www", f"www.{DOMAIN}", "A", lambda v: EXPECTED_A.issubset(set(v)), "A = 91.188.222.193")
    check("MX", DOMAIN, "MX", lambda v: any("afmn.tech" in item for item in v), "MX 10 afmn.tech.")
    check("SPF", DOMAIN, "TXT",
          lambda v: any(item.startswith("v=spf1") and SPF_HINT in item for item in v),
          "SPF с ip4:91.188.222.193")
    check("DKIM", f"{DKIM_SELECTOR}._domainkey.{DOMAIN}", "TXT",
          lambda v: any("v=DKIM1" in item and "p=" in item for item in v),
          "DKIM селектор mail с ключом")
    check("DMARC", f"_dmarc.{DOMAIN}", "TXT",
          lambda v: any(item.startswith(DMARC_PREFIX) for item in v), "DMARC v=DMARC1")
    check("CAA", DOMAIN, "CAA", lambda v: any("letsencrypt.org" in item for item in v),
          "CAA issue letsencrypt.org")
    if args.dnssec:
        check("DS", DOMAIN, "DS", lambda v: bool(v), "DS-запись для DNSSEC")
        check("DNSKEY", DOMAIN, "DNSKEY", lambda v: bool(v), "DNSKEY зоны")

    if args.json:
        print(json.dumps({"domain": DOMAIN, "checks": checks}, ensure_ascii=False, indent=2))
    else:
        print(f"{'проверка':10} {'статус':7} значение")
        for item in checks:
            value = "; ".join(item["values"])[:110] if item["values"] else item["detail"]
            print(f"{item['label']:10} {item['status']:7} {value}")

    failed = [item for item in checks if item["status"] != "ok"]
    print(f"\nвсего: {len(checks)}, в порядке: {len(checks) - len(failed)}, проблем: {len(failed)}")
    if any(item["status"] == "error" for item in checks):
        return 2
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())

# Узлы AFMN: размещение и маршруты

Документ описывает рабочие узлы на 06.12.2026: где что лежит, как проверять и как откатывать.

## Основной узел

| Параметр | Значение |
|---|---|
| Адрес | `https://afmn.tech/` |
| Служба | `afm-indexer`, пользователь `afm`, `127.0.0.1:8081` |
| Бинарь | `/opt/afm/bin/afm-indexer`, статическая сборка `x86_64-unknown-linux-musl` |
| Данные | `/var/lib/afm`: `config.json`, `keys/author.ed25519`, `manifests/`, `blobs/` |
| DID узла | `did:key:z6MkvfyH15rK45jB99555GtpdSWDtq4uyez7WrN2uj26NiDj` |
| DHT | `--dht-announce-port 443 --dht-interval 600 --dht-workers 4 --dht-timeout-ms 700 --dht-queries 16` |
| Запись | `PUT /v0.1/manifests/<cid>` и `PUT /v0.1/blobs/<cid>` с `X-AFM-Token` из `/etc/afm/env` |
| Токен | не в репозитории; локальная копия для публикации вне проекта |

## Зеркало

| Параметр | Значение |
|---|---|
| Адрес | `https://afmn.tech/mirror/` |
| Служба | `afm-indexer-mirror`, `127.0.0.1:8082`, префикс `/mirror` |
| Данные | `/var/lib/afm-mirror`, свой ключ и DID `did:key:z6MkfnSekH4b1x8nYmQ38kTDyEiBFZcNvErpsoG2CG9kjCps` |
| Запись | выключена: токен не задан |

## Второй узел на рабочей машине

| Параметр | Значение |
|---|---|
| Адрес | `https://afmn.tech/node2/` |
| Служба | `afm-indexer` на `127.0.0.1:18082`, префикс `/node2`, данные `D:\AFM\node2` |
| DID | `did:key:z6MkoNHT6AKiKBrJAQhSAnpwimeB51j8GmiNnF5GEENhrRck` |
| Выход наружу | обратный SSH-туннель до VPS, `tools/node2/run-node2.py`, порт 18082 на `127.0.0.1` VPS |
| Автозапуск | ярлык `AFMN node2.lnk` в Startup, лог `.node2/node2.log` |
| Ограничение | машина должна быть включена; туннель переподключается каждые 10 секунд |

## Маршруты nginx

- `afmn.tech` 80: ACME и редирект на 443.
- `afmn.tech` 443: статика портала, проксирование узла, `Range` без буферизации.
- `www.afmn.tech`: 301 на apex.
- `/mirror/`: проксирование зеркала.
- `/node2/`: проксирование второго узла.
- Лимиты: `/etc/nginx/conf.d/afmn-limits.conf`, зоны `afmn_api` (10 r/s, burst 20) и `afmn_announce` (2 r/s, burst 5).
- HSTS 31536000, TLS Let's Encrypt, продление `certbot.timer`.

## Проверка

```bash
curl -fsS https://afmn.tech/healthz
curl -fsS https://afmn.tech/node2/health
curl -fsS https://afmn.tech/mirror/health
curl -fsS https://afmn.tech/.well-known/afm.json
curl -s -o /dev/null -w '%{http_code}\n' -X PUT https://afmn.tech/v0.1/manifests/bagaaiera25lg62moweoii7c6lkb3fouzfyt22ijs5ccgwjt75gkkhi6sqbga
```

Ожидаемо: 200, 200, 200, подписанный JSON, 403.

## Мониторинг

- VPS: `afmn-monitor.timer` каждые 15 минут, состояние в `/var/lib/afm-monitor/status.json`; скрипт - `tools/monitor/afmn-monitor.py` (CID для проверки DHT берётся из свежего манифеста).
- Рабочая машина: `C:\Python314\python.exe D:\AFM\tools\monitor\check.py`, задача `AFMN monitor` каждые 6 часов, письмо при сбое.
- Что проверяется: health, снимок и подпись, `.well-known`, TLS, DHT, доступность зеркала и второго узла.

## Откат и восстановление

- Данные и юнит: `/root/afm-backup-20261206-020109`.
- Конфиг nginx: `/root/afmn.tech.conf.bak-*` и `/root/testib.ru.conf.bak-afm*`.
- Перезапуск: `systemctl restart afm-indexer`, `systemctl restart afm-indexer-mirror`, `systemctl reload nginx`.
- Потеря узла не теряет данные у клиентов: CID и подпись проверяются локально, корпус восстанавливается из репозитория и `corpus/corpus.json`.

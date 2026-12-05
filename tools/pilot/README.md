# Пилотный узел AFMN

**Состояние:** с 06.12.2026 работающий узел на VPS переведён на Rust (`src/crates/afm-indexer`, ADR-0013). Этот код оставлен как вторая реализация для сверки форматов; на сервере не запускается.


Временный узел на Python для проверки протокола на реальных файлах. Не эталонная реализация, см. `docs/decisions/ADR-0010-pilot-python.md`.

## Что умеет

- `init`: ключ Ed25519, DID, конфигурация, локальная база.
- `publish`: CID артефакта, дерево Меркла, манифест, подпись, запись в локальный индекс.
- `verify`: проверка манифеста, CID и байтов.
- `serve`: HTTP-узел с каталогом, поиском, манифестами и выдачей байтов по Range.
- `search`: запрос к индексу.
- `reindex`: перестроение индекса из файлов манифестов.
- `selftest`: сверка с эталонным примером.

## Зависимости

Python 3.11 или новее и `cryptography` (Ed25519). Остальное - стандартная библиотека.

## Быстрый старт

```bash
python3 tools/pilot/afm.py init --home ./node
python3 tools/pilot/afm.py publish README.md --home ./node --kind document --name readme --license unknown
python3 tools/pilot/afm.py verify --home ./node --cid <manifest-cid>
python3 tools/pilot/afm.py serve --home ./node --port 8081
```

Каталог: `http://127.0.0.1:8081/`. Если узел стоит за префиксом `/afm`, приложение само определяет префикс и строит ссылки от него.

## Публикация на удалённый узел

```bash
python3 tools/pilot/afm.py publish file.md --home ./node --indexer https://testib.ru/afm \
  --token <ingest-token> --upload
```

Токен обязателен для `PUT` манифестов и блобов. Без него узел отвечает `403`.

## Размещение на VPS

| Что | Где |
|---|---|
| Код | `/opt/afm/afm.py` |
| Спецификация для страницы `/spec` | `/opt/afm/spec/afmn-v0.1.md` |
| Данные узла | `/var/lib/afm` (ключи, манифесты, блобы, `index.db`) |
| Токен приёма | `/etc/afm/token`, переменная в `/etc/afm/env` |
| Служба | `afm-indexer.service`, пользователь `afm`, порт `127.0.0.1:8081` |
| Публичный адрес | `https://testib.ru/afm/` (nginx, префикс без снятия) |

Служба работает в песочнице systemd: `ProtectSystem=strict`, `ProtectHome=yes`, `NoNewPrivileges=yes`, `MemoryMax=256M`, запись только в `/var/lib/afm` и `/var/log/afm`.

## Проверка

```bash
python3 -m unittest discover -s tests -p "test_*.py"
curl -sS https://testib.ru/afm/healthz
curl -sS "https://testib.ru/afm/v0.1/search?q=afm"
curl -sS -H "Range: bytes=0-15" https://testib.ru/afm/blob/<artifact-cid>
```

## Ограничения

- Нет DHT, BitTorrent, Tor, Matrix.
- Нет репликации: второй узел появится отдельно.
- Нет ограничения частоты запросов на уровне приложения, только токен на запись.
- Один процесс, без кеша блобов на диске.
- Лицензии артефактов пока `unknown`: это заглушка, а не разрешение.

## Откат размещения

```bash
systemctl disable --now afm-indexer
cp /root/testib.ru.conf.bak-<ts> /etc/nginx/sites-available/testib.ru
nginx -t && systemctl reload nginx
rm -rf /opt/afm /var/lib/afm /etc/afm /etc/systemd/system/afm-indexer.service
userdel afm
```

Перед удалением убедиться, что данные узла больше не нужны.

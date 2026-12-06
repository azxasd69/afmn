# Инструменты AFMN

## validate_manifest.py

Минимальный валидатор манифеста по JSON-схеме. Использует только стандартную библиотеку Python.

```bash
python tools/validate_manifest.py spec/schemas/manifest.schema.json examples/manifest.example.json
```

Ожидаемый результат:

```text
OK: manifest matches schema
```

Проверяет обязательные поля, типы (включая списки типов), enum, const, pattern, `format` (`date-time`, `uri`), длину, минимумы и максимумы, массивы, вложенные объекты, `additionalProperties` и локальные `$ref`. Не заменяет полный движок JSON Schema 2020-12 для произвольных условных ключевых слов.

## pilot/afm.py

Пилотный узел на Python: `init`, `publish`, `verify`, `serve`, `search`, `reindex`. Описан в `tools/pilot/README.md`. На VPS не работает: службу `afm-indexer` обслуживает Rust-бинарь (ADR-0013). Пилот оставлен эталоном для сверки CID и подписи (`tests/test_pilot.py`).

## pilot/make-well-known.py

Собирает provider record AFM (раздел 7.1) для `https://afmn.tech/.well-known/afm.json`: подписывает его ключом узла (тег `afm-provider-v0.1`) и кладет в каталог сайта. На VPS запускается таймером `afm-well-known.timer` ежедневно в 04:17 MSK, срок записи 7 дней. Пути (`/var/lib/afm`, `/opt/afm`, `/var/www/sites/afmn.tech`) рассчитаны на VPS 91.188.222.193.

## publish/publish_corpus.py

Публикация корпуса из `corpus/corpus.json`: локальная подпись ключом из `.publish`, затем запись манифеста и блоба в узел по HTTP с токеном.

```powershell
C:\Python314\python.exe D:\AFM\tools\publish\publish_corpus.py --dry-run
C:\Python314\python.exe D:\AFM\tools\publish\publish_corpus.py --only afm-spec --report D:\AFM\.publish\report.json
```

Токен берётся из `D:\dev\keys\afm-indexer.token`, адрес по умолчанию `https://afmn.tech`. Инструмент идемпотентен: те же байты дают тот же CID.

## net/pull.py

Скачивание артефакта из узла с проверкой: манифест, блоб кусками по `Range`, размер, CID байтов, `chunk_root`, подпись через `afm verify`. Кладёт файлы в локальный узел (`--home`), умеет проверять готовый файл (`--check`) и отдавать сводку в JSON (`--json`).

```powershell
C:\Python314\python.exe D:\AFM\tools\net\pull.py <manifest-cid>
C:\Python314\python.exe D:\AFM\tools\net\pull.py --check spec.md <manifest-cid>
```

## net/check_dns.py

Проверка DNS домена через DNS-over-HTTPS: A, MX, SPF, DKIM, DMARC, CAA; DS и DNSKEY с флагом `--dnssec`. Код 0 при полном соответствии.

## publish/check_corpus.py

Сверяет каталог узла с корпусом: для каждой записи считает CID файла и сравнивает с тем, что отдаёт `/v0.1/search` по имени (артефакт, версия, лицензия). Код 1 при любом расхождении.

```powershell
C:\Python314\python.exe D:\AFM\tools\publish\check_corpus.py
```

## publish/prune_node.py

Снимает устаревшие манифесты с узла (запускается на VPS): переносит файлы манифестов и осиротевшие блобы в `/root/afm-removed-<метка>`, печатает остаток. После запуска нужен `systemctl restart afm-indexer`.

## Планируемые инструменты

- `cid.py` - вычисление CID.
- `merkle.py` - корень дерева.
- `sign.py` - подпись и проверка.
- `conformance.py` - набор тестов.

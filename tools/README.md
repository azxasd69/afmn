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

## Планируемые инструменты

- `cid.py` - вычисление CID.
- `merkle.py` - корень дерева.
- `sign.py` - подпись и проверка.
- `conformance.py` - набор тестов.

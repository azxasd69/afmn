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

Пилотный узел на Python: `init`, `publish`, `verify`, `serve`, `search`, `reindex`. Описан в `tools/pilot/README.md`; на VPS работает как служба `afm-indexer`. Это временный мост, эталонная реализация - Rust в `src/`.

## Планируемые инструменты

- `cid.py` - вычисление CID.
- `merkle.py` - корень дерева.
- `sign.py` - подпись и проверка.
- `conformance.py` - набор тестов.

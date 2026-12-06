# Корпус артефактов AFMN

Здесь описан корпус собственных артефактов проекта. Источник байтов - файлы этого репозитория, поэтому публикация воспроизводима: те же байты дают тот же CID.

## Состав

| Группа | Что входит | Лицензия |
|---|---|---|
| Контракт | `afm-spec`, `afm-manifest-schema` | CC-BY-4.0 |
| Объяснения | `afm-concept`, `afm-architecture` | CC-BY-4.0 |
| Практика | `afm-quickstart`, `afm-publish-checklist` | CC-BY-4.0 |
| Состояние | `afm-pilot-status`, `afm-node-deployment` | CC-BY-4.0 |
| Планы | `afm-plan-detailed`, `afm-pilot-plan` | CC-BY-4.0 |
| Векторы | `afm-vector-cid`, `afm-vector-jcs`, `afm-vector-ed25519`, `afm-vector-merkle` | CC0-1.0 |
| Решения | `afm-adr-0001` ... `afm-adr-0015` | CC-BY-4.0 |
| Для агентов | `afm-skill-client`, `afm-prompt-artifact-review` | CC-BY-4.0 |
| Инструменты | `afm-validator`, `afm-monitor-check`, `afm-publish-tool`, `afm-corpus-check`, `afm-node-supervisor` | Apache-2.0 |
| Примеры | `afm-manifest-example` | CC0-1.0 |

Запись корпуса - `corpus/corpus.json`. Одна запись: имя, путь к файлу, версия, тип, лицензия SPDX, MIME, описание и теги.

## Публикация

```powershell
# сборка CLI
cd D:\AFM\src
$env:CARGO_TARGET_DIR='D:\dev\cache\afm-target'
cargo build --release -p afm-cli

# проверка без записи
C:\Python314\python.exe D:\AFM\tools\publish\publish_corpus.py --dry-run

# публикация всего корпуса
C:\Python314\python.exe D:\AFM\tools\publish\publish_corpus.py --report D:\AFM\.publish\report.json
```

Проверка после публикации:

```powershell
C:\Python314\python.exe D:\AFM\tools\publish\check_corpus.py
```

Код 0 означает, что CID, версия и лицензия каждой записи совпадают с каталогом.

Инструмент берёт токен узла из `D:\dev\keys\afm-indexer.token` (вне репозитория), подписывает каждый файл ключом из `.publish` и записывает манифест и блоб в `https://afmn.tech`.

## Идентичность публикатора

Публикация корпуса идёт от отдельного ключа в `.publish`, а не от ключа узла: узел может смениться, история публикаций останется. DID публикатора печатается при `afm init` и указывается в отчёте публикации. Каталог `.publish` в репозиторий не попадает, его нужно включить в резервную копию.

## Правила

- Версия меняется при изменении байтов, даже если правка косметическая.
- Лицензия ставится идентификатором SPDX; `unknown` допустим только для чужих материалов без прав.
- Перед добавлением записи пройти `docs/checklist-publishing.md`.
- Чужое публикуется только с подтверждённой лицензией, иначе остаётся ссылкой на первоисточник.

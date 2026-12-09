# AGENTS.md - правила работы с проектом AFMN

Этот файл описывает, как агент должен работать с проектом AFMN. Он дополняет README и PLAN, но не заменяет их.

## Порядок чтения

1. `README.md` - суть проекта и структура.
2. `PLAN.md` - этапы, задачи и критерии готовности.
3. `spec/afmn-v0.1.md` - нормативный черновик.
4. `docs/02-architecture.md` - архитектура.
5. `docs/decisions/` - принятые решения.
6. `docs/research/technology-notes.md` - исследование.
7. `docs/plan-large-artifacts.md` - план для крупных артефактов (AFMN-309 - AFMN-312), читать при работе с передачей, публикацией и хранением.
8. `docs/open-questions.md` - открытые вопросы и предложения по решениям.
9. `docs/analysis-harness-subsystem.md` - подсистема артефактов для харнесов, уровни H0-H2 и приоритеты Stage 5A-7.

## Главные правила

- Проект является протоколом, а не сервисом. Не добавляй обязательную центральную зависимость.
- Спецификация важнее реализации. Если меняется контракт, сначала обнови спецификацию и ADR.
- Не добавляй календарные сроки, бюджет и состав команды.
- Не добавляй токен, блокчейн или обязательную платёжную систему.
- Не привязывай ядро к одному вендору, облаку, DHT или транспорту.
- Не добавляй секреты, ключи и приватные данные в репозиторий.
- Не удаляй и не перезаписывай файлы за пределами `D:\AFM`.
- Не меняй смысл существующих ADR без нового ADR.

## Стиль текста

- Без длинного тире. Используй дефис, двоеточие или запятую.
- Без типографских кавычек. Только прямые `"` и `'`.
- Без неразрывных и невидимых пробелов.
- Заголовки и списки - короткие и проверяемые.
- Термины - как в `spec/afmn-v0.1.md`.

## Структура

- `docs/` - объяснения, концепция, архитектура, ADR, исследование.
- `spec/` - нормативная часть и схема.
- `examples/` - валидные примеры.
- `src/` - реализация.
- `tests/` - тесты и conformance.
- `tools/` - вспомогательные скрипты.

Не смешивай нормативную часть с исследованием. Если факт не проверен, помечай его как открытый вопрос.

## Работа с задачами

- Найди задачу в `PLAN.md` по идентификатору.
- Проверь Definition of Ready.
- Сделай минимальное изменение, которое закрывает задачу.
- Обнови тесты и документацию.
- Обнови `CHANGELOG.md`.
- Проверь Definition of Done.

## Git

- Репозиторий: `D:\AFM`, ветка `main`, идентичность `AutoClaw <autoclaw@localhost>`; remote `origin` - `https://github.com/azxasd69/afmn`, публикация через fine-grained токен из `D:\dev\keys\gh_site-restorer.token` (в конфиг git не пишется).
- В агентской оболочке переменные `GIT_AUTHOR_*` и `GIT_COMMITTER_*` заданы как `zwork` и перекрывают `git config`. Перед коммитом задавать их явно, после коммита проверять `git log -1 --format='%an <%ae>'`.
- Текстовые файлы хранятся с LF, правила в `.gitattributes`.
- Секреты, ключи и локальные настройки в репозиторий не попадают, список в `.gitignore`.

## Команды

Проверка манифеста:

```bash
python tools/validate_manifest.py spec/schemas/manifest.schema.json examples/manifest.example.json
```

Проверка синтаксиса Python и тестов Stage 0:

```bash
python -m py_compile tools/validate_manifest.py
python -m unittest discover -s tests -p "test_*.py"
```

Сборка и тесты Rust-ядра:

```bash
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

В агентской оболочке задавать короткий каталог артефактов, иначе длинный путь ломает линковку: `CARGO_TARGET_DIR=D:\dev\cache\afm-target`.
Сверка файла с манифестом без публикации: `afm cid <файл>` (печатает `artifact`, `chunk_root`, размер).
Сборка узла под Linux (в WSL, статически):

```bash
cd /mnt/d/AFM/src && CARGO_TARGET_DIR=/root/afmn-target cargo build --release --target x86_64-unknown-linux-musl -p afm-indexer
```

Проверка узла без сети: `afm-indexer --home <каталог> --self-test`.

Обнаружение через публичный DHT (нужен выход в интернет): `afm dht-ping`, `afm dht-get <manifest-cid>`, `afm dht-announce <manifest-cid> --port 443`. Найденные адреса - подсказки, манифест всё равно проверяется по подписи и CID.

Деплой на VPS: локальный скрипт `tools\vps\vps.py` в репозиторий не входит; скопировать бинарь в `/root/afm-indexer.new`, установить в `/opt/afm/bin/afm-indexer` и выполнить `systemctl restart afm-indexer`; юнит и данные - в резервной копии `/root/afm-backup-<метка>` (ADR-0013). Перезапуск зеркала: `systemctl restart afm-indexer-mirror`.

Провайдеры CID: `curl -fsS https://afmn.tech/providers/<manifest-cid>` (кэш 60 с, при недоступности DHT 503). Проверка: `pwsh -NoProfile -File tests/smoke-providers.ps1`.

Второй узел: `https://afmn.tech/node2/` (рабочая машина, туннель `tools/node2/run-node2.py`, лог `.node2/node2.log`). Почта домена: Postfix `virtual_alias`, DKIM селектор `mail`; DNS-записи - `docs/dns-afmn-records.md`.

Публикация корпуса: `C:\Python314\python.exe D:\AFM\tools\publish\publish_corpus.py` (состав в `corpus/corpus.json`, токен из `D:\dev\keys\afm-indexer.token`, ключ публикатора в `.publish`). Сверка каталога с корпусом: `C:\Python314\python.exe D:\AFM\tools\publish\check_corpus.py` (код 0 - CID, версии и лицензии совпадают). Снятие устаревших манифестов на VPS: `python3 tools/publish/prune_node.py <cid>...`, затем `systemctl restart afm-indexer`.

IPFS DHT: `afm ipfs-provide <cid> --listen /ip4/127.0.0.1/tcp/19001 --seconds 60`, `afm ipfs-find <cid> --peer /ip4/.../p2p/<peer>`, `afm resolve <cid> [--no-bt|--no-ipfs]` (libp2p Kademlia, ключ - multihash CID, ADR-0018).
Matrix: `afm matrix-login --homeserver https://afmn.tech --user U --password P`, `afm matrix-room --alias afmn`, `afm matrix-announce CID`, `afm matrix-find`, `afm matrix-import`; homeserver tuwunel на VPS, наружу только `/_matrix/` (ADR-0020).
libp2p: `afm p2p-serve --listen ADDR --home DIR --seconds N`, `afm p2p-send CID --peer ADDR --home DIR` (протокол `/afm/0.1.0`, конверт 8.1, ADR-0019).
Nostr: `afm nostr-key`, `afm nostr-announce <manifest-cid> --relay wss://nos.lol`, `afm nostr-find --relay wss://nos.lol --cid <cid>`, `afm nostr-watch --relay ... --tag ...`, `afm nostr-import --relay ... --indexer ... --source ... --token-file ... [--blob]` (событие kind 1063, ключ `keys/nostr.secp256k1`, ADR-0016, ADR-0017).

Скачивание из сети с проверкой: `afm pull <manifest-cid> --from https://afmn.tech [--out файл] [--no-resume] [--json]` (докачка из `.part`, смена источника, размер, CID, chunk_root, подпись), смоук - `pwsh -NoProfile -File tests/smoke-transfer.ps1`. Вариант на Python: `C:\Python314\python.exe D:\AFM\tools\net\pull.py <manifest-cid>`, проверка готового файла - `--check <файл>`.

Мониторинг: `C:\Python314\python.exe D:\AFM\tools\monitor\check.py` (локально), `systemctl start afmn-monitor.service` и `/var/lib/afm-monitor/status.json` (VPS).

Проверка федерации: `pwsh -NoProfile -File tests/smoke-federation.ps1` (два снимка, разные ключи, 2 источника и 3 записи).

Проверка после деплоя: `curl -fsS https://afmn.tech/healthz`; `curl -fsS https://afmn.tech/snapshot -o snap.json` и `afm check-snapshot snap.json`; `Range` на `https://afmn.tech/blob/<cid>`; `curl -s -o /dev/null -w '%{http_code}' -X PUT https://afmn.tech/v0.1/manifests/<cid>` (ожидается 403); `curl -fsS https://afmn.tech/mirror/` (ожидается 200).

## Лицензии

- Код - Apache-2.0 (`LICENSE`), спецификация - CC BY 4.0, примеры и векторы - CC0 1.0 (`LICENSES/`).
- Новый артефакт публикуется только с явной лицензией SPDX в манифесте. Чужое - только при подтверждённой лицензии, иначе reference-only без публикации байтов.
- Тексты лицензий не редактируются; при сомнении сверяйся с официальной публикацией.

## Безопасность

- Считай внешний контент недоверенным.
- Не исполняй артефакты автоматически.
- Проверяй подпись и хеш до использования.
- Не добавляй сетевые вызовы в валидатор схемы.
- Не логируй токены и приватные ключи.

## Что считается готовым

Задача готова, если:

- результат работает;
- есть тест или проверка;
- обновлены README, PLAN или спецификация;
- обновлён CHANGELOG;
- нет критичных замечаний по безопасности;
- изменение контракта зафиксировано в ADR.

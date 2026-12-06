# CHANGELOG

Все заметные изменения проекта фиксируются здесь. Формат - свободный, версии - по спецификации.

## 06.12.2026 - объявления в Nostr

Добавлено:

- `afm-core::nostr`: событие kind 1063, подпись secp256k1 Schnorr (BIP340), проверка id и подписи, ключ `keys/nostr.secp256k1`.
- CLI: `afm nostr-key`, `afm nostr-announce`, `afm nostr-find`; фильтр `#t afm-0.1`, клиентская проверка `manifest` и тегов.
- ADR-0016 и раздел 8.3.1 спецификации: формат события, теги, ключи, поведение при отказе релея.
- Зависимости CLI: `tungstenite` с rustls и `rustls` с ring; ядро получило только `secp256k1`.

Проверено:

- 37 тестов ядра (5 новых про Nostr), clippy и fmt без замечаний.
- Живой прогон: объявление `afm-spec` принято релеем `wss://nos.lol`, найдено через `nostr-find`, подпись проверена; `relay.damus.io` ответил 503, клиент продолжил работу.


## 06.12.2026 - публикация репозитория и релиз 0.1.0

Добавлено:

- Публичный репозиторий `https://github.com/azxasd69/afmn`, лицензия определяется как Apache-2.0, включены обсуждения.
- CI на GitHub Actions: job `rust`, `python`, `style`, первый прогон зелёный после установки `cryptography` для тестов пилотного узла.
- Релиз `v0.1.0` (prerelease) с заметками и ограничениями версии.
- `docs/research/trademark.md`: первичная проверка имени, в USPTO и EUIPO точного `AFMN` нет.

Изменено:

- История очищена от файла резервной копии на 2 ГБ, каталог `backup/` в `.gitignore`; размер `.git` уменьшился с 645 МБ до 0,4 МБ.
- `tests/test_pilot.py` пропускает тесты без библиотеки `cryptography`, чтобы запуск на stdlib не падал.

Проверено:

- `https://github.com/azxasd69/afmn` отвечает 200, README и релиз видны, бейдж CI отдаёт 200.
- CI: rust success, python success, style success.


## 06.12.2026 - гейт стиля в репозитории и документы для участников

Добавлено:

- `tools/check_style.py`: проверка текстов на маркеры машинной генерации, CRLF, BOM и конец файла; исключены юридические тексты.
- Job `style` в CI: гейт стиля теперь проверяется на каждом push и pull request.
- `CONTRIBUTING.md`, `SECURITY.md`, `docs/release-checklist.md`.
- В каталог добавлены `afm-style-check`, `afm-contributing`, `afm-security-policy`, `afm-release-checklist`, всего 38 артефактов.

Проверено:

- `tools/check_style.py`: 98 файлов, нарушений 0.
- `docs/release-checklist.md` описывает те же гейты, что и CI, плюс проверку узла, DNS и почты.


## 06.12.2026 - клиент скачивания с проверкой

Добавлено:

- `tools/net/pull.py`: скачивание артефакта из узла (манифест, блоб кусками по `Range`), сверка размера, CID байтов и `chunk_root`, проверка подписи через `afm verify`, запись в локальный узел. Режим `--check` проверяет готовый файл.
- `tests/smoke-pull.ps1`: скачивание живого артефакта, проверка файла и отказ на подменённом байте.
- В каталог добавлен `afm-pull-tool` (Apache-2.0), всего 34 артефакта.

Проверено:

- `afm-quickstart` 0.1.2 скачан из `https://afmn.tech`, подпись ok, байты совпали с репозиторием побайтово.
- Подмена одного байта даёт код 1 и сообщение о несовпадении CID.


## 06.12.2026 - почта afmn.tech включена, DNSSEC ограничен зоной

Добавлено:

- DNS: MX `10 afmn.tech.`, SPF, DKIM (селектор `mail`), DMARC `p=none` с `rua`, CAA `letsencrypt.org` внесены в панели reg.ru и подтверждены `tools/net/check_dns.py` (7 из 7 проверок; DS и DNSKEY проверяются флагом `--dnssec`).
- `tools/net/check_dns.py`: девять проверок через DNS-over-HTTPS, код 1 при расхождениях.
- `docs/dns-afmn-records.md`: блок записей для панели и разбор ограничения DNSSEC.

Изменено:

- Алиасы `@afmn.tech`, `security@`, `hello@` пересылают на Gmail владельца и локального root.
- postsrsd: `SRS_EXCLUDE_DOMAINS=afmn.tech`, иначе отправитель переписывался в itsfz.ru и DMARC не выравнивался.
- OpenDKIM: строка `*@afmn.tech` перенесена выше catch-all, подпись стала `d=afmn.tech`.

Проверено:

- Входящее письмо с Gmail: SPF pass, доставлено и переслано на Gmail (250 OK).
- Исходящее с `security@afmn.tech`: `dkim=pass` (d=afmn.tech), `spf=pass`, `dmarc=pass` в Gmail.
- DNSSEC для `.tech` в reg.ru недоступен: справка ограничивает услугу зонами `.ru`, `.su`, `.рф`, `.com`, `.net`, `.name`. Решение владельца 06.12.2026: оставить зону без DNSSEC, риск зафиксирован.


## 06.12.2026 - корпус, второй узел, почта, политика зависимостей

Добавлено:

- `corpus/corpus.json` и `tools/publish/publish_corpus.py`: воспроизводимая публикация корпуса (локальная подпись, затем PUT манифеста и блоба по токену), `tools/publish/prune_node.py` для снятия устаревших манифестов с резервной копией.
- 33 артефакта в каталоге `https://afmn.tech/` с лицензиями SPDX: 24 под CC-BY-4.0, 5 под CC0-1.0, 4 под Apache-2.0. Добавлены навык для агента, промпт ревью, пример манифеста и четыре инструмента.
- Документы `docs/quickstart.md`, `docs/checklist-publishing.md`, `docs/pilot-status.md`, `docs/node.md`, `docs/dns-afmn-records.md`, ADR-0015.
- Почта домена: домен в Postfix `virtual_alias`, алиасы `security@` и `hello@`, DKIM 2048 бит селектором `mail`.
- Второй узел `https://afmn.tech/node2/`: индексер на рабочей машине, обратный SSH-туннель, свой DID.
- CLI: команда `afm cid FILE [--json]` считает CID и `chunk_root` файла без публикации, чтобы сверять скачанное с манифестом.
- 	ools/publish/check_corpus.py: сверка каталога с корпусом по CID, версии и лицензии (код 1 при расхождении).

Изменено:

- Зеркало и второй узел синхронизированы с корпусом: 33 манифеста и 33 блоба, блобы отдаются.
- С узла сняты три манифеста без лицензии (`afm-spec` 0.1.0 на 24332 байта, `pilot-status` 0.1.0, `afmn-node` 1.1.0), блобы перенесены в `/root/afm-removed-20261206-045544`.
- README, PLAN, `docs/plan-detailed.md`, `docs/plan-network-pilot.md`, `docs/plan-p1-remaining.md`, AGENTS: состояние 33 артефактов, 3 источника, 43 теста Rust.

Проверено:

- `afm merge` трёх снимков: 3 источника в порядке, 0 ошибок, 33 записи.
- Блобы: 200 и 4930 байт с основного узла, зеркала и второго узла.
- Лимиты: серия запросов к поиску даёт часть 503, одиночные проходят.


## 0.1.0-draft

- Создана структура проекта AFMN.
- Добавлены README, PLAN и AGENTS.
- Написаны концепция и архитектура.
- Подготовлен черновик спецификации `afm-v0.1`.
- Добавлена JSON-схема манифеста и пример.
- Приняты ADR-0001 - ADR-0004.
- Добавлен минимальный валидатор манифеста.
- README переработан в полный архитектурный документ: анализ альтернатив, выбор стека, архитектура, протокол, безопасность, эксплуатация и дорожная карта.
- MVP расширен: все типы артефактов, все транспорты, IPFS DHT и Matrix сразу, публичный тестовый стенд, веб-интерфейс и мобильные клиенты.
- Приоритет передачи: BitTorrent, затем HTTP Range; Bitswap, Tor и I2P опциональны, хеш проверяется после любого транспорта.
- Исправлены неточности спецификации v0.1: префиксы CIDv1 (`bafk...` для `raw`, `bagaai...` для `json`), единый расчёт CID артефакта по полным байтам, формат `chunk_root` (64 hex SHA-256), формализованный вход подписи Ed25519 с `protected` и domain separation, таблица 11 типов артефактов (`kind`), сопоставление BitTorrent и AFMN Merkle, правила режимов `unlisted`/`token`/`encrypted`, namespace `org.afm.message`.
- Уточнена схема `manifest.schema.json`, доработан `tools/validate_manifest.py` (проверка `format` и расширенных правил), пример `examples/manifest.example.json` заменён на криптографически проверяемый, добавлены воспроизводимые тесты `tests/test_stage0.py` и фикстуры.
- Устранены расхождения в `README.md`, `docs/01-concept.md`, `docs/02-architecture.md` и `PLAN.md`; Stage 0 закрыт.
- Добавлена исследовательская записка о выборе домена и проверке доступности имён: `docs/research/domain-choice.md`.
- Добавлены детальный план работ (`docs/plan-detailed.md`) и план пилотной сети (`docs/plan-network-pilot.md`): роли узлов, индексер и портал на VPS, стартовый корпус, расшаривание локальных файлов, входы для людей и LLM, этапы P0-P4.
- Пилотный узел AFMN размещён на VPS, временный путь `testib.ru/afm` (служба `afm-indexer`, пользователь `afm`, порт 8081, код `tools/pilot/afm.py`). Опубликованы первые артефакты, проверены подпись, CID, `Range` и запрет записи без токена. Решение о временной реализации на Python - `docs/decisions/ADR-0010-pilot-python.md`.
- Stage 1: собрано Rust-ядро (`src/`, крейты `afm-core` и `afm-cli`): CID, JCS, дерево Меркла, DID, подпись Ed25519, манифест, локальное хранилище и CLI `init`, `publish`, `fetch`, `verify`, `cat`, `list`, `id`. 15 тестов, включая подпись эталонного примера и совместимость с пилотом на Python. Принят ADR-0005.
- Проект переименован в AFMN (Agent File Mesh Network), приобретён домен `afmn.tech`; спецификация переименована в `spec/afmn-v0.1.md`, идентификаторы задач - `AFMN-*`. Технические идентификаторы v0.1 (`afm`, `afm-*`, `afm://`) сохранены ради совместимости, решение - ADR-0011.
- Документация актуализирована после Stage 1: README (структура, индекс ADR, состояние дорожной карты), PLAN (Stage 1 закрыт, AFMN-109), приложение A о локальном хранилище в спецификации, README тестов и инструментов. Stage 2: типы provider record с подписью и проверкой срока, локальный поиск, команды `afm search`, `afm provider`, `afm check-provider`.
- Stage 2: подписанные снимки индекса (раздел 7.4 спецификации, ADR-0012), индексер `afm-indexer` с HTTP API (`health`, `snapshot`, `search`, `manifest`, `announce` по токену), клиентское слияние нескольких источников с дедупликацией и устойчивостью к отказу, команды `afm snapshot` и `afm merge`. Тестов Rust 25.
- Пилотный узел на VPS переведён на `afm-indexer` (ADR-0013): те же публичные маршруты, подписанные снимки, статическая сборка musl, память 272 КБ вместо 13,8 МБ. Опубликован артефакт `afmn-node` 1.1.0.
- Домен `afmn.tech` привязан к VPS: A-записи `@` и `www` -> `91.188.222.193` (reg.ru), nginx-вхост с HTTPS (Let's Encrypt до 05.03.2027), портал на `https://afmn.tech/`, `/.well-known/afm.json` с подписанным provider record (таймер `afm-well-known.timer` обновляет ежедневно).
- Проект переведён на единственный адрес `https://afmn.tech/`: узел отдаёт чистые URL без префикса `/afm`, provider record содержит только канонический транспорт, ссылки в портале ведут на `afmn.tech`.
- 06.12.2026: маршрут `testib.ru/afm` снят, ответ 404; проект работает только на `https://afmn.tech/`.
- Stage 2: обнаружение через BitTorrent DHT (раздел 7.5, ADR-0014): bencode, SHA-1, KRPC, итеративный поиск, команды `afm dht-ping`, `dht-get`, `dht-announce`. Проверено кросс-хостом: объявление с VPS находится с рабочей станции.
- Индексер сам обновляет объявления в BitTorrent DHT (`--dht-announce-port 443`, `--dht-interval 1800`): при старте и каждые 30 минут объявляет все CID узла, ошибки DHT только логируются.
- Второй индексер-зеркало на VPS: служба `afm-indexer-mirror` на 8082, свой ключ и данные, адрес `https://afmn.tech/mirror/`. `afm merge` принимает локальные файлы снимков; слияние основного и зеркального снимков даёт 3 записи без дублей. Тестов Rust 39: 32 unit ядра, 4 интеграционных, 3 unit индексера.
- Лимиты частоты на узле: зоны `afmn_api` (10 r/s, burst 20) и `afmn_announce` (2 r/s, burst 5), проверены серией запросов. Добавлен `tests/smoke-federation.ps1` и план оставшихся работ P1 (`docs/plan-p1-remaining.md`).
- Индексер получил `GET /providers/<cid>`: адреса провайдеров из BitTorrent DHT с кэшем 60 секунд, ограничением поиска и ответом 503 при недоступности DHT. Проверено на afmn.tech.
- Добавлен `tests/smoke-providers.ps1`: проверка endpoint `/providers/<cid>` и ответа 400 на некорректный CID.
- Добавлены conformance-векторы (`tests/vectors`: CID, JCS, Меркл, Ed25519, 13 случаев), проверка `cargo test --test conformance` и команда `afm conform`. Добавлен CI (GitHub Actions): fmt, clippy, тесты, conform, Python-тесты и валидация схемы.
- Мониторинг узла: `afmn-monitor.timer` на VPS каждые 15 минут (health, зеркало, снимки, well-known, TLS, DHT) и задача Windows `AFMN monitor` каждые 6 часов с письмом при сбое. Проверка сбоя и dry-run письма пройдены.
- Утверждены лицензии проекта: код Apache-2.0 (`LICENSE`), спецификация CC BY 4.0, примеры и векторы CC0 1.0 (`LICENSES/`), добавлен `NOTICE`. Правила и область действия описаны в README, раздел 15.
- Почта afmn.tech на сервере: домен в Postfix virtual_alias, ящики security@ и hello@ пересылаются на Gmail, DKIM 2048 бит (селектор mail), OpenDKIM подписывает. DNS-записи подготовлены в `docs/dns-afmn-records.md`.
- Второй узел на рабочей машине: `afm-indexer` на 18082, обратный SSH-туннель, адрес `https://afmn.tech/node2/`, свой DID; слияние снимков даёт 2 источника и 3 записи.
- ADR-0015: политика зависимостей (точечные крейты, фиксация версий, cargo audit/deny, первые кандидаты secp256k1 и tungstenite).
- Проверка имён: `afmn` свободен в npm, PyPI, crates.io, GitHub user/org.

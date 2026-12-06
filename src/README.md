# Реализация AFMN на Rust

**Статус:** Stage 1 закрыт; Stage 2 в работе: provider records, локальный поиск, подписанные снимки индекса, индексер с HTTP API, обнаружение через BitTorrent DHT (ADR-0014) и зеркало на `/mirror/`. Пилотный узел на VPS работает на `afm-indexer` (ADR-0013).
**Связь:** `spec/afmn-v0.1.md` (приложение A, разделы 7.4 и 7.5), `docs/02-architecture.md`, `PLAN.md`, `docs/decisions/ADR-0005-rust-core.md`, `docs/decisions/ADR-0012-indexer-snapshots.md`, `docs/decisions/ADR-0014-dht-discovery.md`.

## Состав

| Крейт | Модули | Ответственность |
|---|---|---|
| `afm-core` | `cid`, `chunk`, `util`, `did`, `crypto`, `manifest`, `store`, `discovery`, `index`, `snapshot`, `bencode`, `sha1`, `dht` | CID, JCS, дерево Меркла, DID, подпись Ed25519, манифест, локальное хранилище, provider records, поиск, снимки индекса, bencode, SHA-1, BitTorrent DHT |
| `afm-cli` | `main` | команды `init`, `publish`, `fetch`, `verify`, `cat`, `list`, `search`, `provider`, `check-provider`, `snapshot`, `check-snapshot`, `merge`, `dht-ping`, `dht-get`, `dht-announce`, `id` |
| `afm-indexer` | `main` | HTTP-индексер: портал, `health` и `healthz`, `spec`, `snapshot`, `search`, `manifest`, `artifact`, `blob` (Range), запись `PUT` и `announce` |

Зависимости ядра: `serde_json`, `sha2`, `ed25519-dalek`, `bs58`, `base64`, `data-encoding`, `hex`, `getrandom`, `thiserror`. В CLI добавлен `anyhow`.

## Сборка и проверки

```bash
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

В этом окружении сборка идёт с коротким каталогом артефактов, иначе длинный путь рабочей папки ломает линковку:

```powershell
$env:RUSTUP_TOOLCHAIN='1.99.1-x86_64-pc-windows-msvc'
$env:CARGO_TARGET_DIR='D:\dev\cache\afm-target'
cargo build
```

## Команды

```text
afm init [--home DIR]
afm publish FILE [--kind TYPE] [--name NAME] [--version V] [--license L]
               [--description TEXT] [--tags a,b] [--media-type MIME] [--home DIR]
afm verify FILE | --cid CID [--home DIR]
afm fetch CID [--out FILE] [--home DIR]
afm cat CID [--out FILE] [--home DIR]
afm list [--home DIR]
afm search [TEXT] [--kind T] [--tag T] [--author DID] [--license L] [--limit N] [--home DIR]
afm provider CID --transport URL [--transport URL] [--ttl SECONDS] [--home DIR]
afm check-provider FILE
afm snapshot [--ttl SECONDS] [--home DIR]
afm check-snapshot FILE
afm dht-ping [--node HOST:PORT]
afm dht-get CID
afm dht-announce CID --port PORT
afm merge URL|FILE [URL|FILE ...] [--kind T] [--tag T] [--limit N]
afm id [--home DIR]
afm conform [--vectors DIR]
```

Пример:

```powershell
afm init --home .\node
afm publish README.md --home .\node --kind document --name readme --license unknown
afm search readme --home .\node
afm provider <artifact-cid> --transport https://afmn.tech/blob --home .\node > provider.json
afm check-provider provider.json
afm-indexer --addr 127.0.0.1:18081 --home .\index --token secret
```

## Раскладка узла

Раскладка совпадает с пилотным узлом на Python и описана в приложении A спецификации.

```text
<home>/
  config.json              {"afm":"0.1","did":"did:key:..."}
  keys/author.ed25519      seed 32 байта в hex, права 0600 на Unix
  manifests/<cid>.json     подписанный манифест
  blobs/<artifact>.bin     байты артефакта
```

## Индексер

`afm-indexer` - отдельный бинарь на стандартной библиотеке, без внешних зависимостей.

```text
GET  /                         портал, HTML
GET  /health                   состояние и число записей, JSON
GET  /healthz                  проверка живости, JSON
GET  /spec                     спецификация
GET  /snapshot                 подписанный снимок индекса, JSON
GET  /search?kind=&tag=&author=&license=&text=&limit=   поиск, JSON
GET  /providers/<cid>          адреса провайдеров из BitTorrent DHT, кэш 60 с
GET  /v0.1/search              то же компактным списком, JSON
GET  /manifest/<cid>           сохранённый манифест, JSON
GET  /v0.1/manifest/<cid>      то же, JSON
GET  /artifact/<cid>           страница артефакта, HTML
GET  /blob/<cid>               байты артефакта, поддерживает Range
PUT  /v0.1/manifests/<cid>     запись манифеста, нужен X-AFM-Token
PUT  /v0.1/blobs/<cid>         запись блоба, нужен X-AFM-Token
POST /announce                 объявление манифеста, нужен X-AFM-Token
```

Маршрут `/providers/<cid>` опрашивает публичный DHT (таймаут 800 мс, до 16 узлов), кэширует список на 60 секунд и отдаёт `{cid, count, peers, cached}`; при недоступности DHT отвечает 503. Токен задаётся флагом `--token` или переменной `AFM_TOKEN`; без него запись запрещена (403), чтение открыто. Срок снимка - `--ttl`, по умолчанию 900 секунд. Демонстрационная проверка: `afm-indexer --self-test`.

`--dht-announce-port PORT` включает фоновое объявление всех CID в BitTorrent DHT при старте и каждые `--dht-interval` секунд (по умолчанию 1800). На afmn.tech порт 443. Зеркало поднимается вторым экземпляром: `afm-indexer --addr 127.0.0.1:8082 --home /var/lib/afm-mirror --prefix /mirror --site "AFMN mirror"`; служба `afm-indexer-mirror`, свой ключ и DID (значение - в `config.json` узла), снимки подписаны этим ключом. Запись на зеркале отключена: токен не задан, PUT отвечает 403. Адрес зеркала - `https://afmn.tech/mirror/`.

## Что проверено

- 41 unit-тест ядра (включая конверт сообщений), 4 unit-теста CLI (HTTP-клиент и bootstrap libp2p), 8 интеграционных (включая 4 набора векторов) и 4 unit-теста индексера, всего 57. Сетевой адаптер IPFS DHT (`ipfs.rs`) использует libp2p и живёт только в CLI.
- Векторы `tests/vectors` (CID, JCS, Меркл, Ed25519) проверяются тестом и командой `afm conform`.
- Подпись эталонного `examples/manifest.example.json` проверяется, CID манифеста начинается с `bagaai`.
- Байты демонстрационного артефакта дают CID `bafkreiasdhhozqd3rd24g3hzl6mokthrtlaa2fcra6akqyixd5s3a3ltt4` и `chunk_root` `f0528212a7915c1995303c17fbf48a461c4d00a9e72ad1cad8c72a8cd704b4da`.
- Подмена поля манифеста, подмена байта, подмена и просрочка provider record и снимка отклоняются.
- DHT: ключ `SHA-1("afmn-v0.1:" + cid)`, итеративный поиск; проверено кросс-хостом: узел на VPS объявил CID, клиент с рабочей станции нашёл `91.188.222.193:443`.
- Живой узел: `https://afmn.tech/` работает на `afm-indexer`; `curl -fsS https://afmn.tech/snapshot -o snap.json`, затем `afm check-snapshot snap.json`; портал и Range отвечают 200 и 206. `announce` без токена 403, с токеном 200, поиск и снимок отдаются, слияние двух индексеров и одного недоступного адреса даёт 2 источника в порядке, 1 с ошибкой и без потери записей.
- Совместимость с пилотом на Python: обе реализации дают одинаковый CID артефакта и корень для одного файла и проверяют подпись друг друга.
- Сборка и тесты проверены на чистой копии репозитория без общего каталога артефактов.
- `cargo clippy --all-targets -- -D warnings` и `cargo fmt --check` проходят.

## Границы

- Обнаружение через BitTorrent DHT работает (раздел 7.5, ADR-0014); передачи данных по BitTorrent, а также Nostr, Matrix и Tor нет: это следующие шаги Stage 2 и Stage 3.
- Поиск и снимки локальные; федерация - только слияние снимков по HTTP.
- Provider record создаётся и проверяется локально; `afm dht-announce` публикует его в DHT, индексер объявляет все CID узла фоново (`--dht-announce-port`).
- Нет CI и сборки релиза; тесты запускаются локально.

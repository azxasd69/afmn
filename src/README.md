# Реализация AFMN на Rust

**Статус:** Stage 1, локальное ядро и CLI собраны; сетевой слой не начат.
**Связь:** `spec/afmn-v0.1.md`, `docs/02-architecture.md`, `PLAN.md`, `docs/decisions/ADR-0005-rust-core.md`.

## Состав

| Крейт | Модули | Ответственность |
|---|---|---|
| `afm-core` | `cid`, `chunk`, `util`, `did`, `crypto`, `manifest`, `store` | CID, JCS, дерево Меркла, DID, подпись Ed25519, манифест, локальное хранилище |
| `afm-cli` | `main` | команды `init`, `publish`, `fetch`, `verify`, `cat`, `list`, `id` |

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
afm id [--home DIR]
```

Пример:

```powershell
afm init --home .\node
afm publish README.md --home .\node --kind document --name readme --license unknown
afm verify --home .\node --cid <manifest-cid>
afm fetch <artifact-cid> --home .\node --out copy.md
```

## Раскладка узла

Раскладка совпадает с пилотным узлом на Python, чтобы оба узла могли работать с одним каталогом.

```text
<home>/
  config.json              {"afm":"0.1","did":"did:key:..."}
  keys/author.ed25519      seed 32 байта в hex, права 0600 на Unix
  manifests/<cid>.json     подписанный манифест
  blobs/<artifact>.bin     байты артефакта
```

## Что проверено

- 11 unit-тестов ядра и 4 интеграционных теста.
- Подпись эталонного `examples/manifest.example.json` проверяется, CID манифеста начинается с `bagaai`.
- Байты демонстрационного артефакта дают CID `bafkreiasdhhozqd3rd24g3hzl6mokthrtlaa2fcra6akqyixd5s3a3ltt4` и `chunk_root` `f0528212a7915c1995303c17fbf48a461c4d00a9e72ad1cad8c72a8cd704b4da`.
- Подмена поля манифеста и подмена байта отклоняются.
- Совместимость с пилотом на Python: обе реализации дают одинаковый CID артефакта и корень для одного файла и проверяют подпись друг друга.
- `cargo clippy --all-targets -- -D warnings` и `cargo fmt --check` проходят.

## Границы Stage 1

- Нет сети, индексера и поиска: это Stage 2.
- Нет DHT, BitTorrent и Tor.
- Нет описания формата локального хранилища в спецификации: AFMN-109 открыт.
- Нет CI и сборки релиза; тесты запускаются локально.

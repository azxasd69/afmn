# Быстрый старт

Пять минут от нуля до опубликованного и проверенного артефакта.

## 1. Собрать CLI

```bash
cd src
cargo build --release -p afm-cli
```

Готовый бинарь: `src/target/release/afm` (или `afm.exe` на Windows). Короче собрать в отдельный каталог:

```powershell
$env:CARGO_TARGET_DIR='D:\dev\cache\afm-target'
cargo build --release -p afm-cli
```

## 2. Создать локальный узел

```bash
afm init --home ~/.afm
```

Узел создаёт ключ Ed25519 и печатает свой DID `did:key:...`. Ключ и хранилище лежат в каталоге `--home`; в репозиторий их класть нельзя.

## 3. Опубликовать файл

```bash
afm publish notes.md --kind document --name my-notes --version 0.1.0 \
  --license CC-BY-4.0 --description "Мои заметки" --tags notes,draft --home ~/.afm
```

Команда печатает четыре значения:

- `artifact` - CID байтов (SHA-256 по всем байтам);
- `manifest` - CID манифеста;
- `chunk_root` - корень дерева Меркла по кускам 262144 байта;
- `DID` - автор записи.

Имя артефакта: строчные латинские буквы, цифры, точка, дефис и подчёркивание. Версия: semver. Лицензия: идентификатор SPDX (`CC-BY-4.0`, `CC0-1.0`, `Apache-2.0`, `MIT`) или `unknown`, если прав нет.

## 4. Проверить и прочитать обратно

```bash
afm verify --cid <manifest-cid>              # подпись манифеста и байты в локальном узле
afm list --home ~/.afm                       # что уже опубликовано
afm cat <artifact-cid> --out copy.md --home ~/.afm
```

`afm verify` принимает либо путь к файлу манифеста, либо `--cid`. Он проверяет подпись, CID байтов и `chunk_root`; при подмене одного байта команда завершается с ошибкой.

`afm cat` берёт CID артефакта, а не манифеста. Команда только выдаёт байты: проверка остаётся за `afm verify`. Команда `afm fetch` - синоним `afm cat` и работает с локальным хранилищем, а не с сетью.

## 5. Посчитать CID файла

```bash
afm cid notes.md
```

Печатает `artifact`, `chunk_root` и размер. Это единственный правильный способ сверить скачанный файл с манифестом: совпал `artifact` - совпали байты. С `--json` выводится одна строка JSON.

## 6. Найти в публичном каталоге

```bash
afm search spec --home ~/.afm
curl "https://afmn.tech/v0.1/search?q=spec"
curl "https://afmn.tech/v0.1/search?kind=document&tag=adr&license=CC-BY-4.0"
```

Параметры поиска: `q`, `kind`, `tag`, `author`, `license`, `limit`.

## 7. Скачать из сети и проверить

Проще одной командой: она скачивает манифест и блоб кусками по `Range`, сверяет размер, CID, `chunk_root` и подпись, затем кладёт артефакт в локальный узел.

```bash
afm pull <manifest-cid> --from https://afmn.tech --home ~/.afm --out spec.md
afm pull <manifest-cid> --from https://afmn.tech --from https://afmn.tech/mirror --json
```

`afm pull` продолжает загрузку с готового `spec.md.part`, переходит на следующий `--from` при сбое и при расхождении проверки повторяет всё с нуля. `--no-resume` удаляет префикс перед стартом.

Альтернатива на Python:

```bash
python tools/net/pull.py <manifest-cid>
python tools/net/pull.py <manifest-cid> --home ~/.afm --out spec.md
python tools/net/pull.py --check spec.md <manifest-cid>
```

`--check` проверяет уже скачанный файл и ничего не пишет. Код 1 означает расхождение.

Вручную то же самое:

```bash
curl -o spec.md https://afmn.tech/blob/<artifact-cid>
curl -o manifest.json https://afmn.tech/v0.1/manifest/<manifest-cid>
afm cid spec.md
```

Порядок проверки:

1. Взять манифест и убедиться в подписи: `afm verify manifest.json` (подпись и CID манифеста; про байты команда честно скажет, что их нет локально).
2. Скачать блоб по `artifact` из манифеста.
3. Сравнить `afm cid spec.md` с полем `artifact`. Расхождение означает подмену или обрыв загрузки.
4. При скачивании с чужого узла помнить: узел не центр доверия, доверие даёт только совпадение CID и подпись автора.

## 8. Маршруты узла

| Маршрут | Назначение |
|---|---|
| `GET /` | каталог |
| `GET /healthz`, `GET /health` | состояние узла |
| `GET /v0.1/search` | поиск в JSON |
| `GET /v0.1/manifest/<cid>` | манифест |
| `GET /artifact/<cid>` | карточка артефакта |
| `GET /blob/<cid>` | байты, поддержка `Range` |
| `GET /snapshot` | подписанный снимок индекса |
| `GET /providers/<cid>` | адреса провайдеров из DHT |
| `GET /spec` | спецификация |
| `PUT /v0.1/manifests/<cid>`, `PUT /v0.1/blobs/<cid>` | запись, только с токеном |

## 9. Публикация в общий каталог

Запись в `afmn.tech` требует токен узла. Порядок:

```bash
# манифест и блоб уже лежат в локальном узле после afm publish
curl -X PUT -H "X-AFM-Token: $AFM_TOKEN" \
  --data-binary @manifest.json \
  https://afmn.tech/v0.1/manifests/<manifest-cid>
curl -X PUT -H "X-AFM-Token: $AFM_TOKEN" \
  --data-binary @blob.bin \
  https://afmn.tech/v0.1/blobs/<artifact-cid>
```

Токен хранится вне репозитория. Массовая публикация корпуса: `tools/publish/publish_corpus.py`.

## 10. Частые ошибки

- `cid_mismatch` при записи: манифест правился после подписи. Публикуйте заново, а не редактируйте JSON.
- `verify` пишет "байты: локально отсутствуют": манифест есть, блоб не скачан в этот узел. Скачайте блоб или проверьте файл через `afm cid`.
- `403 forbidden`: нет заголовка `X-AFM-Token` или токен неверный.
- `503` на поиске: сработал лимит частоты, подождите секунду.
- `413` или обрыв на большом файле: узел принимает блобы в память, для больших файлов используйте свой узел и `Range`.

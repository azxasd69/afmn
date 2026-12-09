# Чек-лист релиза

Порядок выпуска версии AFMN. Пункт без отметки означает, что релиз не готов.

## 1. Заморозка

- [ ] Все изменения по теме вошли в ветку `main`, дерево чистое.
- [ ] `CHANGELOG.md` содержит запись о релизе с датой и перечнем изменений.
- [ ] Версия в `src/Cargo.toml` и в манифестах поднята по semver.
- [ ] Контракт не менялся после последнего ADR; иначе ADR добавлен и прошёл ревью.

## 2. Гейты

```bash
cd src
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo run --bin afm -- conform --vectors ../tests/vectors

cd ..
python -m unittest discover -s tests -p "test_*.py"
python tools/validate_manifest.py spec/schemas/manifest.schema.json examples/manifest.example.json
python tools/check_style.py
```

- [ ] Все команды завершились кодом 0.
- [ ] `afm conform` принял все векторы.
- [ ] Стиль: файлов с нарушениями 0.

## 3. Сборка

- [ ] Windows: `cargo build --release --bin afm` и `afm --help`.
- [ ] Linux (WSL, musl): `cargo build --release --target x86_64-unknown-linux-musl -p afm-indexer`.
- [ ] Бинарь узла запускается с `--self-test` и отвечает на `/healthz`.
- [ ] Размер бинаря и потребление памяти записаны в отчёт релиза.

## 4. Каталог и узлы

- [ ] `python tools/publish/check_corpus.py` показывает 0 расхождений.
- [ ] Новые артефакты опубликованы, старые версии сняты `prune_node.py` с резервной копией.
- [ ] Зеркало и второй узел синхронизированы, блобы скачиваются с трёх адресов.
- [ ] `afm merge` трёх снимков даёт источники без дублей.
- [ ] `python tools/net/pull.py <manifest-cid>` скачивает и проверяет артефакт.

## 5. Узел

- [ ] `systemctl restart afm-indexer` прошёл, служба active.
- [ ] `/healthz`, `/spec`, `/snapshot`, `/providers/<cid>` отвечают 200.
- [ ] `PUT` без токена отвечает 403.
- [ ] `/.well-known/afm.json` подписан и содержит только `https://afmn.tech`.
- [ ] Мониторинг: `afmn-monitor.timer` active, локальная задача отработала без ошибок.

## 6. Почта и DNS

- [ ] `python tools/net/check_dns.py` даёт код 0.
- [ ] Письмо на `security@afmn.tech` доходит, ответ с домена проходит DMARC.

## 7. Подсистема и совместимость

- [ ] `afm.lock` воспроизводит установку: те же CID, без выбора новой версии.
- [ ] Профиль `harness-mount` проходит на двух оболочках, уровни H0 и H1.
- [ ] Неизвестный автор не даёт статуса "проверено", исполняемые типы не запускаются сами.
- [ ] Отозванный артефакт не монтируется.

## 8. Документы

- [ ] `README.md`, `PLAN.md`, `docs/plan-*` соответствуют фактическому состоянию.
- [ ] Ссылки в документации не битые.
- [ ] `AGENTS.md` содержит актуальные команды.
- [ ] Отчёт релиза записан в журнал эксплуатации.

## 9. Публикация

- [ ] Тег версии поставлен, аннотация содержит итог релиза.
- [ ] Релиз на GitHub: бинари, контрольные суммы SHA-256, заметки.
- [ ] Реестры пакетов обновлены, если релиз включает SDK или CLI.
- [ ] Каталог AFMN содержит артефакт релиза с лицензией SPDX.

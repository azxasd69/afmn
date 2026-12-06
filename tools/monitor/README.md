# Мониторинг AFMN

Две независимые проверки: на VPS и на рабочей машине. Первая ловит сбой и пишет статус, вторая отправляет письмо, потому что Gmail отклоняет почту с IP VPS (421).

## VPS

- `/usr/local/bin/afmn-monitor.py`, служба `afmn-monitor.service`, таймер `afmn-monitor.timer` каждые 15 минут.
- Проверяет `/health` и `/mirror/health`, свежесть обоих снимков, `provider` и `transports` в `/.well-known/afm.json`, срок TLS (предупреждение меньше 14 дней), наличие узла в DHT по CID спецификации.
- Результат: `/var/lib/afm-monitor/status.json`, строка в журнале службы, код возврата 1 при сбое.

## Рабочая машина

- `tools/monitor/check.py`, задача планировщика Windows `AFMN monitor` каждые 6 часов с 09:10.
- Проверяет те же адреса и TLS, при необходимости DHT через `D:\dev\cache\afm-target\debug\afm.exe`.
- Письмо через `tools/mail/mail.py` на `azxasd69@gmail.com` только при сбое, не чаще раза в 6 часов.
- Состояние: `.monitor/state.json` в корне проекта (в git не попадает).

## Ручной запуск

```powershell
C:\Python314\python.exe D:\AFM\tools\monitor\check.py
C:\Python314\python.exe D:\AFM\tools\monitor\check.py --mail --dry-run
schtasks /Run /TN "AFMN monitor"
```

На VPS:

```bash
systemctl start afmn-monitor.service
cat /var/lib/afm-monitor/status.json
````
Файлы для VPS лежат в `tools/monitor/vps/`: скрипт, служба и таймер. Установка: скопировать скрипт в `/usr/local/bin/afmn-monitor.py`, юниты в `/etc/systemd/system/`, затем `systemctl daemon-reload && systemctl enable --now afmn-monitor.timer`. Каталог `/var/lib/afm-monitor` создать заранее с владельцем `afm`.
`

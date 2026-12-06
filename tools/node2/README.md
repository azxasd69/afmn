# Второй узел AFMN на рабочей машине

Узел работает за NAT, поэтому наружу выходит через обратный SSH-туннель до VPS.

- Данные: `D:\AFM\node2` (свой ключ и DID, манифесты синхронизируются с основного узла).
- Индексер: `afm-indexer --addr 127.0.0.1:18082 --home D:\AFM\node2 --prefix /node2 --site "AFMN node2"`.
- Туннель: `tools/node2/run-node2.py` (paramiko), VPS слушает `127.0.0.1:18082`, host key проверяется по отпечатку.
- Публичный адрес: `https://afmn.tech/node2/` (nginx проксирует на туннель).
- Автозапуск: задача планировщика `AFMN node2` при входе, лог `.node2/node2.log`.
- Запись отключена: токен не задан, PUT отвечает 403.

## Проверка

```powershell
curl.exe -fsS https://afmn.tech/node2/health
curl.exe -fsS https://afmn.tech/node2/snapshot -o node2.json
D:\dev\cache\afm-target\debug\afm.exe check-snapshot node2.json
```

Слияние снимков основного узла и второго:

```powershell
curl.exe -fsS https://afmn.tech/snapshot -o main.json
D:\dev\cache\afm-target\debug\afm.exe merge main.json node2.json
```

Ожидается 2 источника и 3 записи без дублей.

## Остановка

```powershell
schtasks /End /TN "AFMN node2"
Get-Process afm-indexer | Stop-Process
```

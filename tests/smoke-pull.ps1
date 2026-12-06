param(
    [string]$Base = 'https://afmn.tech',
    [string]$Python = 'C:\Python314\python.exe',
    [string]$Repo = 'D:\AFM'
)

$ErrorActionPreference = 'Stop'
$work = Join-Path $env:TEMP ('afm-pull-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Force $work | Out-Null

$item = (Invoke-RestMethod "$Base/v0.1/search?q=quickstart" -TimeoutSec 30).items | Select-Object -First 1
if (-not $item) { throw 'в каталоге нет afm-quickstart' }
$cid = $item.cid
Write-Host "манифест: $cid ($($item.name) $($item.version))"

& $Python "$Repo\tools\net\pull.py" $cid --from $Base --home $work
if ($LASTEXITCODE -ne 0) { throw "pull вернул $LASTEXITCODE" }

$blob = Get-ChildItem (Join-Path $work 'blobs') -Filter '*.bin' | Select-Object -First 1
if (-not $blob) { throw 'блоб не сохранён' }

& $Python "$Repo\tools\net\pull.py" --check $blob.FullName $cid --from $Base --home $work
if ($LASTEXITCODE -ne 0) { throw "проверка файла вернула $LASTEXITCODE" }

$tampered = Join-Path $work 'tampered.bin'
$bytes = [System.IO.File]::ReadAllBytes($blob.FullName)
$bytes[0] = [byte](($bytes[0] + 1) % 256)
[System.IO.File]::WriteAllBytes($tampered, $bytes)

& $Python "$Repo\tools\net\pull.py" --check $tampered $cid --from $Base --home $work | Out-Null
if ($LASTEXITCODE -eq 0) { throw 'подмена байта не обнаружена' }

[System.IO.Directory]::Delete($work, $true)
Write-Host 'smoke-pull: ok'

# Проверка федерации: основной индексер и зеркало отдают разные подписанные снимки,
# клиент сливает их без дублей.
# Запуск: pwsh -NoProfile -File tests/smoke-federation.ps1 [-Bin DIR]
param(
    [string]$Bin = 'D:\dev\cache\afm-target\debug'
)

$ErrorActionPreference = 'Stop'
$afm = Join-Path $Bin 'afm.exe'
if (-not (Test-Path $afm)) { throw "нет файла $afm, соберите cargo build" }

$work = Join-Path ([System.IO.Path]::GetTempPath()) ("afmn-fed-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Force $work | Out-Null
try {
    $main = Join-Path $work 'main.json'
    $mirror = Join-Path $work 'mirror.json'
    Invoke-WebRequest -Uri 'https://afmn.tech/snapshot' -OutFile $main -UseBasicParsing -TimeoutSec 30
    Invoke-WebRequest -Uri 'https://afmn.tech/mirror/snapshot' -OutFile $mirror -UseBasicParsing -TimeoutSec 30

    $mainText = Get-Content -Raw $main
    $mirrorText = Get-Content -Raw $mirror
    $mainDid = ($mainText | ConvertFrom-Json).indexer
    $mirrorDid = ($mirrorText | ConvertFrom-Json).indexer
    if ($mainDid -eq $mirrorDid) { throw "оба снимка подписаны одним ключом: $mainDid" }

    $merged = & $afm merge $main $mirror
    $text = ($merged -join "`n")
    if ($text -notmatch '2 в порядке') { throw "слияние: $text" }
    if ($text -notmatch 'записей 3') { throw "слияние: $text" }

    "federation ok: {0} и {1}, 2 источника, 3 записи" -f $mainDid.Substring(0, 24), $mirrorDid.Substring(0, 24)
} finally {
    Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
}

# Проверка импорта объявлений Nostr в индексер.
# Сценарий: узел A публикует артефакт и объявляет его в релее; пустой индексер B
# получает манифест и блоб только через объявление (без прямой передачи из A).
# Требует сеть до релея. Запуск: pwsh -NoProfile -File tests/smoke-nostr.ps1

param(
    [string]$Relay = "wss://nos.lol",
    [switch]$Keep
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$env:RUSTUP_HOME = "D:\dev\rustup"
$env:CARGO_HOME = "D:\dev\cargo"
$env:RUSTUP_TOOLCHAIN = "1.99.1-x86_64-pc-windows-msvc"
$env:CARGO_TARGET_DIR = "D:\dev\cache\afm-target"
$target = $env:CARGO_TARGET_DIR

function Fail([string]$message) {
    Write-Host "ОШИБКА: $message" -ForegroundColor Red
    exit 1
}

function Wait-Health([string]$url) {
    for ($i = 0; $i -lt 60; $i++) {
        try {
            $r = Invoke-WebRequest -Uri $url -TimeoutSec 2 -UseBasicParsing
            if ($r.StatusCode -eq 200) { return }
        } catch {
            Start-Sleep -Milliseconds 250
        }
    }
    Fail "не поднялся $url"
}

& cargo build --release --manifest-path (Join-Path $root "src\Cargo.toml") -p afm-cli -p afm-indexer 2>&1 | Out-Null
if ($LASTEXITCODE -ne 0) { Fail "сборка" }
$afm = Join-Path $target "release\afm.exe"
$indexer = Join-Path $target "release\afm-indexer.exe"

$work = Join-Path $env:TEMP ("afm-nostr-smoke-" + [guid]::NewGuid().ToString("N").Substring(0, 8))
$homeA = Join-Path $work "a"
$homeB = Join-Path $work "b"
New-Item -ItemType Directory -Path $homeA, $homeB -Force | Out-Null
$sample = Join-Path $work "sample.txt"
$payload = "AFMN Nostr import smoke " + (Get-Date -Format "yyyy-MM-dd HH:mm:ss") + "`n"
Set-Content -Path $sample -Value $payload -NoNewline -Encoding utf8

& $afm init --home $homeA | Out-Null
if ($LASTEXITCODE -ne 0) { Fail "init узла A" }

$name = "nostr-smoke-" + [guid]::NewGuid().ToString("N").Substring(0, 6)
$out = & $afm publish $sample --kind document --name $name --version 0.1.0 --license CC0-1.0 --tags nostr,smoke --home $homeA
$manifest = ($out | Select-String -Pattern "^manifest: (\S+)$").Matches[0].Groups[1].Value
$artifact = ($out | Select-String -Pattern "^artifact: (\S+)$").Matches[0].Groups[1].Value
if (-not $manifest) { Fail "не получен CID манифеста" }
Write-Host "артефакт: $artifact"
Write-Host "манифест: $manifest"

$procA = Start-Process -FilePath $indexer -ArgumentList @("--addr", "127.0.0.1:18090", "--home", $homeA, "--token", "test-a", "--site", "smoke A") -PassThru -WindowStyle Hidden
$procB = $null
try {
    Wait-Health "http://127.0.0.1:18090/health"
    Write-Host "узел A поднят"

    $announce = & $afm nostr-announce $manifest --relay $Relay --home $homeA
    if ($LASTEXITCODE -ne 0) { Fail "объявление не принято: $announce" }
    Write-Host "объявление принято релеем $Relay"
    Start-Sleep -Seconds 3

    $found = & $afm nostr-find --relay $Relay --cid $manifest --limit 10
    if ($LASTEXITCODE -ne 0) { Fail "поиск в релее не нашёл объявление: $found" }
    Write-Host "поиск в релее: $found"

    $procB = Start-Process -FilePath $indexer -ArgumentList @("--addr", "127.0.0.1:18091", "--home", $homeB, "--token", "test-b", "--site", "smoke B") -PassThru -WindowStyle Hidden
    Wait-Health "http://127.0.0.1:18091/health"
    $empty = Invoke-RestMethod "http://127.0.0.1:18091/v0.1/search?q=$name" -TimeoutSec 5
    if ($empty.total -ne 0) { Fail "индексер B не пуст" }
    Write-Host "узел B пуст перед импортом"

    $import = & $afm nostr-import --relay $Relay --indexer "http://127.0.0.1:18091" --source "http://127.0.0.1:18090" --token test-b --cid $manifest --blob
    if ($LASTEXITCODE -ne 0) { Fail "импорт: $import" }
    Write-Host $import

    $search = Invoke-RestMethod "http://127.0.0.1:18091/v0.1/search?q=$name" -TimeoutSec 5
    if ($search.total -ne 1) { Fail "после импорта найдено $($search.total) записей" }
    if ($search.items[0].cid -ne $manifest) { Fail "CID не совпал" }
    Write-Host "поиск на B: 1 запись, CID совпал"

    $blob = Invoke-WebRequest "http://127.0.0.1:18091/blob/$artifact" -TimeoutSec 10 -UseBasicParsing
    $text = [System.Text.Encoding]::UTF8.GetString($blob.Content)
    if ($text -ne $payload) { Fail "байты блоба не совпали" }
    Write-Host "блоб на B: $($blob.Content.Length) байт, совпал"

    $again = & $afm nostr-import --relay $Relay --indexer "http://127.0.0.1:18091" --source "http://127.0.0.1:18090" --token test-b --cid $manifest
    if ($LASTEXITCODE -ne 0 -or ($again -join " ") -notmatch "уже было: 1") { Fail "повторный импорт не идемпотентен: $again" }
    Write-Host "повторный импорт: уже было 1"

    Write-Host "PASS: объявление Nostr перенесено в индексер с проверкой подписи, CID и байтов" -ForegroundColor Green
} finally {
    foreach ($proc in @($procA, $procB)) {
        if ($proc -and -not $proc.HasExited) { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue }
    }
    if (-not $Keep) { Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue }
}

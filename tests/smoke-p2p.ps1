# Проверка обмена по libp2p на одной машине.
# Сценарий: узел A принимает ANNOUNCE, узел B отправляет манифест; A проверяет
# подпись и CID, сохраняет манифест и отвечает RECEIPT; повтор даёт duplicate.
# Запуск: pwsh -NoProfile -File tests/smoke-p2p.ps1

param(
    [int]$Port = 19110,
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

& cargo build --release --manifest-path (Join-Path $root "src\Cargo.toml") -p afm-cli 2>&1 | Out-Null
if ($LASTEXITCODE -ne 0) { Fail "сборка" }
$afm = Join-Path $target "release\afm.exe"

$work = Join-Path $env:TEMP ("afm-p2p-smoke-" + [guid]::NewGuid().ToString("N").Substring(0, 8))
$homeA = Join-Path $work "a"
$homeB = Join-Path $work "b"
New-Item -ItemType Directory -Path $homeA, $homeB -Force | Out-Null
$sample = Join-Path $work "sample.txt"
Set-Content -Path $sample -Value ("p2p smoke " + (Get-Date -Format "HH:mm:ss")) -NoNewline -Encoding utf8
& $afm init --home $homeB | Out-Null
$out = & $afm publish $sample --kind document --name p2p-smoke --version 0.1.0 --license CC0-1.0 --home $homeB
$cid = ($out | Select-String -Pattern "^manifest: (\S+)$").Matches[0].Groups[1].Value
if (-not $cid) { Fail "нет CID манифеста" }

$log = Join-Path $work "serve.log"
$server = Start-Process -FilePath $afm -ArgumentList @("p2p-serve", "--listen", "/ip4/127.0.0.1/tcp/$Port", "--home", $homeA, "--seconds", "120") -PassThru -RedirectStandardOutput $log -RedirectStandardError "$log.err" -WindowStyle Hidden
try {
    $peer = $null
    for ($i = 0; $i -lt 40; $i++) {
        Start-Sleep -Milliseconds 500
        if (Test-Path $log) {
            $text = Get-Content $log -Raw
            $match = [regex]::Match($text, "/p2p/(\S+)")
            if ($match.Success) { $peer = $match.Groups[1].Value.Trim(); break }
        }
    }
    if (-not $peer) { Fail "сервер не поднялся: $(Get-Content $log -Raw -ErrorAction SilentlyContinue)" }
    $address = "/ip4/127.0.0.1/tcp/$Port/p2p/$peer"
    Write-Host "сервер: $address"

    $first = & $afm p2p-send $cid --peer $address --home $homeB --seconds 20
    if ($LASTEXITCODE -ne 0) { Fail "отправка: $first" }
    if (($first -join " ") -notmatch '"verified":true') { Fail "нет подтверждения: $first" }
    Write-Host "ANNOUNCE принят, RECEIPT verified"

    $list = & $afm list --home $homeA
    if (($list -join " ") -notmatch [regex]::Escape($cid)) { Fail "манифест не сохранён на A: $list" }
    Write-Host "манифест сохранён на A"

    $second = & $afm p2p-send $cid --peer $address --home $homeB --seconds 20
    if (($second -join " ") -notmatch '"duplicate":true') { Fail "повтор не идемпотентен: $second" }
    Write-Host "повтор: duplicate true"

    Write-Host "PASS: обмен по libp2p, проверка подписи и CID, идемпотентность" -ForegroundColor Green
} finally {
    if ($server -and -not $server.HasExited) { Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue }
    if (-not $Keep) { Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue }
}

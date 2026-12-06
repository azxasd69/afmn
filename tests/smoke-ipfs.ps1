# Проверка адаптера IPFS DHT на одной машине.
# Сценарий: провайдер объявляет CID, искатель находит его через Kademlia,
# повторный поиск чужого CID не находит провайдеров.
# Запуск: pwsh -NoProfile -File tests/smoke-ipfs.ps1

param(
    [int]$Port = 19010,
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

$work = Join-Path $env:TEMP ("afm-ipfs-smoke-" + [guid]::NewGuid().ToString("N").Substring(0, 8))
$homeDir = Join-Path $work "node"
New-Item -ItemType Directory -Path $homeDir -Force | Out-Null
$sample = Join-Path $work "sample.txt"
Set-Content -Path $sample -Value ("ipfs dht smoke " + (Get-Date -Format "HH:mm:ss")) -NoNewline -Encoding utf8
& $afm init --home $homeDir | Out-Null
if ($LASTEXITCODE -ne 0) { Fail "init" }
$out = & $afm publish $sample --kind document --name ipfs-smoke --version 0.1.0 --license CC0-1.0 --home $homeDir
$artifact = ($out | Select-String -Pattern "^artifact: (\S+)$").Matches[0].Groups[1].Value
if (-not $artifact) { Fail "нет CID артефакта" }

$log = Join-Path $work "provide.log"
$provider = Start-Process -FilePath $afm -ArgumentList @("ipfs-provide", $artifact, "--listen", "/ip4/127.0.0.1/tcp/$Port", "--seconds", "120") -PassThru -RedirectStandardOutput $log -RedirectStandardError "$log.err" -WindowStyle Hidden
try {
    $peer = $null
    for ($i = 0; $i -lt 60; $i++) {
        Start-Sleep -Milliseconds 500
        if (Test-Path $log) {
            $text = Get-Content $log -Raw
            $match = [regex]::Match($text, "/p2p/(\S+)")
            if ($match.Success -and $text -match "провайдер объявлен") {
                $peer = $match.Groups[1].Value.Trim()
                break
            }
        }
    }
    if (-not $peer) { Fail "провайдер не объявился: $(Get-Content $log -Raw -ErrorAction SilentlyContinue)" }
    $address = "/ip4/127.0.0.1/tcp/$Port/p2p/$peer"
    Write-Host "провайдер: $address"

    $found = & $afm ipfs-find $artifact --peer $address --seconds 20
    if ($LASTEXITCODE -ne 0 -or ($found -join " ") -notmatch "провайдеров: 1") { Fail "поиск не нашёл провайдера: $found" }
    Write-Host "поиск: 1 провайдер"

    $other = "bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku"
    $empty = & $afm ipfs-find $other --peer $address --seconds 8
    if ($LASTEXITCODE -eq 0) { Fail "чужой CID не должен находиться: $empty" }
    Write-Host "чужой CID: провайдеров нет"

    $resolved = & $afm resolve $artifact --no-bt --peer $address --seconds 15
    if ($LASTEXITCODE -ne 0 -or ($resolved -join " ") -notmatch "IPFS DHT: 1") { Fail "resolve --no-bt: $resolved" }
    Write-Host "resolve только через IPFS: 1"

    Write-Host "PASS: провайдер найден через IPFS DHT, чужой CID отклонён" -ForegroundColor Green
} finally {
    if ($provider -and -not $provider.HasExited) { Stop-Process -Id $provider.Id -Force -ErrorAction SilentlyContinue }
    if (-not $Keep) { Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue }
}

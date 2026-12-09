# Крупный артефакт: потоковый PUT блоба больше 64 МиБ, потоковый GET и afm pull.
# Проверяется, что память индексера не растёт с размером файла.
#
# Запуск: pwsh -NoProfile -File tests/smoke-large-transfer.ps1

param(
    [int]$Port = 19250,
    [int]$SizeMb = 80,
    [switch]$Keep
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$env:RUSTUP_HOME = "D:\dev\rustup"
$env:CARGO_HOME = "D:\dev\cargo"
$env:CARGO_TARGET_DIR = "D:\dev\cache\afm-target"
$target = $env:CARGO_TARGET_DIR
$token = "large-transfer-token"

function Fail([string]$message) {
    Write-Host "ОШИБКА: $message" -ForegroundColor Red
    exit 1
}

function Wait-Health([string]$url) {
    for ($i = 0; $i -lt 60; $i++) {
        try {
            Invoke-RestMethod $url -TimeoutSec 2 | Out-Null
            return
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

$work = Join-Path $env:TEMP ("afm-large-smoke-" + [guid]::NewGuid().ToString("N").Substring(0, 8))
New-Item -ItemType Directory -Path $work, (Join-Path $work "node"), (Join-Path $work "src"), (Join-Path $work "dst") -Force | Out-Null

$file = Join-Path $work "large.bin"
$stream = [System.IO.File]::Create($file)
$block = New-Object byte[] 1048576
for ($i = 0; $i -lt $SizeMb; $i++) {
    for ($j = 0; $j -lt $block.Length; $j++) {
        $block[$j] = [byte](($i * 31 + $j) % 251)
    }
    $stream.Write($block, 0, $block.Length)
}
$stream.Close()
$originalHash = (Get-FileHash $file -Algorithm SHA256).Hash
Write-Host "файл: $SizeMb МБ"

& $afm init --home (Join-Path $work "src") | Out-Null
$out = & $afm publish $file --kind dataset --name large-smoke --license CC0-1.0 --home (Join-Path $work "src")
$artifact = ($out | Select-String -Pattern "^artifact: (\S+)$").Matches[0].Groups[1].Value
$cid = ($out | Select-String -Pattern "^manifest: (\S+)$").Matches[0].Groups[1].Value
if (-not $artifact -or -not $cid) { Fail "нет CID" }

$proc = Start-Process -FilePath $indexer -ArgumentList @("--addr", "127.0.0.1:$Port", "--home", (Join-Path $work "node"), "--token", $token) -PassThru -WindowStyle Hidden
try {
    Wait-Health "http://127.0.0.1:$Port/healthz"
    $base = "http://127.0.0.1:$Port"
    $manifestFile = Join-Path (Join-Path $work "src") "manifests\$cid.json"

    $code = & curl.exe -s -o (Join-Path $work "put-manifest.json") -w "%{http_code}" -X PUT `
        -H "X-AFM-Token: $token" -H "Content-Type: application/json" `
        --data-binary "@$manifestFile" "$base/v0.1/manifests/$cid"
    if ($code -ne "201") { Fail "PUT манифеста: $code" }

    $code = & curl.exe -s -o (Join-Path $work "put-blob.json") -w "%{http_code}" -X PUT `
        -H "X-AFM-Token: $token" --data-binary "@$file" "$base/v0.1/blobs/$artifact"
    if ($code -ne "201") { Fail "PUT блоба: $code" }
    Write-Host "PUT блоба $SizeMb МБ: 201" -ForegroundColor Green

    $download = Join-Path $work "download.bin"
    $job = Start-Job -ScriptBlock {
        param($url, $path)
        & curl.exe -s -o $path $url
    } -ArgumentList "$base/blob/$artifact", $download
    $peak = 0
    while ($job.State -eq "Running") {
        try {
            $proc.Refresh()
            if ($proc.WorkingSet64 -gt $peak) { $peak = $proc.WorkingSet64 }
        } catch { }
        Start-Sleep -Milliseconds 10
    }
    Wait-Job $job | Out-Null
    Remove-Job $job
    if ((Get-FileHash $download -Algorithm SHA256).Hash -ne $originalHash) { Fail "GET: байты" }
    if ($peak -gt 64MB) { Fail "память индексера при GET: $([math]::Round($peak / 1MB, 1)) МБ" }
    Write-Host "GET без Range: байты совпали, пик индексера $([math]::Round($peak / 1MB, 1)) МБ" -ForegroundColor Green

    & $afm pull $cid --from $base --home (Join-Path $work "dst") --json | Out-Null
    if ($LASTEXITCODE -ne 0) { Fail "afm pull" }
    & $afm verify --cid $cid --home (Join-Path $work "dst") | Out-Null
    if ($LASTEXITCODE -ne 0) { Fail "afm verify после pull" }
    $pulled = Join-Path (Join-Path $work "dst") "blobs\$artifact.bin"
    if ((Get-FileHash $pulled -Algorithm SHA256).Hash -ne $originalHash) { Fail "pull: байты" }
    Write-Host "afm pull и verify: ok" -ForegroundColor Green

    Write-Host "PASS: крупный блоб принят и отдан потоком" -ForegroundColor Green
} finally {
    if ($proc -and -not $proc.HasExited) { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue }
    if (-not $Keep) { Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue }
}

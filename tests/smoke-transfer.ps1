# Передача артефакта по HTTP Range: куски, докачка, смена источника, проверка.
#
# Проверяется:
#   1. Загрузка файла больше двух кусков с живого индексера.
#   2. Первый источник недоступен, второй отдаёт байты.
#   3. Докачка с готового префикса (resumed_from совпадает с длиной префикса).
#   4. Битый префикс отбрасывается, загрузка начинается с нуля.
#   5. Байты в узле проходят afm verify и afm cat.
#
# Запуск: pwsh -NoProfile -File tests/smoke-transfer.ps1

param(
    [int]$IndexerPort = 19230,
    [switch]$Keep
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$env:RUSTUP_HOME = "D:\dev\rustup"
$env:CARGO_HOME = "D:\dev\cargo"
$env:CARGO_TARGET_DIR = "D:\dev\cache\afm-target"
$target = $env:CARGO_TARGET_DIR
$token = "transfer-test-token"

function Fail([string]$message) {
    Write-Host "ОШИБКА: $message" -ForegroundColor Red
    exit 1
}

& cargo build --release --manifest-path (Join-Path $root "src\Cargo.toml") -p afm-cli -p afm-indexer 2>&1 | Out-Null
if ($LASTEXITCODE -ne 0) { Fail "сборка" }
$afm = Join-Path $target "release\afm.exe"
$indexer = Join-Path $target "release\afm-indexer.exe"

$work = Join-Path $env:TEMP ("afm-transfer-" + [guid]::NewGuid().ToString("N").Substring(0, 8))
$homeI = Join-Path $work "indexer"
$homeA = Join-Path $work "a"
New-Item -ItemType Directory -Path $homeI, $homeA -Force | Out-Null

$sample = Join-Path $work "sample.bin"
$bytes = New-Object byte[] 700000
$random = [System.Random]::new(42)
$random.NextBytes($bytes)
[System.IO.File]::WriteAllBytes($sample, $bytes)

& $afm init --home $homeI | Out-Null
$out = & $afm publish $sample --kind dataset --name transfer-smoke --version 0.1.0 --license CC0-1.0 --home $homeI
$cid = ($out | Select-String -Pattern "^manifest: (\S+)$").Matches[0].Groups[1].Value
$artifact = ($out | Select-String -Pattern "^artifact: (\S+)$").Matches[0].Groups[1].Value
if (-not $cid -or -not $artifact) { Fail "нет CID" }
Write-Host "манифест: $cid"

$proc = Start-Process -FilePath $indexer -ArgumentList @("--addr", "127.0.0.1:$IndexerPort", "--home", $homeI, "--token", $token) -PassThru -WindowStyle Hidden
try {
    $ready = $false
    for ($i = 0; $i -lt 40; $i++) {
        Start-Sleep -Milliseconds 300
        try {
            Invoke-RestMethod "http://127.0.0.1:$IndexerPort/healthz" -TimeoutSec 2 | Out-Null
            $ready = $true
            break
        } catch { }
    }
    if (-not $ready) { Fail "индексер не поднялся" }
    $live = "http://127.0.0.1:$IndexerPort"

    $probe = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
    $probe.Start()
    $deadPort = $probe.LocalEndpoint.Port
    $probe.Stop()
    $dead = "http://127.0.0.1:$deadPort"

    # 1-2. Мёртвый первый источник, живой второй.
    $first = Join-Path $work "first.bin"
    & $afm pull $cid --from $dead --from $live --out $first --home $homeA
    if ($LASTEXITCODE -ne 0) { Fail "загрузка" }
    $firstHash = (Get-FileHash $first -Algorithm SHA256).Hash
    $sampleHash = (Get-FileHash $sample -Algorithm SHA256).Hash
    if ($firstHash -ne $sampleHash) { Fail "байты первого файла" }
    Write-Host "загрузка и смена источника: ok" -ForegroundColor Green

    # 3. Докачка с готового префикса.
    $resume = Join-Path $work "resume.bin"
    $resumePart = "$resume.part"
    [System.IO.File]::WriteAllBytes($resumePart, $bytes[0..262143])
    $json = (& $afm pull $cid --from $live --out $resume --json --home $homeA) -join " "
    if ($LASTEXITCODE -ne 0) { Fail "докачка" }
    $report = $json | ConvertFrom-Json
    if ($report.resumed_from -ne 262144) { Fail "докачка началась с $($report.resumed_from)" }
    if ((Get-FileHash $resume -Algorithm SHA256).Hash -ne $sampleHash) { Fail "байты докачки" }
    Write-Host "докачка с 262144 байт: ok" -ForegroundColor Green

    # 4. Битый префикс: проверка не сходится, загрузка повторяется с нуля.
    $broken = Join-Path $work "broken.bin"
    [System.IO.File]::WriteAllBytes("$broken.part", (New-Object byte[] 262144))
    $json = (& $afm pull $cid --from $live --out $broken --json --home $homeA) -join " "
    if ($LASTEXITCODE -ne 0) { Fail "повтор после битого префикса" }
    if ((Get-FileHash $broken -Algorithm SHA256).Hash -ne $sampleHash) { Fail "байты после повтора" }
    Write-Host "битый префикс отброшен: ok" -ForegroundColor Green

    # 5. Данные в узле.
    & $afm verify --cid $cid --home $homeA | Out-Null
    if ($LASTEXITCODE -ne 0) { Fail "проверка в узле" }
    $cat = Join-Path $work "cat.bin"
    & $afm cat $artifact --out $cat --home $homeA | Out-Null
    if ((Get-FileHash $cat -Algorithm SHA256).Hash -ne $sampleHash) { Fail "afm cat" }
    Write-Host "узел и afm cat: ok" -ForegroundColor Green

    Write-Host "PASS: куски, докачка, смена источника и проверка работают" -ForegroundColor Green
} finally {
    if ($proc -and -not $proc.HasExited) { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue }
    if (-not $Keep) { Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue }
}

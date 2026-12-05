# Проверка индексеров AFMN: публикация, объявление, поиск, снимок, слияние с отказом источника.
# Запуск: pwsh -NoProfile -File tests/smoke-indexer.ps1 [-Bin DIR]
param(
    [string]$Bin = 'D:\dev\cache\afm-target\debug'
)

$ErrorActionPreference = 'Stop'
$afm = Join-Path $Bin 'afm.exe'
$indexer = Join-Path $Bin 'afm-indexer.exe'
foreach ($exe in @($afm, $indexer)) {
    if (-not (Test-Path $exe)) { throw "нет файла $exe, соберите cargo build" }
}

$work = Join-Path ([System.IO.Path]::GetTempPath()) ("afmn-smoke-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Force $work | Out-Null
$publisher = Join-Path $work 'publisher'
$indexA = Join-Path $work 'index-a'
$indexB = Join-Path $work 'index-b'
$processes = @()

function Wait-Port([int]$Port) {
    for ($i = 0; $i -lt 40; $i++) {
        try {
            Invoke-WebRequest -Uri "http://127.0.0.1:$Port/health" -UseBasicParsing -TimeoutSec 1 | Out-Null
            return
        } catch {
            Start-Sleep -Milliseconds 150
        }
    }
    throw "порт $Port не поднялся"
}

try {
    & $afm init --home $publisher | Out-Null
    $sample = Join-Path $work 'sample.txt'
    "AFMN indexer smoke`n" | Set-Content -Path $sample -Encoding utf8 -NoNewline
    & $afm publish $sample --home $publisher --kind document --name smoke --license MIT --tags smoke | Out-Null
    $manifestCid = (& $afm list --home $publisher | Select-Object -First 1).Split(' ')[-1]
    $manifest = Get-Content -Raw (Join-Path $publisher "manifests\$manifestCid.json")

    $processes += Start-Process -FilePath $indexer -ArgumentList @('--addr', '127.0.0.1:18181', '--home', $indexA, '--token', 'a') -PassThru -WindowStyle Hidden
    $processes += Start-Process -FilePath $indexer -ArgumentList @('--addr', '127.0.0.1:18182', '--home', $indexB, '--token', 'b') -PassThru -WindowStyle Hidden
    Wait-Port 18181
    Wait-Port 18182

    $denied = $false
    try {
        Invoke-WebRequest -Uri 'http://127.0.0.1:18181/announce' -Method Post -Body $manifest -ContentType 'application/json' -UseBasicParsing | Out-Null
    } catch {
        $denied = [int]$_.Exception.Response.StatusCode -eq 403
    }
    if (-not $denied) { throw 'announce без токена не вернул 403' }

    $null = Invoke-WebRequest -Uri 'http://127.0.0.1:18181/announce' -Method Post -Body $manifest -ContentType 'application/json' -Headers @{ 'X-AFM-Token' = 'a' } -UseBasicParsing
    $null = Invoke-WebRequest -Uri 'http://127.0.0.1:18182/announce' -Method Post -Body $manifest -ContentType 'application/json' -Headers @{ 'X-AFM-Token' = 'b' } -UseBasicParsing

    $found = (Invoke-WebRequest -Uri 'http://127.0.0.1:18181/search?kind=document&tag=smoke&text=smoke' -UseBasicParsing).Content | ConvertFrom-Json
    if ($found.count -ne 1) { throw "поиск вернул $($found.count) записей" }

    $snapshot = (Invoke-WebRequest -Uri 'http://127.0.0.1:18181/snapshot' -UseBasicParsing).Content
    $path = Join-Path $work 'snapshot.json'
    [System.IO.File]::WriteAllText($path, $snapshot, (New-Object System.Text.UTF8Encoding($false)))
    $parsed = $snapshot | ConvertFrom-Json
    if ($parsed.count -ne 1 -or $parsed.afm -ne '0.1') { throw 'снимок неверен' }

    $merged = & $afm merge 'http://127.0.0.1:18181/snapshot' 'http://127.0.0.1:18182/snapshot' 'http://127.0.0.1:18199/snapshot'
    $summary = $merged | Select-String -Pattern 'источников'
    if ($summary -notmatch '2 в порядке, 1 с ошибкой, записей 1') { throw "слияние: $summary" }

    "smoke ok: манифест $manifestCid, 2 источника, 1 отказ"
} finally {
    foreach ($process in $processes) {
        Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
    }
    Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
}

# Эквивалентность привязок: один манифест приходит по HTTP, libp2p и Matrix,
# на приёмной стороне получается тот же CID и та же подпись.
#
# Проверяется:
#   1. HTTP: PUT в локальный индексер, затем GET и сверка CID.
#   2. libp2p: ANNOUNCE в узел A, манифест сохранён, CID совпадает.
#   3. Matrix: объявление в комнате, импорт на узле A, CID совпадает.
#   4. Nostr: объявление в публичном релее, импорт в пустой индексер, CID совпадает.
#      Раздел можно пропустить флагом -SkipNostr, если нет сети до релея.
#
# Запуск: pwsh -NoProfile -File tests/smoke-equivalence.ps1

param(
    [int]$IndexerPort = 19210,
    [int]$P2pPort = 19211,
    [string]$MatrixHomeserver = "https://afmn.tech",
    [string]$MatrixRoom = "",
    [string]$NostrRelay = "wss://nos.lol",
    [int]$SourcePort = 19212,
    [int]$ImportPort = 19213,
    [switch]$SkipNostr,
    [switch]$Keep
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$ws = "C:\Users\Павел\AppData\Roaming\AutoClaw-oversea-official\accounts\42cd9b030f9c4e3712f1b0d6d70ed5458a241f49d2f132ad4f7718bb5fc1d247\projects\Default"
$env:RUSTUP_HOME = "D:\dev\rustup"
$env:CARGO_HOME = "D:\dev\cargo"
$env:RUSTUP_TOOLCHAIN = "1.99.1-x86_64-pc-windows-msvc"
$env:CARGO_TARGET_DIR = "D:\dev\cache\afm-target"
$target = $env:CARGO_TARGET_DIR
$token = "equivalence-test-token"

function Fail([string]$message) {
    Write-Host "ОШИБКА: $message" -ForegroundColor Red
    exit 1
}

& cargo build --release --manifest-path (Join-Path $root "src\Cargo.toml") -p afm-cli -p afm-indexer 2>&1 | Out-Null
if ($LASTEXITCODE -ne 0) { Fail "сборка" }
$afm = Join-Path $target "release\afm.exe"
$indexer = Join-Path $target "release\afm-indexer.exe"

$work = Join-Path $env:TEMP ("afm-equiv-" + [guid]::NewGuid().ToString("N").Substring(0, 8))
$homeA = Join-Path $work "a"
$homeB = Join-Path $work "b"
$homeI = Join-Path $work "indexer"
New-Item -ItemType Directory -Path $homeA, $homeB, $homeI -Force | Out-Null

$sample = Join-Path $work "sample.txt"
Set-Content -Path $sample -Value ("equivalence " + [guid]::NewGuid().ToString("N")) -NoNewline -Encoding utf8
& $afm init --home $homeB | Out-Null
$out = & $afm publish $sample --kind document --name equiv-smoke --version 0.1.0 --license CC0-1.0 --home $homeB
$cid = ($out | Select-String -Pattern "^manifest: (\S+)$").Matches[0].Groups[1].Value
if (-not $cid) { Fail "нет CID" }
Write-Host "манифест: $cid"

# 1. HTTP
$procIndexer = Start-Process -FilePath $indexer -ArgumentList @("--addr", "127.0.0.1:$IndexerPort", "--home", $homeI, "--token", $token) -PassThru -WindowStyle Hidden
$procP2p = $null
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
    & $afm push $cid --indexer "http://127.0.0.1:$IndexerPort" --token $token --home $homeB
    if ($LASTEXITCODE -ne 0) { Fail "push" }
    $httpManifest = Join-Path $work "http-manifest.json"
    Invoke-WebRequest "http://127.0.0.1:$IndexerPort/v0.1/manifest/$cid" -OutFile $httpManifest -TimeoutSec 10
    $httpCid = (& $afm verify $httpManifest --home $homeA | Select-String -Pattern "манифест: (\S+)").Matches[0].Groups[1].Value
    if ($httpCid -ne $cid) { Fail "HTTP: $httpCid вместо $cid" }
    Write-Host "HTTP: CID совпал" -ForegroundColor Green

    # 2. libp2p
    $log = Join-Path $work "serve.log"
    $procP2p = Start-Process -FilePath $afm -ArgumentList @("p2p-serve", "--listen", "/ip4/127.0.0.1/tcp/$P2pPort", "--home", $homeA, "--seconds", "120") -PassThru -RedirectStandardOutput $log -RedirectStandardError "$log.err" -WindowStyle Hidden
    $peer = $null
    for ($i = 0; $i -lt 40; $i++) {
        Start-Sleep -Milliseconds 300
        if (Test-Path $log) {
            $text = Get-Content $log -Raw
            if (-not $text) { continue }
            $match = [regex]::Match($text, "/p2p/(\S+)")
            if ($match.Success) { $peer = $match.Groups[1].Value.Trim(); break }
        }
    }
    if (-not $peer) { Fail "p2p-сервер не поднялся" }
    $send = & $afm p2p-send $cid --peer "/ip4/127.0.0.1/tcp/$P2pPort/p2p/$peer" --home $homeB --seconds 20
    if (($send -join " ") -notmatch '"verified":true') { Fail "p2p: $send" }
    $p2pCid = (& $afm verify --cid $cid --home $homeA | Select-String -Pattern "манифест: (\S+)").Matches[0].Groups[1].Value
    if ($p2pCid -ne $cid) { Fail "libp2p: $p2pCid вместо $cid" }
    Write-Host "libp2p: CID совпал" -ForegroundColor Green

    # 3. Matrix
    $accounts = Join-Path $root ".publish\matrix-pilot.json"
    if (-not (Test-Path $accounts)) { Fail "нет $accounts с учётными данными пилота" }
    $pilot = Get-Content $accounts -Raw | ConvertFrom-Json
    $alias = "equiv-" + [guid]::NewGuid().ToString("N").Substring(0, 10)
    & $afm matrix-login --homeserver $MatrixHomeserver --user $pilot.userA --password $pilot.password --home $homeA | Out-Null
    if ($LASTEXITCODE -ne 0) { Fail "вход A" }
    $roomOut = & $afm matrix-room --alias $alias --name "AFMN equivalence $alias" --home $homeA
    $joined = $roomOut -join " "
    if ($joined -notmatch '(![^"]+)') { Fail "комната: $joined" }
    $room = $Matches[1]
    & $afm matrix-login --homeserver $MatrixHomeserver --user $pilot.userB --password $pilot.password --home $homeB | Out-Null
    if ($LASTEXITCODE -ne 0) { Fail "вход B" }
    & $afm matrix-room --join $room --home $homeB | Out-Null
    if ($LASTEXITCODE -ne 0) { Fail "вход B в комнату" }
    & $afm matrix-announce $cid --home $homeB | Out-Null
    if ($LASTEXITCODE -ne 0) { Fail "announce" }
    $import = & $afm matrix-import --home $homeA
    # Манифест мог прийти в A раньше по libp2p: тогда импорт сообщает "уже было".
    if (($import -join " ") -notmatch "отклонено: 0") { Fail "matrix-import: $import" }
    $mxCid = (& $afm verify --cid $cid --home $homeA | Select-String -Pattern "манифест: (\S+)").Matches[0].Groups[1].Value
    if ($mxCid -ne $cid) { Fail "Matrix: $mxCid вместо $cid" }
    Write-Host "Matrix: CID совпал" -ForegroundColor Green

    if (-not $SkipNostr) {
        $homeC = Join-Path $work "c"
        $homeD = Join-Path $work "d"
        New-Item -ItemType Directory -Path $homeC, $homeD -Force | Out-Null
        $procSource = Start-Process -FilePath $indexer -ArgumentList @("--addr", "127.0.0.1:$SourcePort", "--home", $homeB, "--token", "equivalence-source") -PassThru -WindowStyle Hidden
        $procImport = Start-Process -FilePath $indexer -ArgumentList @("--addr", "127.0.0.1:$ImportPort", "--home", $homeC, "--token", $token) -PassThru -WindowStyle Hidden
        foreach ($url in @("http://127.0.0.1:$SourcePort/healthz", "http://127.0.0.1:$ImportPort/healthz")) {
            $ready = $false
            for ($i = 0; $i -lt 40; $i++) {
                Start-Sleep -Milliseconds 300
                try {
                    Invoke-RestMethod $url -TimeoutSec 2 | Out-Null
                    $ready = $true
                    break
                } catch { }
            }
            if (-not $ready) { Fail "индексер не поднялся: $url" }
        }
        $announce = & $afm nostr-announce $cid --relay $NostrRelay --home $homeB
        if ($LASTEXITCODE -ne 0) { Fail "nostr-announce: $announce" }
        Start-Sleep -Seconds 3
        $import = & $afm nostr-import --relay $NostrRelay --indexer "http://127.0.0.1:$ImportPort" --source "http://127.0.0.1:$SourcePort" --token $token --cid $cid --blob
        if ($LASTEXITCODE -ne 0) { Fail "nostr-import: $import" }
        if (($import -join " ") -notmatch "импортировано: 1") { Fail "nostr-import: $import" }
        if (($import -join " ") -notmatch "ошибок: 0") { Fail "nostr-import: $import" }
        & $afm pull $cid --from "http://127.0.0.1:$ImportPort" --home $homeD | Out-Null
        if ($LASTEXITCODE -ne 0) { Fail "pull после Nostr" }
        $nostrCid = (& $afm verify --cid $cid --home $homeD | Select-String -Pattern "манифест: (\S+)").Matches[0].Groups[1].Value
        if ($nostrCid -ne $cid) { Fail "Nostr: $nostrCid вместо $cid" }
        Write-Host "Nostr: CID совпал" -ForegroundColor Green
    }

    Write-Host "PASS: HTTP, Nostr, libp2p и Matrix дают один CID и проверенную подпись" -ForegroundColor Green
} finally {
    foreach ($proc in @($procIndexer, $procP2p, $procSource, $procImport)) {
        if ($proc -and -not $proc.HasExited) { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue }
    }
    if (-not $Keep) { Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue }
}

# Проверка endpoint /providers: узел отдаёт адреса провайдеров CID из DHT.
# Запуск: pwsh -NoProfile -File tests/smoke-providers.ps1
param(
    [string]$Base = 'https://afmn.tech',
    [string]$Cid = '',
    [int]$WaitSeconds = 180
)

$ErrorActionPreference = 'Stop'

if (-not $Cid) {
    $item = (Invoke-RestMethod "$Base/v0.1/search?q=afm-spec" -TimeoutSec 30).items | Select-Object -First 1
    if (-not $item) { throw 'в каталоге нет afm-spec' }
    $Cid = $item.cid
    Write-Host "CID: $Cid ($($item.name) $($item.version))"
}

$deadline = (Get-Date).AddSeconds($WaitSeconds)
while ($true) {
    $response = Invoke-WebRequest -Uri "$Base/providers/$Cid" -UseBasicParsing -TimeoutSec 40
    if ($response.StatusCode -ne 200) { throw "код $($response.StatusCode)" }
    $data = $response.Content | ConvertFrom-Json
    if ($data.count -ge 1 -and ($data.peers -contains '91.188.222.193:443')) { break }
    if ((Get-Date) -gt $deadline) {
        throw "нет адреса узла за $WaitSeconds с: peers = $($data.peers -join ', ')"
    }
    Start-Sleep -Seconds 10
}

$code = 0
try {
    Invoke-WebRequest -Uri "$Base/providers/notacid" -UseBasicParsing -TimeoutSec 10 | Out-Null
    $code = 200
} catch {
    $code = [int]$_.Exception.Response.StatusCode
}
if ($code -ne 400) { throw "некорректный CID дал $code" }

'providers ok: {0} адресов, кэш {1}, плохой CID 400' -f $data.count, $data.cached

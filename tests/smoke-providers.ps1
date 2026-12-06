# Проверка endpoint /providers: узел отдаёт адреса провайдеров CID из DHT.
# Запуск: pwsh -NoProfile -File tests/smoke-providers.ps1
param(
    [string]$Base = 'https://afmn.tech',
    [string]$Cid = 'bagaaieracptcih3bkqcfignt2u2ryaxgoj2uy2vuxml4qymymtshwnxav2dq'
)

$ErrorActionPreference = 'Stop'

$response = Invoke-WebRequest -Uri "$Base/providers/$Cid" -UseBasicParsing -TimeoutSec 40
if ($response.StatusCode -ne 200) { throw "код $($response.StatusCode)" }
$data = $response.Content | ConvertFrom-Json
if ($data.count -lt 1) { throw "count = $($data.count)" }
if (-not ($data.peers -contains '91.188.222.193:443')) { throw "нет адреса узла: $($data.peers -join ', ')" }

$code = 0
try {
    Invoke-WebRequest -Uri "$Base/providers/notacid" -UseBasicParsing -TimeoutSec 10 | Out-Null
    $code = 200
} catch {
    $code = [int]$_.Exception.Response.StatusCode
}
if ($code -ne 400) { throw "некорректный CID дал $code" }

'providers ok: {0} адресов, кэш {1}, плохой CID 400' -f $data.count, $data.cached

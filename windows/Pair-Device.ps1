#Requires -Version 5.1
param([Parameter(Mandatory)][string]$MemberOrigin)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Net.Http
Add-Type -AssemblyName System.Security
Import-Module (Join-Path $PSScriptRoot 'DevicePairing.psm1') -Force

$secret = Read-Host 'Setup code from My Telemetry' -AsSecureString
$pointer = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($secret)
try {
    $claim = New-WyvernPairingProof -MemberOrigin $MemberOrigin -SetupCode ([Runtime.InteropServices.Marshal]::PtrToStringBSTR($pointer))
} finally {
    [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($pointer)
    $secret.Dispose()
}
$handler = [Net.Http.HttpClientHandler]::new()
$handler.AllowAutoRedirect = $false
$handler.UseCookies = $false
$client = [Net.Http.HttpClient]::new($handler)
$client.Timeout = [TimeSpan]::FromSeconds(10)
$client.MaxResponseContentBufferSize = 8192
$content = [Net.Http.StringContent]::new(($claim | ConvertTo-Json -Compress),[Text.Encoding]::UTF8,'application/json')
$response = $null
try {
    $response = $client.PostAsync(($MemberOrigin + '/devices/claim'),$content).GetAwaiter().GetResult()
    if ($response.StatusCode -ne [Net.HttpStatusCode]::Created) { throw 'Pairing request was rejected or enrollment is unavailable.' }
    # Bound fields and JSON depth before deserializing.
    $json = $response.Content.ReadAsStringAsync().GetAwaiter().GetResult()
    if ($json -notmatch '^\s*\{(?:\s*"\w+"\s*:\s*"[A-Za-z0-9_-]+"\s*,?){3}\}\s*$') { throw 'Invalid claim response.' }
    $result = ConvertFrom-Json $json
    if ($result.requestId -notmatch '^[0-9a-fA-F-]{36}$' -or $result.pickup -cnotmatch '^[A-Za-z0-9_-]{43}$') { throw 'Invalid pairing receipt.' }
    $bytes = [Convert]::FromBase64String($claim.publicKey.Replace('-','+').Replace('_','/')+'==')
    $sha = [Security.Cryptography.SHA256]::Create()
    try { $fingerprint = [BitConverter]::ToString($sha.ComputeHash($bytes)).Replace('-','').ToLowerInvariant() } finally { $sha.Dispose() }
    if ($result.fingerprint -cne $fingerprint) { throw 'The service acknowledged a different key.' }
    $directory = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Wyvern\Telemetry'
    [IO.Directory]::CreateDirectory($directory) | Out-Null
    $protected = [Security.Cryptography.ProtectedData]::Protect([Text.Encoding]::UTF8.GetBytes($json),$null,[Security.Cryptography.DataProtectionScope]::CurrentUser)
    $file = Join-Path $directory ('pending-'+[guid]::Parse($result.requestId)+'.bin')
    [IO.File]::WriteAllBytes($file,$protected)
    Write-Output "PC awaiting approval. Compare this fingerprint on My Telemetry: $fingerprint"
} finally {
    if ($response) { $response.Dispose() }
    $content.Dispose()
    $client.Dispose()
}

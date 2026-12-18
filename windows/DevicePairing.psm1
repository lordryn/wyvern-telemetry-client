# Windows PowerShell 5.1. Only the public key and its signature leave CNG.
function New-WyvernPairingProof {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory)][ValidatePattern('^[A-Za-z0-9_-]{32}$')][string]$SetupCode,
        [string]$MemberOrigin,
        [switch]$SelfTest
    )
    $ErrorActionPreference = 'Stop'
    if ($SelfTest) { $MemberOrigin = 'https://self-test.invalid' }
    else {
        # The standalone pairing prototype has no client token yet. Pin its approved origin.
        $hash = [Security.Cryptography.SHA256]::Create()
        try { $id = [BitConverter]::ToString($hash.ComputeHash([Text.Encoding]::UTF8.GetBytes($MemberOrigin))).Replace('-','') }
        finally { $hash.Dispose() }
        if ($id -ne 'f9d5f960efde1a9e3e9bab36f687205700b22d63445c11e10f57c366b5d074c8') { throw 'Unapproved pairing origin.' }
    }
    $provider = [Security.Cryptography.CngProvider]::new('Microsoft Platform Crypto Provider')
    $name = if ($SelfTest) { 'Wyvern.Test.' + [guid]::NewGuid() } else { 'Wyvern.Telemetry.Device.v1' }
    $key = $null
    $signer = $null
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        if ([Security.Cryptography.CngKey]::Exists($name, $provider)) {
            if ($SelfTest) { throw 'Temporary key name already exists.' }
            $key = [Security.Cryptography.CngKey]::Open($name, $provider)
        } else {
            $options = [Security.Cryptography.CngKeyCreationParameters]::new()
            $options.Provider = $provider
            $options.ExportPolicy = [Security.Cryptography.CngExportPolicies]::None
            $options.KeyUsage = [Security.Cryptography.CngKeyUsages]::Signing
            $key = [Security.Cryptography.CngKey]::Create([Security.Cryptography.CngAlgorithm]::ECDsaP256, $name, $options)
        }
        if ($key.ExportPolicy -ne [Security.Cryptography.CngExportPolicies]::None) { throw 'The device key must be non-exportable.' }
        $blob = $key.Export([Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob)
        if ($blob.Length -ne 72 -or [Text.Encoding]::ASCII.GetString($blob,0,4) -cne 'ECS1' -or [BitConverter]::ToInt32($blob,4) -ne 32) {
            throw 'Expected a P-256 ECDSA public key.'
        }
        # DER SubjectPublicKeyInfo prefix for id-ecPublicKey / prime256v1.
        $prefix = [Convert]::FromBase64String('MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE')
        [byte[]]$spki = $prefix + $blob[8..71]
        $publicKey = [Convert]::ToBase64String($spki).TrimEnd('=').Replace('+','-').Replace('/','_')
        $message = @('wyvern-device-claim-v1',$MemberOrigin,$SetupCode,$publicKey) -join [char]10
        $signer = [Security.Cryptography.ECDsaCng]::new($key)
        $signature = $signer.SignHash($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($message)))
        [pscustomobject]@{
            code = $SetupCode
            publicKey = $publicKey
            signature = [Convert]::ToBase64String($signature).TrimEnd('=').Replace('+','-').Replace('/','_')
        }
    } finally {
        if ($signer) { $signer.Dispose() }
        if ($key) { try { if ($SelfTest) { $key.Delete() } } finally { $key.Dispose() } }
        $sha.Dispose()
    }
}
Export-ModuleMember -Function New-WyvernPairingProof

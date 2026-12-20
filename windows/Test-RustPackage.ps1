#Requires -Version 5.1
param([string]$Directory = "$PSScriptRoot\bin\unsigned-preview-rust")
$ErrorActionPreference = 'Stop'

$setup = (Resolve-Path -LiteralPath "$Directory\Wyvern-Telemetry-Setup.exe").Path
$zip = (Resolve-Path -LiteralPath "$Directory\Wyvern-Telemetry-Windows-x64.zip").Path
$sums = Get-Content -LiteralPath "$Directory\SHA256SUMS.txt"

foreach ($file in @($setup, $zip)) {
    $line = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant() + '  ' + (Split-Path $file -Leaf)
    if ($sums -notcontains $line) { throw "Checksum mismatch for $file" }
}

$out = & "$PSScriptRoot\..\target\release\wyvern-cli.exe" token -Action Preview -RequireBundledRuntime
if ($LASTEXITCODE -ne 0 -or ($out -join "`n") -notmatch 'Offline preview only') {
    throw 'Offline preview check failed.'
}

'Rust package, metadata, checksums and offline preview checks passed.'

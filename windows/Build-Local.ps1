#Requires -Version 5.1
[CmdletBinding()]
param([switch]$BuildOnly)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
if (![Environment]::Is64BitProcess -or $env:PROCESSOR_ARCHITECTURE -ne 'AMD64') {
    throw 'Use Windows x64 with 64-bit Windows PowerShell.'
}
if (!(Test-Path "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe") -or
    (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\NET Framework Setup\NDP\v4\Full').Release -lt 528040) {
    throw 'Install .NET Framework 4.8 or later before building.'
}
$repo = Split-Path $PSScriptRoot
$temp = [IO.Path]::GetTempPath()
$id = 'wyvern-build-' + [guid]::NewGuid().ToString('N')
$work = (New-Item -ItemType Directory -Path (Join-Path $temp $id)).FullName
$oldPath = $env:Path
Push-Location -LiteralPath $repo
try {
    Write-Host '[1/5] Downloading and verifying the temporary Node.js toolchain...'
    $archive = Join-Path $work 'node.zip'
    $version = '24.24.0'
    $name = "node-v$version-win-x64"
    $hash = '97cde0e6f2bfc44422cdb37ea507ca06f257b8bd70852ee532d44684e46561fc'
    Invoke-WebRequest -UseBasicParsing -Uri "https://nodejs.org/dist/v$version/$name.zip" -OutFile $archive
    if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $hash) {
        throw 'Node.js download failed checksum verification.'
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::ExtractToDirectory($archive,$work)
    $tools = Join-Path $work $name
    $node = Join-Path $tools 'node.exe'
    $signature = Get-AuthenticodeSignature -LiteralPath $node
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'OpenJS Foundation') {
        throw 'Node.js publisher verification failed.'
    }
    $env:Path = "$tools;$oldPath"
    Write-Host '[2/5] Installing locked project dependencies...'
    & (Join-Path $tools 'npm.cmd') ci --ignore-scripts --no-audit --no-fund
    if ($LASTEXITCODE) { throw 'Dependency installation failed.' }
    Write-Host '[3/5] Running offline client tests...'
    & $node --test
    if ($LASTEXITCODE) { throw 'Client tests failed.' }
    Write-Host '[4/5] Building the unsigned Windows installer...'
    & "$PSScriptRoot\Package-Pilot.ps1" -UnsignedPreview -NodePath $node
    Write-Host '[5/5] Checking installation, integrity, repair and removal...'
    & "$PSScriptRoot\Test-Package.ps1"
    $setup = Join-Path $PSScriptRoot 'bin\unsigned-preview\Wyvern-Telemetry-Setup.exe'
    Write-Host "Ready: $setup"
    if (!$BuildOnly) { Start-Process -FilePath $setup -WorkingDirectory (Split-Path $setup) }
} finally {
    Pop-Location
    $env:Path = $oldPath
    if ((Split-Path $work -Leaf) -eq $id -and
        (Resolve-Path -LiteralPath $work).Path -eq [IO.Path]::GetFullPath((Join-Path $temp $id)) -and
        !((Get-Item -LiteralPath $work).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        Remove-Item -LiteralPath $work -Recurse -Force
    }
}

#Requires -Version 5.1
param(
    [string]$OutputDirectory = (Join-Path $PSScriptRoot 'bin'),
    [string]$ReleaseManifest,
    [switch]$Release
)
$ErrorActionPreference = 'Stop'

$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
if ((Test-Path $cargoBin) -and ($env:PATH -notlike "*$cargoBin*")) {
    $env:PATH = "$cargoBin;$env:PATH"
}
$winlibs = Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages\BrechtSanders.WinLibs.POSIX.UCRT*\mingw64\bin" -Directory -ErrorAction SilentlyContinue | Select-Object -First 1
if ($winlibs -and ($env:PATH -notlike "*$($winlibs.FullName)*")) {
    $env:PATH = "$($winlibs.FullName);$env:PATH"
}

$repo = Split-Path $PSScriptRoot
Push-Location -LiteralPath $repo
try {
    $cargoArgs = @('build', '--bin', 'wyvern-telemetry', '--bin', 'wyvern-cli')
    if ($Release -or $ReleaseManifest) {
        $cargoArgs += '--release'
    }
    if ($ReleaseManifest) {
        $env:WYVERN_RELEASE_MANIFEST = (Resolve-Path -LiteralPath $ReleaseManifest).Path
        $cargoArgs += @('--features', 'wyvern_release')
    } else {
        Remove-Item Env:WYVERN_RELEASE_MANIFEST -ErrorAction SilentlyContinue
    }

    & cargo.exe @cargoArgs
    if ($LASTEXITCODE -ne 0) { throw 'Rust client compilation failed.' }

    $profileDir = if ($Release -or $ReleaseManifest) { 'release' } else { 'debug' }
    [IO.Directory]::CreateDirectory($OutputDirectory) | Out-Null
    $app = Join-Path $OutputDirectory 'Wyvern Telemetry.exe'
    $cli = Join-Path $OutputDirectory 'wyvern-cli.exe'
    Copy-Item -LiteralPath (Join-Path $repo "target\$profileDir\wyvern-telemetry.exe") -Destination $app -Force
    Copy-Item -LiteralPath (Join-Path $repo "target\$profileDir\wyvern-cli.exe") -Destination $cli -Force
    Write-Output $app
} finally {
    Remove-Item Env:WYVERN_RELEASE_MANIFEST -ErrorAction SilentlyContinue
    Pop-Location
}

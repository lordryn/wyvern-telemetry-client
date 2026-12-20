#Requires -Version 5.1
[CmdletBinding()]
param(
    [switch]$DevelopmentBuild,
    [switch]$UnsignedPreview
)
$ErrorActionPreference = 'Stop'

if (!$DevelopmentBuild -and !$UnsignedPreview) {
    $UnsignedPreview = $true
}

$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
if ((Test-Path $cargoBin) -and ($env:PATH -notlike "*$cargoBin*")) {
    $env:PATH = "$cargoBin;$env:PATH"
}
$winlibs = Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages\BrechtSanders.WinLibs.POSIX.UCRT*\mingw64\bin" -Directory -ErrorAction SilentlyContinue | Select-Object -First 1
if ($winlibs -and ($env:PATH -notlike "*$($winlibs.FullName)*")) {
    $env:PATH = "$($winlibs.FullName);$env:PATH"
}

$repo = Split-Path $PSScriptRoot
$stage = Join-Path ([IO.Path]::GetTempPath()) ('wyvern-rust-portable-' + [guid]::NewGuid())
$directory = New-Item -ItemType Directory -Path $stage
$outputRoot = Join-Path $PSScriptRoot 'bin'
[IO.Directory]::CreateDirectory($outputRoot) | Out-Null

Push-Location -LiteralPath $repo
try {
    $docsDir = Join-Path $stage 'docs'
    [IO.Directory]::CreateDirectory($docsDir) | Out-Null
    foreach ($doc in 'LICENSE','PRIVACY.md','CODE_SIGNING.md','SECURITY.md') {
        Copy-Item -LiteralPath (Join-Path $repo $doc) -Destination (Join-Path $docsDir $doc) -Force
    }

    # Step 1: Build wyvern-cli.exe in release mode first so its hash is included in the release manifest
    & cargo.exe build --release --bin wyvern-cli
    if ($LASTEXITCODE -ne 0) { throw 'Could not build wyvern-cli.exe.' }
    Copy-Item -LiteralPath (Join-Path $repo 'target\release\wyvern-cli.exe') -Destination (Join-Path $stage 'wyvern-cli.exe') -Force

    # Step 2: Build Wyvern Telemetry.exe with embedded SHA-256 release manifest
    $manifest = Join-Path $directory.Parent.FullName ($directory.Name + '.sha256')
    try {
        if ($DevelopmentBuild) {
            & (Join-Path $PSScriptRoot 'Build-Rust.ps1') -OutputDirectory $stage -Release
        } else {
            Get-ChildItem -LiteralPath $stage -File -Force -Recurse | Sort-Object FullName | ForEach-Object {
                $relative = $_.FullName.Substring($stage.Length + 1).Replace('\','/')
                (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash + '|' + $relative
            } | Set-Content -LiteralPath $manifest -Encoding UTF8
            & (Join-Path $PSScriptRoot 'Build-Rust.ps1') -OutputDirectory $stage -ReleaseManifest $manifest -Release
        }
    } finally {
        if (Test-Path -LiteralPath $manifest) { Remove-Item -LiteralPath $manifest -Force }
    }

    # Step 3: Create portable ZIP archive (bare relative entry names)
    $zip = Join-Path $directory.Parent.FullName ($directory.Name + '.zip')
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::CreateFromDirectory($stage, $zip, [IO.Compression.CompressionLevel]::Optimal, $false)

    # Step 4: Compile Wyvern-Telemetry-Setup.exe embedding the portable ZIP
    $env:WYVERN_PACKAGE_ZIP = $zip
    & cargo.exe build --release --bin Wyvern-Telemetry-Setup
    if ($LASTEXITCODE -ne 0) { throw 'Could not build Wyvern-Telemetry-Setup.exe.' }
    $wizardBuilt = Join-Path $repo 'target\release\Wyvern-Telemetry-Setup.exe'

    $output = Join-Path $outputRoot $(if ($DevelopmentBuild) { 'development-rust' } else { 'unsigned-preview-rust' })
    [IO.Directory]::CreateDirectory($output) | Out-Null

    $cargoToml = Get-Content -LiteralPath (Join-Path $repo 'Cargo.toml') -Raw
    if ($cargoToml -notmatch '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"') {
        throw 'Could not parse version from Cargo.toml.'
    }
    $expectedFileVer = $Matches[1] + '.0'

    foreach ($exe in @($wizardBuilt, (Join-Path $stage 'Wyvern Telemetry.exe'))) {
        $metadata = (Get-Item -LiteralPath $exe).VersionInfo
        if ($metadata.ProductName -cne 'Wyvern Telemetry' -or $metadata.ProductVersion -cne $expectedFileVer) {
            throw "Product metadata mismatch on $exe (got ProductName='$($metadata.ProductName)', ProductVersion='$($metadata.ProductVersion)', expected '$expectedFileVer')."
        }
    }

    Copy-Item -LiteralPath $wizardBuilt -Destination "$output\Wyvern-Telemetry-Setup.exe" -Force
    Move-Item -LiteralPath $zip -Destination "$output\Wyvern-Telemetry-Windows-x64.zip" -Force

    if (!$DevelopmentBuild) {
        Get-FileHash -LiteralPath "$output\Wyvern-Telemetry-Setup.exe","$output\Wyvern-Telemetry-Windows-x64.zip" -Algorithm SHA256 |
            ForEach-Object { $_.Hash.ToLowerInvariant() + '  ' + (Split-Path $_.Path -Leaf) } |
            Set-Content -LiteralPath "$output\SHA256SUMS.txt" -Encoding ascii
    }
    Write-Output "$output\Wyvern-Telemetry-Windows-x64.zip"
} finally {
    Remove-Item Env:WYVERN_PACKAGE_ZIP -ErrorAction SilentlyContinue
    Pop-Location
    if (Test-Path -LiteralPath $stage) {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
}

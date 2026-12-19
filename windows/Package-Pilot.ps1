#Requires -Version 5.1
[CmdletBinding(DefaultParameterSetName='Certificate')]
param(
    [Parameter(ParameterSetName='Development',Mandatory)][switch]$DevelopmentBuild,
    [Parameter(ParameterSetName='Preview',Mandatory)][switch]$UnsignedPreview,
    [Parameter(ParameterSetName='Certificate')][string]$CertificateThumbprint,
    [Parameter(ParameterSetName='Artifact',Mandatory)][string]$ArtifactMetadata,
    [Parameter(ParameterSetName='Artifact',Mandatory)][string]$SignToolPath,
    [Parameter(ParameterSetName='Artifact',Mandatory)][string]$SigningLibrary,
    [Parameter(ParameterSetName='Certificate')]
    [Parameter(ParameterSetName='Artifact')]
    [ValidateNotNullOrEmpty()][string]$ExpectedPublisher,
    [string]$NodePath = (Get-Command node.exe).Source
)
$ErrorActionPreference = 'Stop'
if ($PSCmdlet.ParameterSetName -eq 'Artifact') {
    $SignToolPath = (Resolve-Path -LiteralPath $SignToolPath).Path
    $SigningLibrary = (Resolve-Path -LiteralPath $SigningLibrary).Path
    $ArtifactMetadata = (Resolve-Path -LiteralPath $ArtifactMetadata).Path
    foreach ($tool in $SignToolPath,$SigningLibrary) {
        $publisher = Get-AuthenticodeSignature -LiteralPath $tool
        if ($publisher.Status -ne 'Valid' -or $publisher.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation,') {
            throw 'Use Microsoft-signed SignTool and Artifact Signing components.'
        }
    }
    $profile = Get-Content -LiteralPath $ArtifactMetadata -Raw | ConvertFrom-Json
    if (!$profile.CodeSigningAccountName -or !$profile.CertificateProfileName -or
        $profile.Endpoint -notmatch '^https://[a-z0-9-]+\.codesigning\.azure\.net/?$') {
        throw 'Check the Artifact Signing metadata file and regional endpoint.'
    }
} elseif (!$DevelopmentBuild -and !$UnsignedPreview) {
    if ($CertificateThumbprint -notmatch '^[0-9a-fA-F]{40}$') { throw 'Release builds require a trusted code-signing certificate thumbprint.' }
    $certificate = Get-Item -LiteralPath ("Cert:\CurrentUser\My\" + $CertificateThumbprint)
    if (!$certificate.HasPrivateKey -or $certificate.NotAfter -le (Get-Date)) {
        throw 'Release signing requires a current certificate and its private key.'
    }
}
function Protect-ReleaseFile([string]$Path) {
    if ($DevelopmentBuild -or $UnsignedPreview) { return }
    if ($ArtifactMetadata) {
        & $SignToolPath sign /fd SHA256 /tr 'http://timestamp.acs.microsoft.com' /td SHA256 /dlib $SigningLibrary /dmdf $ArtifactMetadata $Path
        if ($LASTEXITCODE) { throw 'Artifact Signing failed.' }
        & $SignToolPath verify /pa /all /tw $Path
        if ($LASTEXITCODE) { throw 'Windows could not verify the timestamped release.' }
    } else {
        Set-AuthenticodeSignature -FilePath $Path -Certificate $certificate -HashAlgorithm SHA256 -TimestampServer 'http://timestamp.digicert.com' | Out-Null
    }
    $signed = Get-AuthenticodeSignature -LiteralPath $Path
    if ($signed.Status -ne 'Valid' -or !$signed.TimeStamperCertificate) { throw "Publisher signature or timestamp verification failed for $Path" }
    if ($ExpectedPublisher) {
        $actual = $signed.SignerCertificate.GetNameInfo([System.Security.Cryptography.X509Certificates.X509NameType]::SimpleName, $false)
        if (![string]::Equals($actual, $ExpectedPublisher, [System.StringComparison]::OrdinalIgnoreCase)) {
            throw 'Publisher name does not match the expected identity. Release blocked.'
        }
    }
}
$repo = Split-Path $PSScriptRoot
$runtime = (Resolve-Path -LiteralPath $NodePath).Path
$signature = Get-AuthenticodeSignature -LiteralPath $runtime
if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'OpenJS Foundation') { throw 'Expected a publisher-verified Node.js runtime.' }
if ((Get-Item -LiteralPath $runtime).VersionInfo.ProductVersion -ne '24.24.0') { throw 'This package requires Node.js 24.24.0 x64.' }
if ((& $runtime -p 'process.arch') -ne 'x64') { throw 'Build with the x64 Node.js runtime.' }
$version = & $runtime -p 'process.version'
$stage = Join-Path ([IO.Path]::GetTempPath()) ('wyvern-portable-' + [guid]::NewGuid())
$directory = New-Item -ItemType Directory -Path $stage
$output = Join-Path $PSScriptRoot 'bin'
[IO.Directory]::CreateDirectory($output) | Out-Null
try {
    foreach ($name in 'runtime','windows','preview','protocol') { [IO.Directory]::CreateDirectory((Join-Path $stage $name)) | Out-Null }
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'PilotApp.config') -Destination (Join-Path $stage 'Wyvern Telemetry.exe.config')
    Copy-Item -LiteralPath $runtime -Destination "$stage/runtime/node.exe"
    Invoke-WebRequest -UseBasicParsing "https://raw.githubusercontent.com/nodejs/node/$version/LICENSE" -OutFile "$stage/runtime/LICENSE.txt"
    Copy-Item "$PSScriptRoot/Client-Token.ps1","$PSScriptRoot/ShipLoss.ps1" "$stage/windows/"
    foreach ($name in 'game.mjs','frame.mjs','snapshot.mjs','location-log.mjs') { Copy-Item "$repo/preview/$name" "$stage/preview/" }
    foreach ($name in 'cockpit.cjs','snapshot.mjs','client-token.cjs') { Copy-Item "$repo/protocol/$name" "$stage/protocol/" }
    Copy-Item "$repo/LICENSE","$repo/PRIVACY.md","$repo/CODE_SIGNING.md","$repo/SECURITY.md" "$stage/windows/"
    Copy-Item "$repo/package.json","$repo/package-lock.json" $stage
    npm.cmd ci --prefix $stage --omit=dev --ignore-scripts --no-audit --no-fund
    if ($LASTEXITCODE) { throw 'Could not install locked dependencies.' }
    $manifest = Join-Path $directory.Parent.FullName ($directory.Name+'.sha256')
    if ($DevelopmentBuild) {
        & (Join-Path $PSScriptRoot 'Build-Pilot.ps1') -OutputDirectory $stage
    } else {
        try {
            Get-ChildItem -LiteralPath $stage -File -Force -Recurse | Sort-Object FullName | ForEach-Object {
                $relative = $_.FullName.Substring($stage.Length + 1).Replace('\','/')
                (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash + '|' + $relative
            } | Set-Content -LiteralPath $manifest -Encoding UTF8
            & (Join-Path $PSScriptRoot 'Build-Pilot.ps1') -OutputDirectory $stage -ReleaseManifest $manifest
        } finally {
            if (Test-Path -LiteralPath $manifest) { Remove-Item -LiteralPath $manifest }
        }
    }
    Protect-ReleaseFile (Join-Path $stage 'Wyvern Telemetry.exe')
    $zip = Join-Path $directory.Parent.FullName ($directory.Name+'.zip')
    # Use bare relative entry names. Explorer may show an empty folder for archives rooted at "./".
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::CreateFromDirectory($stage,$zip,[IO.Compression.CompressionLevel]::Optimal,$false)
    $compiler = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
    $wizard = Join-Path $stage 'Wyvern-Telemetry-Setup.exe'
    & $compiler /nologo /target:winexe /optimize+ "/out:$wizard" "/resource:$zip,WyvernPackage" "/resource:$repo/PRIVACY.md,PrivacyPolicy" "/win32icon:$(Join-Path $PSScriptRoot 'wyvern.ico')" "/win32manifest:$(Join-Path $PSScriptRoot 'PilotApp.manifest')" /reference:Microsoft.CSharp.dll /reference:System.Windows.Forms.dll /reference:System.Drawing.dll /reference:System.IO.Compression.dll /reference:System.IO.Compression.FileSystem.dll "$(Join-Path $PSScriptRoot 'TelemetrySetup.cs')" (Join-Path $PSScriptRoot 'ReleaseVersion.cs') (Join-Path $PSScriptRoot 'TaskbarIdentity.cs')
    if ($LASTEXITCODE) { throw 'Could not build the Windows setup wizard.' }
    Protect-ReleaseFile $wizard
    if ($DevelopmentBuild) {
        $output = Join-Path $output 'development'
        [IO.Directory]::CreateDirectory($output) | Out-Null
    }
    else {
        $output = Join-Path $output $(if ($UnsignedPreview) { 'unsigned-preview' } else { 'release' })
        [IO.Directory]::CreateDirectory($output) | Out-Null
    }
    foreach ($exe in @($wizard, (Join-Path $stage 'Wyvern Telemetry.exe'))) {
        $metadata=(Get-Item -LiteralPath $exe).VersionInfo
        if ($metadata.ProductName -cne 'Wyvern Telemetry' -or $metadata.ProductVersion -cne ((Get-Content "$repo/package.json" -Raw | ConvertFrom-Json).version+'.0')) {throw 'Product metadata mismatch.'}
    }
    Move-Item -LiteralPath $wizard -Destination "$output/Wyvern-Telemetry-Setup.exe" -Force
    Move-Item -LiteralPath $zip -Destination "$output/Wyvern-Telemetry-Windows-x64.zip" -Force
    if (!$DevelopmentBuild) {
        Get-FileHash -LiteralPath "$output/Wyvern-Telemetry-Setup.exe","$output/Wyvern-Telemetry-Windows-x64.zip" -Algorithm SHA256 |
            ForEach-Object { $_.Hash.ToLowerInvariant() + '  ' + (Split-Path $_.Path -Leaf) } |
            Set-Content -LiteralPath "$output/SHA256SUMS.txt" -Encoding ascii
    }
    Write-Output "$output/Wyvern-Telemetry-Windows-x64.zip"
} finally {
    if ((Resolve-Path -LiteralPath $stage).Path -eq $directory.FullName -and $directory.Parent.FullName.TrimEnd('\') -eq [IO.Path]::GetTempPath().TrimEnd('\') -and $directory.Name -match '^wyvern-portable-[0-9a-f-]{36}$') {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
}

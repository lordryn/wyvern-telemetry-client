#Requires -Version 5.1
param([string]$OutputDirectory = (Join-Path $PSScriptRoot 'bin'), [string]$ReleaseManifest)
$ErrorActionPreference = 'Stop'
$compiler = Join-Path ([Runtime.InteropServices.RuntimeEnvironment]::GetRuntimeDirectory()) 'csc.exe'
if (!(Test-Path $compiler)) {
    $compiler = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
}
$output = $OutputDirectory
[IO.Directory]::CreateDirectory($output) | Out-Null
$app = Join-Path $output 'Wyvern Telemetry.exe'
$releaseArguments = @()
if ($ReleaseManifest) {
    $manifest = (Resolve-Path -LiteralPath $ReleaseManifest).Path
    $releaseArguments = @('/define:WYVERN_RELEASE',"/resource:$manifest,WyvernReleaseManifest")
}
& $compiler @releaseArguments /nologo /target:winexe "/win32icon:$(Join-Path $PSScriptRoot 'wyvern.ico')" "/win32manifest:$(Join-Path $PSScriptRoot 'PilotApp.manifest')" /optimize+ "/out:$app" "/resource:$(Join-Path $PSScriptRoot 'wyvern-mark.png'),WyvernMark" "/resource:$(Join-Path $PSScriptRoot 'wyvern.ico'),WyvernCrest" (Join-Path $PSScriptRoot 'TaskbarIdentity.cs') /reference:System.Windows.Forms.dll /reference:System.Drawing.dll /reference:System.Web.Extensions.dll /reference:System.Security.dll /reference:System.Net.Http.dll (Join-Path $PSScriptRoot 'ReleaseUpdates.cs') (Join-Path $PSScriptRoot 'PilotApp.cs') (Join-Path $PSScriptRoot 'CockpitDisplay.cs') (Join-Path $PSScriptRoot 'GameFeedStatus.cs') (Join-Path $PSScriptRoot 'ReleaseVersion.cs') (Join-Path $PSScriptRoot 'ReleaseIntegrity.cs')
if ($LASTEXITCODE) { throw 'Windows client compilation failed.' }
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'PilotApp.config') -Destination "$app.config" -Force
Write-Output $app

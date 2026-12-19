#Requires -Version 5.1
param([string]$Directory = "$PSScriptRoot\bin\unsigned-preview")
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms,System.IO.Compression,System.IO.Compression.FileSystem
$setup = (Resolve-Path -LiteralPath "$Directory\Wyvern-Telemetry-Setup.exe").Path
$zip = (Resolve-Path -LiteralPath "$Directory\Wyvern-Telemetry-Windows-x64.zip").Path
foreach ($file in @($setup,$zip)) {
    $line=(Get-FileHash -LiteralPath $file).Hash + '  ' + (Split-Path $file -Leaf)
    if ((Get-Content -LiteralPath "$Directory\SHA256SUMS.txt") -notcontains $line) {throw 'Checksum mismatch'}
}
$wizard=[Reflection.Assembly]::Load([IO.File]::ReadAllBytes($setup))
$payload=$wizard.GetManifestResourceStream('WyvernPackage')
try {
    if ((Get-FileHash -InputStream $payload).Hash -ne (Get-FileHash -LiteralPath $zip).Hash) {throw 'Embedded ZIP mismatch'}
} finally { $payload.Dispose() }
$type=$wizard.GetType('TelemetrySetup',$true)
$install=$type.GetMethod('Install',[Reflection.BindingFlags]'NonPublic,Static')
$remove=$type.GetMethod('RemoveFiles',[Reflection.BindingFlags]'NonPublic,Static')
$id='wyvern-setup-test-'+[guid]::NewGuid().ToString('N')
$root=Join-Path ([IO.Path]::GetTempPath()) $id
$releases=Join-Path $root 'Telemetry\Releases'
$programs=Join-Path $root 'Programs'
$paths=[object[]]@($releases.PSObject.BaseObject,$programs.PSObject.BaseObject)
try {
    $app=$install.Invoke($null,$paths)
    $dest=Split-Path $app
    $shortcut=Join-Path $programs 'Wyvern Telemetry.lnk'
    if (!(Test-Path -LiteralPath $shortcut) -or $install.Invoke($null,$paths) -ne $app) {throw 'Reinstall failed'}
    $shell=New-Object -ComObject Shell.Application
    $item=$shell.NameSpace([string]$programs).ParseName('Wyvern Telemetry.lnk')
    if ($item.ExtendedProperty('System.AppUserModel.ID') -cne 'Wyvern.Telemetry.Client') {throw 'Taskbar identity missing from shortcut'}
    $link=(New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
    if ($link.TargetPath -ne $app -or $link.IconLocation -replace ',\s*0$','' -ne $app) {throw 'Incorrect taskbar icon path'}
    $client=[Reflection.Assembly]::Load([IO.File]::ReadAllBytes($app))
    $manifest=$client.GetManifestResourceStream('WyvernReleaseManifest')
    $client.GetType('ReleaseIntegrity').GetMethod('Verify',[Reflection.BindingFlags]'Static,NonPublic').Invoke($null,@($dest.PSObject.BaseObject,$manifest.PSObject.BaseObject))
    if (Test-Path "$dest\windows\bin\legacy-route.signed") { throw 'Unexpected local route' }
    & "$dest\windows\Client-Token.ps1" -Action Preview -RequireBundledRuntime
    if (!$?) {throw 'Offline preview failed'}
    [IO.File]::AppendAllText("$dest\preview\game.mjs",'// repair test')
    $repair=$install.Invoke($null,$paths)
    if ($repair -eq $app) { throw 'Modified release reused' }
    $keep=New-Item -ItemType Directory -Path "$releases\unrelated"
    $remove.Invoke($null,$paths)
    if ((Test-Path $app) -or (Test-Path $repair) -or (Test-Path $shortcut) -or !(Test-Path $keep.FullName)) {throw 'Removal failed'}
    'Package, installation, integrity, repair and removal checks passed.'
} finally {
    if ((Test-Path -LiteralPath $root) -and (Resolve-Path -LiteralPath $root).Path -eq [IO.Path]::GetFullPath($root) -and (Split-Path $root -Leaf) -eq $id) {
        Remove-Item -LiteralPath $root -Recurse -Force
    }
}

import {test} from 'node:test';
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';

test('Windows fields follow accepted deltas, clearing nulls and keeping zero and false', {skip:process.platform!=='win32'},()=>{
  const dir=mkdtempSync(join(tmpdir(),'telemetry-view-'));
  const check=String.raw`
$ErrorActionPreference='Stop'
& .\windows\Build-Pilot.ps1 -OutputDirectory $env:WYVERN_TEST_OUTPUT | Out-Null
$assembly=[Reflection.Assembly]::LoadFrom((Join-Path $env:WYVERN_TEST_OUTPUT 'Wyvern Telemetry.exe'))
$assembly.GetType('TaskbarIdentity').GetMethod('RegisterProcess',[Reflection.BindingFlags]'NonPublic,Static').Invoke($null,$null)
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class TaskbarCheck {
    [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr hwnd, int msg, IntPtr w, IntPtr l);
    [DllImport("shell32.dll")] public static extern int GetCurrentProcessExplicitAppUserModelID([MarshalAs(UnmanagedType.LPWStr)] out string id);
}
'@
$id=''
if ([TaskbarCheck]::GetCurrentProcessExplicitAppUserModelID([ref]$id) -ne 0 -or $id -cne 'Wyvern.Telemetry.Client') {throw 'Unexpected app identity'}
$window=[Activator]::CreateInstance($assembly.GetType('WyvernWindow'),$true)
try {
  foreach ($size in 0,1) {
    $icon=[TaskbarCheck]::SendMessage($window.Handle,0x7f,[IntPtr]$size,[IntPtr]::Zero)
    if ($icon -eq [IntPtr]::Zero) { throw 'Missing small or large window icon' }
    $bitmap=[Drawing.Icon]::FromHandle($icon).ToBitmap()
    try {
      $red=0
      for($x=0;$x -lt $bitmap.Width;$x++){for($y=0;$y -lt $bitmap.Height;$y++){
        $pixel=$bitmap.GetPixel($x,$y)
        if ($pixel.A -gt 100 -and $pixel.R -gt ($pixel.G+60)) { $red++ }
      }}
      if ($red -lt 0.1*$bitmap.Width*$bitmap.Height) {throw 'Expected Wyvern crest'}
    } finally { $bitmap.Dispose() }
  }
} finally { $window.Dispose() }
$method=$assembly.GetType('PilotApp').GetMethod('PersonalPage',[Reflection.BindingFlags]'Static,NonPublic')
if ($method.Invoke($null,@('Website https://account.example.test')).AbsoluteUri -cne 'https://account.example.test/personal') {throw 'Wrong personal link'}
if ($method.Invoke($null,@('Website https://account.example.test/?token=fixture'))) {throw 'Unexpected URL parameters'}
$updates=$assembly.GetType('ReleaseUpdates')
$latest=$updates.GetMethod('Latest',[Reflection.BindingFlags]'Static,NonPublic')
function New-ReleaseFixture($tag) {
  @{tag_name=$tag;draft=$false;assets=@(@{name='Wyvern-Telemetry-Setup.exe';state='uploaded';browser_download_url="https://github.com/eggmastadev/wyvern-telemetry-client/releases/download/$tag/Wyvern-Telemetry-Setup.exe"})}
}
$draft=New-ReleaseFixture 'v1.0.0'
$draft.draft=$true
$other=New-ReleaseFixture 'v2.0.0'
$other.assets[0].browser_download_url='https://example.test/untrusted.exe'
$pending=New-ReleaseFixture 'v3.0.0'
$pending.assets[0].state='new'
$preview=New-ReleaseFixture 'v0.2.10'
$preview.prerelease=$true
$releases=@($draft,$other,$pending,$preview,(New-ReleaseFixture 'v0.2.9'),(New-ReleaseFixture 'v1.2.3.4'),(New-ReleaseFixture 'v2.0.0?bad'))
$json=ConvertTo-Json -InputObject $releases -Depth 6 -Compress
if ($latest.Invoke($null,@($json.PSObject.BaseObject)) -ne [version]'0.2.10') {throw 'Wrong update selected'}
$failed=$false
try { $latest.Invoke($null,@('[]')) } catch { $failed=$true }
if (!$failed) {throw 'Empty update feed reported success'}
$grid=[Activator]::CreateInstance($assembly.GetType('CockpitDisplay+Fields'))
Add-Type -AssemblyName System.Web.Extensions
$serializer=New-Object System.Web.Script.Serialization.JavaScriptSerializer
$sender=Get-Content .\windows\Client-Token.ps1 -Raw
$start=$sender.IndexOf('# Reconstruct the accepted snapshot')
$end=$sender.IndexOf('if ($logDeath) { $cursor.LocalDeathPending',$start)
if($start -lt $sender.IndexOf('Unexpected cockpit receipt.') -or $end -le $start){throw 'Missing receipt processing'}
$merge=[scriptblock]::Create($sender.Substring($start,$end-$start))
$DesktopParentId=1
$lastReading=$null
$loss=$null
$killCredits=0
try {
  $payload='{"schema_version":2,"sequence":1,"source_state":"available","location_label":"Area","player_health_pct":98,"coupled_active":true,"shield_faces_pct":[50,100]}'
  . $merge | Out-Null
  $payload='{"sequence":2,"location_label":null,"coupled_active":false,"shield_faces_pct":[0,50]}'
  $vehicleCredits=1
  $killCredits=1
  . $merge | Out-Null
  $data=$serializer.DeserializeObject($preview)
  $grid.UpdateFrame($data)
  $labels=@($grid.Rows | ForEach-Object { $_.Cells[0].Value })
  $values=@($grid.Rows | ForEach-Object { $_.Cells[1].Value })
  if ($labels -contains 'Location' -or $labels -contains 'Sequence' -or $values -contains 'Unavailable') {throw 'Empty or internal row shown'}
  if ($labels -notcontains 'Player-owned ships destroyed' -or $labels -notcontains 'Credited kills' -or $values -notcontains '98%' -or $values -notcontains 'No' -or !($values -match 'Front 0%')) {throw 'Missing event or accepted value'}
  $payload='{"sequence":3,"player_health_pct":0}'
  $vehicleCredits=0
  $killCredits=0
  . $merge | Out-Null
  $grid.UpdateFrame($serializer.DeserializeObject($preview))
  $labels=@($grid.Rows | ForEach-Object { $_.Cells[0].Value })
  $values=@($grid.Rows | ForEach-Object { $_.Cells[1].Value })
  if ($labels -contains 'Player-owned ships destroyed' -or $labels -contains 'Credited kills' -or $values -notcontains '0%') {throw 'Old event retained or zero dropped'}
} finally { $grid.Dispose() }
`;
  try {
    const result=spawnSync('powershell.exe',['-NoProfile','-NonInteractive','-Command',check],{
      cwd:fileURLToPath(new URL('..',import.meta.url)),env:{...process.env,WYVERN_TEST_OUTPUT:dir},encoding:'utf8'});
    assert.equal(result.status,0,result.stderr);
  } finally {rmSync(dir,{recursive:true,force:true});}
});

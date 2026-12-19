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
$method=$assembly.GetType('PilotApp').GetMethod('PersonalPage',[Reflection.BindingFlags]'Static,NonPublic')
if ($method.Invoke($null,@('Website https://account.example.test')).AbsoluteUri -cne 'https://account.example.test/personal') {throw 'Wrong personal link'}
if ($method.Invoke($null,@('Website https://account.example.test/?token=fixture'))) {throw 'Unexpected URL parameters'}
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
  $killCredits=1
  . $merge | Out-Null
  $data=$serializer.DeserializeObject($preview)
  $grid.UpdateFrame($data)
  $labels=@($grid.Rows | ForEach-Object { $_.Cells[0].Value })
  $values=@($grid.Rows | ForEach-Object { $_.Cells[1].Value })
  if ($labels -contains 'Location' -or $labels -contains 'Sequence' -or $values -contains 'Unavailable') {throw 'Empty or internal row shown'}
  if ($labels -notcontains 'Credited kills' -or $values -notcontains '98%' -or $values -notcontains 'No' -or !($values -match 'Front 0%')) {throw 'Missing event or accepted value'}
  $payload='{"sequence":3,"player_health_pct":0}'
  $killCredits=0
  . $merge | Out-Null
  $grid.UpdateFrame($serializer.DeserializeObject($preview))
  $labels=@($grid.Rows | ForEach-Object { $_.Cells[0].Value })
  $values=@($grid.Rows | ForEach-Object { $_.Cells[1].Value })
  if ($labels -contains 'Credited kills' -or $values -notcontains '0%') {throw 'Old event retained or zero dropped'}
} finally { $grid.Dispose() }
`;
  try {
    const result=spawnSync('powershell.exe',['-NoProfile','-NonInteractive','-Command',check],{
      cwd:fileURLToPath(new URL('..',import.meta.url)),env:{...process.env,WYVERN_TEST_OUTPUT:dir},encoding:'utf8'});
    assert.equal(result.status,0,result.stderr);
  } finally {rmSync(dir,{recursive:true,force:true});}
});

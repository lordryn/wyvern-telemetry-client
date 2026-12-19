import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

test('Windows sender correlates fresh local-pilot loss records across reads', {
  skip: process.platform !== 'win32'
}, () => {
  const dir = mkdtempSync(join(tmpdir(), 'wyvern-log-test-'));
  const code = String.raw`
$ErrorActionPreference = 'Stop'
. $env:WYVERN_TEST_READER
$path = $env:WYVERN_TEST_LOG
$now = [datetime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ss.fffZ')
$notice = "<$now> [Notice]"
$control = "$notice <Vehicle Control Flow> CVehicleMovementBase::ClearDriver: Local client node [55] releasing control token for 'Ship_111' [111]"
$destroy = "$notice <Vehicle Destroyed> Vehicle 'Ship_111' [111] class 'Ship' (owner player [7], driver [0]) destroyed: reason [Collision] level [0] -> [2]"
$nose = "$notice <FatalCollision> Fatal Collision occured for vehicle Ship_111 [Part: geo_nose, Pos: private]"
[IO.File]::WriteAllLines($path,@($control,$destroy))
$c = New-ShipLossCursor $path
if (Read-ShipLoss $c) { throw 'Read pre-consent history' }
[IO.File]::AppendAllLines($path,[string[]]@($control,($destroy.Replace('111','222')),$nose))
if (Read-ShipLoss $c) { throw 'Attributed another ship' }
[IO.File]::AppendAllText($path,$destroy)
if (Read-ShipLoss $c) { throw 'Used an incomplete line' }
[IO.File]::AppendAllText($path,[Environment]::NewLine)
if ((Read-ShipLoss $c) -ne 'collision-nose') { throw 'Missed the local ship' }
if (Read-ShipLoss $c) { throw 'Replayed a loss' }
[IO.File]::WriteAllText($path,'')
if (Read-ShipLoss $c) { throw 'Emitted on truncation' }
[IO.File]::AppendAllLines($path,[string[]]@($destroy))
if (Read-ShipLoss $c) { throw 'Retained identity after reset' }

$login="$notice User Login Success - Handle[LocalPilot]"
$bind="$notice <Bind Change Layout Player> local entityId=12345678"
$kill="$notice <Actor Death> CActor::Kill: 'Target' [99999999] in zone 'Zone' killed by 'LocalPilot' [12345678] using 'Weapon'"
$ownDeath="$notice <Actor Death> CActor::Kill: 'LocalPilot' [12345678] in zone 'Zone' killed by 'OtherPilot' [55555555] using 'Weapon'"
$otherKill="$notice <Actor Death> CActor::Kill: 'RemoteTarget' [99999991] in zone 'Zone' killed by 'OtherPilot' [55555555] using 'Weapon'"
[IO.File]::WriteAllLines($path,@($login,$bind,$kill))
$c = New-ShipLossCursor $path
Enable-KillCredit $c
if (!$c.KillEnabled -or $c.KillLocalId -ne '12345678') { throw 'Could not seed local actor identity' }
[void](Read-ShipLoss $c)
if ($c.KillCredits) { throw 'Counted a pre-consent kill' }
[IO.File]::AppendAllLines($path,[string[]]@($ownDeath,$otherKill))
[IO.File]::AppendAllText($path,$kill)
[void](Read-ShipLoss $c)
if ($c.KillCredits) { throw 'Counted a remote kill, own death or incomplete record' }
if (!$c.LocalDeathPending -or !$c.LocalDeathAt) { throw 'Missed the explicit local death record' }
$c.LocalDeathPending=$false
[IO.File]::AppendAllText($path,[Environment]::NewLine)
[IO.File]::AppendAllLines($path,[string[]]@($ownDeath))
[IO.File]::AppendAllLines($path,[string[]]@($kill))
[void](Read-ShipLoss $c)
if ($c.KillCredits -ne 1) { throw 'Local credited kill was missed or replayed' }
if ($c.LocalDeathPending) { throw 'Replayed the local death record' }
$vehicle="$notice <Vehicle Destroyed> Vehicle 'Ship_111' [111] class 'ANVL_Arrow' (owner player [87654321], driver [0]) destroyed: reason [Combat] level [0] -> [2] flags [123] killer 'Pilot' [12345678] authority [0] [Team_CGP4][Vehicle]"
$other=$vehicle.Replace('111','222').Replace('ANVL_Arrow','RSI_Perseus')
[IO.File]::AppendAllLines($path,[string[]]@($vehicle,$vehicle,$other.Replace('Combat','Collision'),
    $other.Replace('12345678','56781234'),$other.Replace('driver [0]','driver [12345678]'),
    $other.Replace('player [87654321]','player [12345678]'),$other.Replace('player [87654321]','player [0]'),$other.Replace('owner player','owner npc'),$other.Replace('-> [2]','-> [1]'),
    $other.Replace($now,[datetime]::UtcNow.AddMinutes(-1).ToString('yyyy-MM-ddTHH:mm:ss.fffZ'))))
[void](Read-ShipLoss $c)
if ($c.TargetClass -cne 'ANVL_Arrow') { throw 'Wrong local target class' }
if ($c.VehicleCredits -ne 1 -or $c.KillCredits -ne 1) { throw 'Incorrect vehicle credit' }
[IO.File]::AppendAllLines($path,[string[]]@($vehicle,$other.Replace('Combat','SelfDestruct')))
[void](Read-ShipLoss $c)
if ($c.TargetClass -cne 'RSI_Perseus') { throw 'Second class not captured' }
if ($c.VehicleCredits -ne 2 -or $c.LocalDeathPending) { throw 'Wrong repeated vehicle credit' }
[IO.File]::WriteAllText($path,'')
[void](Read-ShipLoss $c)
[IO.File]::AppendAllLines($path,[string[]]@($kill))
[void](Read-ShipLoss $c)
if ($c.KillCredits -ne 1) { throw 'Credited a kill after the old game log was replaced' }

$time=[datetime]::UtcNow
$stamp=$time.AddSeconds(-2).ToString('yyyy-MM-ddTHH:mm:ss.fffZ')
$init="<$stamp> [Notice] <Initializing Game Telemetry> Initializing game telemetry component of local player [Team_GameServices][Haptic]"
$down=@{source_state='available'; player_health_pct=0; actor_status='downed'}
$healthy=@{source_state='available'; player_health_pct=100; actor_status=$null}
$reading=$healthy.Clone()
Update-LocalRespawn $c $down $time.AddSeconds(-15)
Update-LocalRespawn $c $reading $time.AddSeconds(-10)
if ($reading.actor_status) { throw 'Treated an ordinary revival as a death' }
[IO.File]::AppendAllLines($path,[string[]]@($init))
[void](Read-ShipLoss $c)
Update-LocalRespawn $c $reading $time
if ($reading.actor_status) { throw 'Inferred death from actor initialization alone' }
Update-LocalRespawn $c $down $time.AddSeconds(-5)
Update-LocalRespawn $c $reading $time
if ($reading.actor_status -ne 'dead') { throw 'Missed a respawn after downed with no gRPC death event' }
$reading=$healthy.Clone()
Update-LocalRespawn $c $reading $time
if ($reading.actor_status) { throw 'Replayed the inferred death' }
Update-LocalRespawn $c $down $time.AddSeconds(-1)
Update-LocalRespawn $c $reading $time
if ($reading.actor_status) { throw 'Used an initialization from before the latest down' }
Update-LocalRespawn $c $down $time.AddSeconds(-5)
Update-LocalRespawn $c (@{source_state='available'; player_health_pct=0; actor_status='dead'}) $time.AddSeconds(-4)
Update-LocalRespawn $c $reading $time
if ($reading.actor_status) { throw 'Replayed an explicit death after respawn' }

$deathStamp=[datetime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ss.fffZ')
$arena="<$deathStamp> [Notice] <[EASpawn] ScheduleRespawn> [EASpawn][EASpawn::CRespawnScheduler::ScheduleRespawn] player:LocalPilot id:12345678 reason:OnPlayerDeath scheduleSpawnType:SignalRespawn [Team_CGP5][EA]"
[IO.File]::WriteAllLines($path,@($login,$bind))
$c=New-ShipLossCursor $path
Enable-KillCredit $c
$join=$arena.Replace('OnPlayerDeath','ProcessSpawning')
$remote=$arena.Replace('player:LocalPilot','player:OtherPilot')
[IO.File]::AppendAllLines($path,[string[]]@($join,$remote))
[void](Read-ShipLoss $c)
if ($c.LocalDeathPending -or $c.KillCredits) { throw 'Misattributed Arena Commander initial spawn or remote death' }
[IO.File]::AppendAllLines($path,[string[]]@($arena))
[void](Read-ShipLoss $c)
if (!$c.LocalDeathPending -or !$c.LocalDeathAt -or $c.KillCredits) { throw 'Missed Arena Commander local death scheduling' }
$c.LocalDeathPending=$false
[IO.File]::AppendAllLines($path,[string[]]@($arena))
[void](Read-ShipLoss $c)
if ($c.LocalDeathPending) { throw 'Replayed Arena Commander local death scheduling' }
$secondArena=$arena.Replace($deathStamp,[datetime]::UtcNow.AddSeconds(1).ToString('yyyy-MM-ddTHH:mm:ss.fffZ'))
[IO.File]::AppendAllLines($path,[string[]]@($secondArena))
[void](Read-ShipLoss $c)
if (!$c.LocalDeathPending -or $c.KillCredits) { throw 'Missed a consecutive Arena Commander death' }
$c.LocalDeathPending=$false
$c.LocalDeathAt=[datetime]::UtcNow.AddSeconds(-90)
if (!(Test-LocalDeath $c $down)) { throw 'Forgot confirmed death during a long respawn' }
if (!(Test-LocalDeath $c @{source_state='available';player_health_pct=$null})) { throw 'Forgot confirmed death when health disappeared' }
if ((Test-LocalDeath $c $healthy) -or (Test-LocalDeath $c $down)) { throw 'Carried confirmed death into the next life' }

`;
  try {
    const result = spawnSync('powershell.exe', ['-NoProfile','-NonInteractive','-Command',code], {
      encoding: 'utf8',
      env: {...process.env, WYVERN_TEST_LOG: join(dir,'Game.log'),
        WYVERN_TEST_READER: fileURLToPath(new URL('../windows/ShipLoss.ps1',import.meta.url))}
    });
    assert.equal(result.status,0,result.stderr);
  } finally {
    rmSync(dir,{recursive:true,force:true});
  }
});

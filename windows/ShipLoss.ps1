# Only complete records appended during this sharing run can produce a notification.
function Get-ShipLossLogPath {
    $games = @(Get-Process -Name StarCitizen -ErrorAction SilentlyContinue)
    if ($games.Count -ne 1) { return }
    $game = $games[0]
    if ($game.Path) {
        $gameRoot = Split-Path (Split-Path $game.Path)
        return (Join-Path $gameRoot 'Game.log')
    }
    try { $started = $game.StartTime.ToUniversalTime() } catch { return }
    $root = Join-Path $env:ProgramFiles 'Roberts Space Industries\StarCitizen'
    $logs = @('LIVE','PTU','EPTU','HOTFIX' | ForEach-Object {
        Get-Item -LiteralPath (Join-Path $root "$_\Game.log") -ErrorAction SilentlyContinue
    } | Where-Object { $_.LastWriteTimeUtc -ge $started })
    if ($logs.Count -eq 1) { return $logs[0].FullName }
}

function New-ShipLossCursor([string]$Path) {
    $file = if ($Path) { Get-Item -LiteralPath $Path -ErrorAction SilentlyContinue }
    return @{ Path=$Path; Offset=[long]$file.Length; Created=$file.CreationTimeUtc; Records=@();
        KillEnabled=$false; KillCredits=0; VehicleCredits=0; TargetClass=$null; KillSeen=@{}; KillLocalId=''; KillLocalHandle='';
        LocalDeathAt=$null; LocalDeathPending=$false; LocalDownAt=$null; ActorInitializedAt=$null }
}

function Update-KillIdentity($cursor, [string]$line) {
    if ($line -cmatch '^<[^>]+> \[Notice\] <Bind Change Layout Player>[^\r\n]{0,160}\bentityId=(\d{8,})\b') {
        $cursor.KillLocalId=$Matches[1]
    } elseif ($line -cmatch '^<[^>]+> \[Notice\] [^\r\n]{0,160}User Login Success - Handle\[([^\]\r\n]{1,96})\]') {
        $cursor.KillLocalHandle=$Matches[1]
    }
}

function Enable-KillCredit($cursor) {
    if (!$cursor.Created) { return }
    $stream=$null
    try {
        $stream=[IO.File]::Open($cursor.Path,'Open','Read',([IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete))
        $bytes=New-Object byte[] ([int][Math]::Min(262144,$stream.Length))
        $count=$stream.Read($bytes,0,$bytes.Length)
        if (!$count) { return }
        $last=[Array]::LastIndexOf($bytes,[byte]10,$count-1)
        if ($last -lt 0) { return }
        $header=[Text.Encoding]::UTF8.GetString($bytes,0,$last+1)
        foreach($line in ($header -split '\r?\n')) { Update-KillIdentity $cursor $line }
        $cursor.KillEnabled=$true
    } catch [System.IO.IOException] { return }
      catch [System.UnauthorizedAccessException] { return }
    finally { if ($stream) { $stream.Dispose() } }
}

function Read-KillCreditsFromLines($cursor, [string[]]$lines, [datetime]$now) {
    foreach($key in @($cursor.KillSeen.Keys)) {
        if($cursor.KillSeen[$key] -lt $now.AddSeconds(-20)) { $cursor.KillSeen.Remove($key) }
    }
    foreach($line in $lines) {
        Update-KillIdentity $cursor $line
        # Vehicle destruction is separate from an actor death. Never infer a player kill.
        if ($line -cmatch "^<(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d{1,7})?Z)> \[Notice\] <Vehicle Destroyed> Vehicle '[^'\r\n]{1,240}' \[([1-9]\d*)\] class '(?<model>[^'\r\n]{1,128})' \(owner player \[([1-9]\d{7,19})\], driver \[(\d+)\]\) destroyed: reason \[(?:Combat|SelfDestruct)\] level \[[01]\] -> \[2\] flags \[\d+\] killer '[^'\r\n]{1,160}' \[(\d+)\] authority \[\d+\]") {
            $stamp=$Matches[1]; $shipId=$Matches[2]; $model=$Matches.model
            if (!$cursor.KillLocalId -or $Matches[5] -ne $cursor.KillLocalId -or
                $Matches[3] -eq $cursor.KillLocalId -or $Matches[4] -eq $cursor.KillLocalId) { continue }
            $eventKey='vehicle:'+$shipId
            if ($cursor.KillSeen.ContainsKey($eventKey) -or $cursor.KillSeen.Count -ge 256) { continue }
            $time=[datetime]::MinValue
            if (![datetime]::TryParseExact($stamp,'yyyy-MM-ddTHH:mm:ss.FFFFFFFZ',[cultureinfo]::InvariantCulture,[Globalization.DateTimeStyles]::AdjustToUniversal,[ref]$time)) { continue }
            if ($time -lt $now.AddSeconds(-20) -or $time -gt $now.AddSeconds(2)) { continue }
            $cursor.KillSeen[$eventKey]=$time
            # Keep only the latest credited class for the local UI. Never use instance or owner names.
            $cursor.TargetClass=if ($model -cmatch '\A[A-Za-z][A-Za-z0-9_]{0,79}\z' -and $model -cnotmatch '_[0-9]{8,}$') { $model } else { '' }
            $cursor.VehicleCredits++
            continue
        }
        $arenaDeath = $line -cmatch '^<(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d{1,7})?Z)> \[Notice\] <\[EASpawn\] ScheduleRespawn> \[EASpawn\]\[EASpawn::CRespawnScheduler::ScheduleRespawn\] player:([^\s]{1,128}) id:(\d+) reason:OnPlayerDeath scheduleSpawnType:[A-Za-z][A-Za-z0-9_]* \[Team_CGP5\]\[EA\]$'
        if ($arenaDeath) {
            $stamp=$Matches[1]; $victim=$Matches[2]; $victimId=$Matches[3]
            $killer=$null; $killerId=$null
        } elseif ($line -cmatch "^<(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d{1,7})?Z)> \[Notice\] <Actor Death>\s+CActor::Kill:\s*'([^'\r\n]{1,128})'\s*\[(\d+)\]\s*in zone\s+'[^'\r\n]{1,240}'\s+killed by\s+'([^'\r\n]{1,128})'\s*\[(\d+)\]\s+using\s*'[^'\r\n]*'") {
            $stamp=$Matches[1]; $victim=$Matches[2]; $victimId=$Matches[3]; $killer=$Matches[4]; $killerId=$Matches[5]
        } else { continue }
        $time=[datetime]::MinValue
        $formats=[string[]]@('yyyy-MM-ddTHH:mm:ss.FFFFFFFZ','yyyy-MM-ddTHH:mm:ssZ')
        if (![datetime]::TryParseExact($stamp,$formats,[cultureinfo]::InvariantCulture,[Globalization.DateTimeStyles]::AdjustToUniversal,[ref]$time)) { continue }
        if ($time -lt $now.AddSeconds(-20) -or $time -gt $now.AddSeconds(2)) { continue }
        $localId=$cursor.KillLocalId
        $localName=$cursor.KillLocalHandle
        $localVictim=($localId -and $victimId -eq $localId) -or ($localName -and $victim -ieq $localName)
        if ($arenaDeath -and $localName) { $localVictim=$victim -ieq $localName }
        $localKiller=!$arenaDeath -and (($localId -and $killerId -eq $localId) -or ($localName -and $killer -ieq $localName))
        if (!$localVictim -and !$localKiller) { continue }
        $eventKey=$time.Ticks.ToString([cultureinfo]::InvariantCulture)+':'+$victimId
        if ($cursor.KillSeen.ContainsKey($eventKey) -or $cursor.KillSeen.Count -ge 256) { continue }
        $cursor.KillSeen[$eventKey]=$time
        if ($localVictim) {
            $cursor.LocalDeathAt=$time
            $cursor.LocalDeathPending=$true
        } elseif ($victimId -ne $killerId) {
            $cursor.KillCredits++
        }
    }
}

function Read-LocalActorInitialization($cursor, [string[]]$lines, [datetime]$now) {
    foreach ($line in $lines) {
        if ($line -cnotmatch '^<(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z)> \[Notice\] <Initializing Game Telemetry> Initializing game telemetry component of local player \[Team_GameServices\]\[Haptic\]$') { continue }
        $time=[datetime]::MinValue
        if (![datetime]::TryParseExact($Matches[1],'yyyy-MM-ddTHH:mm:ss.fffZ',[cultureinfo]::InvariantCulture,[Globalization.DateTimeStyles]::AdjustToUniversal,[ref]$time)) { continue }
        if ($time -lt $now.AddSeconds(-20) -or $time -gt $now.AddSeconds(2)) { continue }
        if (!$cursor.ActorInitializedAt -or $time -gt $cursor.ActorInitializedAt) { $cursor.ActorInitializedAt=$time }
    }
}

function Test-LocalDeath($cursor, $reading) {
    if ($reading.source_state -ne 'available') { return $false }
    if ($cursor.LocalDeathPending) { return $true }
    if ($reading.player_health_pct -gt 0) { $cursor.LocalDeathAt=$null }
    return $null -ne $cursor.LocalDeathAt
}

function Update-LocalRespawn($cursor, $reading, [datetime]$now) {
    if ($reading.source_state -ne 'available') { return }
    if ($reading.actor_status -eq 'dead') {
        $cursor.LocalDownAt=$null
    } elseif (($null -ne $reading.player_health_pct -and $reading.player_health_pct -eq 0) -or
        ($reading.actor_status -eq 'downed' -and $null -eq $reading.player_health_pct)) {
        if (!$cursor.LocalDownAt) { $cursor.LocalDownAt=$now }
    } elseif ($reading.player_health_pct -gt 0 -and $cursor.LocalDownAt) {
        # Some PTU respawns rebuild the local actor without a gRPC death or respawn event.
        if ($cursor.ActorInitializedAt -gt $cursor.LocalDownAt -and $cursor.ActorInitializedAt -ge $now.AddSeconds(-20)) {
            $reading.actor_status='dead'
        }
        $cursor.LocalDownAt=$null
    }
}

function Find-ShipLoss($cursor, [string[]]$lines, [datetime]$now) {
    $recent = @($cursor.Records | Where-Object { $_.Time -ge $now.AddSeconds(-20) })
    foreach ($line in $lines) {
        if ($line -cnotmatch '^<(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z)> \[Notice\] <(Vehicle Control Flow|Vehicle Destroyed|FatalCollision)> (.*)$') { continue }
        $stamp = $Matches[1]; $tag = $Matches[2]; $body = $Matches[3]
        $time = [datetime]::MinValue
        if (![datetime]::TryParseExact($stamp,'yyyy-MM-ddTHH:mm:ss.fffZ',[cultureinfo]::InvariantCulture,[Globalization.DateTimeStyles]::AdjustToUniversal,[ref]$time)) { continue }
        if ($time -lt $now.AddSeconds(-20) -or $time -gt $now.AddSeconds(2)) { continue }
        $kind = ''
        switch ($tag) {
            'Vehicle Control Flow' {
                if ($body -cnotmatch "^CVehicleMovementBase::ClearDriver: Local client node \[\d+\] releasing control token for '[A-Za-z0-9_]+_(\d+)'\s+\[\1\]") { continue }
                $vehicle = $Matches[1]; $kind = 'released'
            }
            'Vehicle Destroyed' {
                if ($body -cnotmatch "^Vehicle '[A-Za-z0-9_]+_(\d+)' \[\1\] class '[A-Za-z0-9_]+' .*? destroyed: reason \[([A-Za-z0-9_]+)\] level \[[01]\] -> \[2\]") { continue }
                $vehicle = $Matches[1]
                $kind = switch -CaseSensitive ($Matches[2]) { 'Collision' {'collision'} 'SelfDestruct' {'self-destruct'} default {'destroyed'} }
            }
            'FatalCollision' {
                if ($body -cnotmatch '^Fatal Collision occur+ed for vehicle [A-Za-z0-9_]+_(\d+) \[Part: geo_nose,') { continue }
                $vehicle = $Matches[1]; $kind = 'nose'
            }
        }
        if ($kind) { $recent += @{Time=$time; Vehicle=$vehicle; Kind=$kind} }
    }
    $cursor.Records = @($recent | Select-Object -Last 96)
    foreach ($loss in $cursor.Records) {
        if ($loss.Kind -notin @('destroyed','collision','self-destruct')) { continue }
        $sameShip = @($cursor.Records | Where-Object { $_.Vehicle -eq $loss.Vehicle -and [Math]::Abs(($_.Time-$loss.Time).TotalMilliseconds) -le 1000 })
        if (!($sameShip | Where-Object { $_.Kind -eq 'released' })) { continue }
        $cursor.Records = @($cursor.Records | Where-Object { $_.Vehicle -ne $loss.Vehicle })
        if ($loss.Kind -eq 'collision' -and ($sameShip | Where-Object { $_.Kind -eq 'nose' })) { return 'collision-nose' }
        return $loss.Kind
    }
}

function Read-ShipLoss($cursor) {
    if (!$cursor.Path) { return }
    $stream = $null
    try {
        $file = Get-Item -LiteralPath $cursor.Path -ErrorAction Stop
        $stream = [IO.File]::Open($file.FullName,'Open','Read',([IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete))
        $end = $stream.Length
        if ($file.CreationTimeUtc -ne $cursor.Created -or $end -lt $cursor.Offset -or $end-$cursor.Offset -gt 1048576) {
            if ($file.CreationTimeUtc -ne $cursor.Created -or $end -lt $cursor.Offset) {
                $cursor.KillEnabled=$false
                $cursor.LocalDeathPending=$false; $cursor.LocalDeathAt=$null
                $cursor.LocalDownAt=$null; $cursor.ActorInitializedAt=$null
                $cursor.KillLocalHandle=''; $cursor.KillLocalId=''; $cursor.KillSeen.Clear()
            }
            $cursor.Offset = $end; $cursor.Created = $file.CreationTimeUtc; $cursor.Records = @()
            return
        }
        $count = [int]($end-$cursor.Offset)
        if (!$count) { return }
        $stream.Position = $cursor.Offset
        $bytes = New-Object byte[] $count
        $count = $stream.Read($bytes,0,$count)
        if (!$count) { return }
        $last = [Array]::LastIndexOf($bytes,[byte]10,$count-1)
        if ($last -lt 0) { return }
        $cursor.Offset += $last+1
        $lines = [Text.Encoding]::UTF8.GetString($bytes,0,$last+1) -split '\r?\n'
        $now=[datetime]::UtcNow
        if ($cursor.KillEnabled) { Read-KillCreditsFromLines $cursor $lines $now }
        Read-LocalActorInitialization $cursor $lines $now
        return Find-ShipLoss $cursor $lines $now
    } catch [System.IO.IOException] { return }
      catch [System.UnauthorizedAccessException] { return }
      catch [System.Management.Automation.ItemNotFoundException] { return }
    finally { if ($stream) { $stream.Dispose() } }
}

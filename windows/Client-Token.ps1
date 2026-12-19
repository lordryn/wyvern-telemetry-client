#Requires -Version 5.1
[CmdletBinding()]
param([ValidateSet('Connect','Check','Forget','Preview','Start','ShareCockpit','StreamCockpit','Stop')][string]$Action = 'Connect',
      [int]$DesktopParentId, [guid]$DesktopSession, [switch]$IncludeShieldFaces, [switch]$IncludeKillCredit, [switch]$RequireBundledRuntime)
$ErrorActionPreference = 'Stop'
$payload = '{"schema_version":1,"sequence":42,"source_state":"available","player_health_pct":74,"ship_shield_pct":62,"ship_state":"in_flight"}'
$gameNode = Join-Path $PSScriptRoot '../runtime/node.exe'
if (!(Test-Path -LiteralPath $gameNode -PathType Leaf)) {
    if ($RequireBundledRuntime) { throw 'The release game reader is missing. Reinstall Wyvern Telemetry.' }
    $gameNode = 'node.exe'
}
$quantumFields = 'quantum_state','quantum_origin','quantum_destination','quantum_eta_seconds','quantum_remaining_m'
$desktopStop = $null
if ($DesktopParentId -and $Action -eq 'StreamCockpit') {
    $desktopParent = [Diagnostics.Process]::GetProcessById($DesktopParentId)
    $desktopStop = [Threading.EventWaitHandle]::OpenExisting("Local\WyvernCockpit-" + $DesktopSession)
}
function Test-DesktopStop {
    return ($desktopStop -and ($desktopParent.HasExited -or $desktopStop.WaitOne(0)))
}
function Show-SyntheticPreview($payload) {
    Write-Host 'Wyvern synthetic test | authorized dashboard viewers'
    Write-Host 'One simulated reading, visible in My Telemetry for 30 seconds. Stop clears the stored sample. No game is read.'
    Write-Host $payload
}

if ($Action -eq 'Preview') {
    Show-SyntheticPreview $payload
    Write-Output 'Offline preview only. Nothing was sent.'
    return
}

Add-Type -AssemblyName System.Net.Http
if (-not ('Wyvern.CredentialStore' -as [type])) {
Add-Type -TypeDefinition @"
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
namespace Wyvern {
  public static class CredentialStore {
    private const int Generic = 1;
    private const int LocalMachine = 2;
    private const string Target = "Wyvern.Telemetry.ClientToken";
    [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)]
    private struct Credential {
      public uint Flags, Type;
      public string TargetName, Comment;
      public System.Runtime.InteropServices.ComTypes.FILETIME LastWritten;
      public uint CredentialBlobSize;
      public IntPtr CredentialBlob;
      public uint Persist, AttributeCount;
      public IntPtr Attributes;
      public string TargetAlias, UserName;
    }
    [DllImport("advapi32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    private static extern bool CredWriteW(ref Credential c, uint flags);
    [DllImport("advapi32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    private static extern bool CredReadW(string name, uint type, uint flags, out IntPtr p);
    [DllImport("advapi32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    private static extern bool CredDeleteW(string name, uint type, uint flags);
    [DllImport("advapi32.dll")] private static extern void CredFree(IntPtr p);
    public static void Write(string value) {
      var c=new Credential {Type=Generic, TargetName=Target, UserName="Wyvern", Persist=LocalMachine,
        CredentialBlobSize=(uint)value.Length*2, CredentialBlob=Marshal.StringToCoTaskMemUni(value)};
      try { if (!CredWriteW(ref c,0)) throw new Win32Exception(); }
      finally { Marshal.ZeroFreeCoTaskMemUnicode(c.CredentialBlob); }
    }
    public static string Read() {
      IntPtr p;
      if(!CredReadW(Target,Generic,0,out p)) {
        if(Marshal.GetLastWin32Error()==1168) return null;
        throw new Win32Exception();
      }
      try {
        var c=(Credential)Marshal.PtrToStructure(p,typeof(Credential));
        return Marshal.PtrToStringUni(c.CredentialBlob,(int)c.CredentialBlobSize/2);
      } finally { CredFree(p); }
    }
    public static void Forget() {
      if(!CredDeleteW(Target,Generic,0) && Marshal.GetLastWin32Error()!=1168) throw new Win32Exception();
    }
  }
}
"@
}
. (Join-Path $PSScriptRoot 'ShipLoss.ps1')
function Invoke-SyntheticRequest($http, $operation, $run, $payload, $loss = $null, [int]$killCredits = 0, [int]$vehicleCredits = 0, [string]$targetClass = "") {
    $url = $script:intakeOrigin + '/api/telemetry/client/synthetic/' + $operation
    if ($operation -eq 'cockpit') { $url = $script:intakeOrigin + '/api/telemetry/client/cockpit/snapshot' }
    if ($operation -in @('stream','changes')) { $url = $script:intakeOrigin + '/api/telemetry/client/cockpit/stream' }
    $method = if ($operation -eq 'status') { [Net.Http.HttpMethod]::Get } else { [Net.Http.HttpMethod]::Post }
    $request = [Net.Http.HttpRequestMessage]::new($method,$url)
    try {
        if ($operation -in @('stream','changes')) { $request.Headers.Add('x-sharing-consent','cockpit-v2-continuous-command-owners') }
        if ($loss -and $operation -eq 'changes') { $request.Headers.Add('x-ship-loss',$loss) }
        if ($vehicleCredits -gt 0 -and $operation -eq 'changes') {
            if ($vehicleCredits -eq 1 -and $targetClass) { $request.Headers.Add('x-target-class',$targetClass) }
            $request.Headers.Add('x-vehicle-credits',$vehicleCredits.ToString([cultureinfo]::InvariantCulture))
        }
        if ($killCredits -gt 0 -and $operation -eq 'changes') {
            $request.Headers.Add('x-kill-credits',$killCredits.ToString([cultureinfo]::InvariantCulture))
        }
        if ($operation -eq 'changes') { $request.Headers.Add('x-cockpit-format','changes') }
        if ($operation -eq 'cockpit') { $request.Headers.Add('x-sharing-consent','cockpit-v2-command-owners') }
        if ($run) {
            $request.Headers.Add('x-synthetic-run', [string]$run.id)
            $request.Headers.Add('x-base-generation', [string]$run.base)
        }
        if ($payload) {
            $request.Content = [Net.Http.StringContent]::new($payload,[Text.Encoding]::UTF8,'application/json')
        }
        $result = $http.SendAsync($request).GetAwaiter().GetResult()
        try {
            if ([int]$result.StatusCode -eq 401) {
                $script:tokenRejected = $true
                throw 'Wyvern rejected this PC''s saved token. Run this script with -Action Connect and paste the current token from My Telemetry. If you no longer have it, rotate it first.'
            }
            if ([int]$result.StatusCode -ne 200) { throw ("Server returned HTTP " + [int]$result.StatusCode + " for " + $operation) }
            $json = $result.Content.ReadAsStringAsync().GetAwaiter().GetResult()
            if ($json -notmatch '^\s*\{[^{}\[\]]{1,512}\}\s*$') { throw 'Unexpected server response.' }
            $body = ConvertFrom-Json -InputObject $json
            if ($operation -eq 'status') {
                $body | Add-Member -NotePropertyName shard_supported -NotePropertyValue ($result.Headers.Contains('X-Wyvern-Shard'))
                $body | Add-Member -NotePropertyName quantum_supported -NotePropertyValue ($result.Headers.Contains('X-Wyvern-Quantum'))
                $body | Add-Member -NotePropertyName location_detail_supported -NotePropertyValue ($result.Headers.Contains('X-Wyvern-Location-Detail'))
                $body | Add-Member -NotePropertyName shield_faces_supported -NotePropertyValue ($IncludeShieldFaces -and $result.Headers.Contains('X-Wyvern-Shield-Faces'))
                $body | Add-Member -NotePropertyName target_class_supported -NotePropertyValue ($IncludeKillCredit -and $result.Headers.Contains('X-Wyvern-Target-Class'))
                $body | Add-Member -NotePropertyName vehicle_credit_supported -NotePropertyValue ($IncludeKillCredit -and $result.Headers.Contains('X-Wyvern-Vehicle-Credit'))
                $body | Add-Member -NotePropertyName kill_credit_supported -NotePropertyValue ($IncludeKillCredit -and $result.Headers.Contains('X-Wyvern-Kill-Credit'))
            }
            return $body
        } finally { $result.Dispose() }
    } finally { $request.Dispose() }
}

function Invoke-SharingTest($http, $credential, $mode, $payload) {
    if ($mode -in @('ShareCockpit','StreamCockpit')) {
        if ($desktopStop) {
            $gamePassphrase = [Console]::ReadLine()
        } else {
            $inputPhrase = Read-Host 'Star Citizen 5.0 game telemetry passphrase' -AsSecureString
            $ptr = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($inputPhrase)
            try { $gamePassphrase = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($ptr) }
            finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($ptr); $inputPhrase.Dispose() }
        }
        if (!$gamePassphrase -or $gamePassphrase -cnotmatch '\A[ -~]{1,128}\z' -or $gamePassphrase.Trim() -cne $gamePassphrase) {
            $script:gamePassphraseRejected = $true
            throw 'A game telemetry passphrase is required.'
        }
        $previewScript = Join-Path $PSScriptRoot '../preview/game.mjs'
        $payload = $gamePassphrase | & $gameNode $previewScript --passphrase-stdin --cockpit
        if ($payload -eq '!game-passphrase') {
            $script:gamePassphraseRejected = $true
            throw 'Game telemetry passphrase declined.'
        }
        if ($LASTEXITCODE -ne 0 -or !$payload) { throw 'Could not prepare the cockpit snapshot.' }
        if ($mode -eq 'StreamCockpit') {
            Write-Host 'Authorized dashboard viewers can see your readings. Changes are sent every three seconds, with a heartbeat when idle. Local Game.log can report ship destruction, cause and nose impact. Ctrl+C or Stop sharing on My Telemetry ends the run. Latest reading expires after 30 seconds.'
            Write-Host $payload
            $confirmation = if ($desktopStop) { [Console]::ReadLine() } else { Read-Host 'Type STREAM COCKPIT to begin' }
            if ((Test-DesktopStop) -or $confirmation -cne 'STREAM COCKPIT') { Write-Output 'Canceled.'; return }
        } else {
        Write-Host 'One live cockpit snapshot. Authorized dashboard viewers can see it for 30 seconds. Stop clears the reading.'
        Write-Host $payload
        if ((Read-Host 'Type SHARE COCKPIT to share these fields once') -cne 'SHARE COCKPIT') { Write-Output 'Canceled.'; return }
        }
    }
    if ($mode -eq 'Start') {
        Show-SyntheticPreview $payload
        if ((Read-Host 'Type SHARE to send this sample') -cne 'SHARE') {
            Write-Output 'Canceled. No request was sent.'
            return
        }
    }
    $sha = [Security.Cryptography.SHA256]::Create()
    try { $tag = [BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::ASCII.GetBytes($credential))).Replace('-','') }
    finally { $sha.Dispose() }
    $directory = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Wyvern\Telemetry'
    $file = Join-Path $directory ("synthetic-" + $tag + ".json")
    $mutex = [Threading.Mutex]::new($false,("Local\WyvernSynthetic" + $tag))
    $held = $false
    try {
        try { $held = $mutex.WaitOne(15000) } catch [Threading.AbandonedMutexException] { $held = $true }
        if (!$held) { throw 'Another sharing command is running.' }
        if ([IO.File]::Exists($file)) {
            $previous = ConvertFrom-Json ([IO.File]::ReadAllText($file))
            try {
                $receipt = Invoke-SyntheticRequest $http 'stop' $previous $null
                if ($receipt.stopped -ne $true -or $receipt.run -ne $previous.id) { throw 'Unexpected Stop receipt.' }
                [IO.File]::Delete($file)
            } catch {
                throw ('Stopped on this PC. Service confirmation pending. Retry Stop with this token. ' + $_.Exception.Message)
            }
        }
        if ($mode -eq 'Stop') {
            Write-Output 'Sharing is off on this PC. No pending synthetic run remains for this token.'
            return
        }
        $state = Invoke-SyntheticRequest $http 'status' $null $null
        if ($state.generation -isnot [int] -and $state.generation -isnot [long]) { throw 'Unexpected generation.' }
        $run = @{ id=[guid]::NewGuid().ToString(); base=$state.generation }
        [IO.Directory]::CreateDirectory($directory) | Out-Null
        $temporary = Join-Path $directory ([guid]::NewGuid().ToString()+'.tmp')
        try {
            [IO.File]::WriteAllText($temporary,($run | ConvertTo-Json -Compress))
            [IO.File]::Move($temporary,$file)
        } finally { if ([IO.File]::Exists($temporary)) { [IO.File]::Delete($temporary) } }
        $expectedGeneration = $run.base + 1
        if ($mode -eq 'StreamCockpit') {
            $mutex.ReleaseMutex()
            $held = $false
            $cursor = New-ShipLossCursor (Get-ShipLossLogPath)
            $sequence = 1
            $lastReading = $null
            $sinceUpload = [Diagnostics.Stopwatch]::StartNew()
            $reader = [Diagnostics.Process]::new()
            try {
                $reader.StartInfo.FileName = $gameNode
                $reader.StartInfo.WorkingDirectory = (Resolve-Path (Join-Path $PSScriptRoot '../preview')).Path
                $reader.StartInfo.Arguments = 'game.mjs --passphrase-stdin --stream-cockpit'
                if ($DesktopParentId) { $reader.StartInfo.Arguments += ' --desktop' }
                $reader.StartInfo.UseShellExecute = $false
                $games = @(Get-Process -Name StarCitizen -ErrorAction SilentlyContinue)
                if ($games.Count -eq 1) {
                    try {
                        $game = $games[0]
                        $reader.StartInfo.EnvironmentVariables['WYVERN_GAME_STARTED_AT'] = $game.StartTime.ToUniversalTime().ToString('o')
                        if ($cursor.Path) {
                            $reader.StartInfo.EnvironmentVariables['WYVERN_GAME_LOG'] = $cursor.Path
                            Enable-KillCredit $cursor
                        }
                    } catch [System.ComponentModel.Win32Exception] {} catch [System.InvalidOperationException] {}
                }
                $reader.StartInfo.CreateNoWindow = $true
                $reader.StartInfo.RedirectStandardInput = $true
                $reader.StartInfo.RedirectStandardOutput = $true
                if (!$reader.Start()) { throw 'Could not open the cockpit feed.' }
                $reader.StandardInput.WriteLine([string]$gamePassphrase)
                while (!(Test-DesktopStop)) {
                    # The reader waits for the next sample or a casualty. Respect the intake's 500 ms minimum between accepted writes.
                    $delay = 550 - $sinceUpload.ElapsedMilliseconds
                    if ($sequence -gt 1 -and $delay -gt 0) {
                        if ($desktopStop) { [void]$desktopStop.WaitOne([int]$delay) } else { Start-Sleep -Milliseconds $delay }
                    }
                    if (Test-DesktopStop) { break }
                    $reader.StandardInput.WriteLine([string]$sequence)
                    $reply = $reader.StandardOutput.ReadLineAsync()
                    if (!$reply.Wait(5000) -or !$reply.Result) { throw 'Cockpit feed stopped responding.' }
                    if ($reply.Result -eq '!game-passphrase') {
                        $script:gamePassphraseRejected = $true
                        throw 'Game telemetry passphrase declined.'
                    }
                    $payload = $reply.Result
                    if (Test-DesktopStop) { break }
                    $decoded = ConvertFrom-Json $payload
                    $current = if ($DesktopParentId) { $decoded.reading } else { $decoded }
                    if (!$state.shield_faces_supported) { $current.PSObject.Properties.Remove('shield_faces_pct') }
                    if (!$state.location_detail_supported) {
                        foreach ($key in 'location_path','location_jurisdiction','location_armistice') { $current.PSObject.Properties.Remove($key) }
                    }
                    $logLoss = if ($null -ne $lastReading) { Read-ShipLoss $cursor }
                    $targetClass = $null
                    if ($DesktopParentId -and $null -ne $cursor.TargetClass) {
                        if ($state.target_class_supported -and $cursor.VehicleCredits -eq 1) { $targetClass=$cursor.TargetClass }
                        Write-Output ('LocalTarget ' + $cursor.TargetClass)
                        $cursor.TargetClass=$null
                    }
                    $logDeath = Test-LocalDeath $cursor $current
                    if ($logDeath) { $current.actor_status = 'dead' }
                    Update-LocalRespawn $cursor $current ([datetime]::UtcNow)
                    if (!$state.shard_supported) {
                        foreach ($field in 'shard_name','shard_id') { $current.PSObject.Properties.Remove($field) }
                    }
                    if (!$state.quantum_supported) {
                        foreach ($field in $quantumFields) { $current.PSObject.Properties.Remove($field) }
                    }
                    if ($null -eq $lastReading) { $payload = ConvertTo-Json -InputObject $current -Compress }
                    $loss = $null
                    $vehicleCredits = 0
                    $killCredits = 0
                    $operation = 'stream'
                    if ($null -ne $lastReading) {
                        $operation = 'changes'
                        $changes = [ordered]@{ sequence = $sequence }
                        foreach ($field in $current.PSObject.Properties) {
                            if ($field.Name -in @('sequence','schema_version')) { continue }
                            $old = $lastReading.($field.Name)
                            $value = $field.Value
                            if ($null -eq $old -and $null -eq $value) { continue }
                            if ($null -ne $old -and $null -ne $value) {
                                if ($field.Name -in @('ship_speed_raw','vertical_speed_raw','radar_altitude_raw','altitude_raw','heading_raw')) {
                                    if ([Math]::Round([double]$old,1) -eq [Math]::Round([double]$value,1)) { continue }
                                } elseif ($field.Name -eq 'shield_faces_pct') {
                                    if ((ConvertTo-Json -InputObject $old -Compress) -ceq (ConvertTo-Json -InputObject $value -Compress)) { continue }
                                } elseif ($old -ceq $value) { continue }
                            }
                            $changes[$field.Name] = $value
                        }
                        $loss = $logLoss
                        if ($state.vehicle_credit_supported) { $vehicleCredits = [Math]::Min(32,$cursor.VehicleCredits) }
                        if ($state.kill_credit_supported) { $killCredits = [Math]::Min(32,$cursor.KillCredits) }
                        # Leave room for a three-second sample cycle and transport before the dashboard marks 15 seconds stale.
                        if (!$loss -and !$killCredits -and !$vehicleCredits -and $changes.Count -eq 1 -and $sinceUpload.ElapsedMilliseconds -lt 9000) {
                            continue
                        }
                        $payload = ConvertTo-Json $changes -Compress
                    }
                    try { $ack = Invoke-SyntheticRequest $http $operation $run $payload $loss $killCredits $vehicleCredits $targetClass }
                    catch [Net.Http.HttpRequestException] { $ack = Invoke-SyntheticRequest $http $operation $run $payload $loss $killCredits $vehicleCredits $targetClass }
                    catch [OperationCanceledException] { $ack = Invoke-SyntheticRequest $http $operation $run $payload $loss $killCredits $vehicleCredits $targetClass }
                    if ($ack.sequence -ne $sequence -or $ack.lease_generation -ne $expectedGeneration -or
                        $ack.received_at -notmatch '^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z$') { throw 'Unexpected cockpit receipt.' }
                    # Reconstruct the accepted snapshot from the exact body. Suppressed changes
                    # must not leak into the UI or become the baseline for the next delta.
                    $accepted = ConvertFrom-Json -InputObject $payload
                    if ($null -eq $lastReading) { $lastReading = $accepted }
                    else {
                        foreach ($field in $accepted.PSObject.Properties) { $lastReading.($field.Name) = $field.Value }
                    }
                    if ($DesktopParentId) {
                        $view = [ordered]@{}
                        foreach ($field in $lastReading.PSObject.Properties) { $view[$field.Name]=$field.Value }
                        if ($loss) { $view['ship_loss']=$loss }
                        if ($vehicleCredits -eq 1 -and $targetClass) { $view['target_class']=$targetClass }
                        if ($vehicleCredits) { $view['vehicle_credits']=$vehicleCredits }
                        if ($killCredits) { $view['kill_credits']=$killCredits }
                        $preview = ConvertTo-Json -InputObject $view -Depth 5 -Compress
                        $preview = [regex]::Replace($preview,'[^\x00-\x7F]',{param($match) '\u{0:x4}' -f [int][char]$match.Value})
                        Write-Output ('Accepted ' + $preview)
                    }
                    if ($logDeath) { $cursor.LocalDeathPending=$false }
                    if ($state.vehicle_credit_supported) { $cursor.VehicleCredits -= $vehicleCredits }
                    else { $cursor.VehicleCredits=0 }
                    if ($state.kill_credit_supported) { $cursor.KillCredits -= $killCredits }
                    else { $cursor.KillCredits=0 }
                    $sinceUpload.Restart()
                    Write-Output ("Reading " + $sequence + " acknowledged at " + $ack.received_at)
                    $sequence++
                }
            } finally {
                try {
                    if ($reader.StartInfo.RedirectStandardInput -and !$reader.HasExited) {
                        $reader.StandardInput.Close()
                        if (!$reader.WaitForExit(1000)) { $reader.Kill() }
                    }
                } catch [InvalidOperationException] { } finally { $reader.Dispose() }
                # A concurrent Stop or new Start may own the recovery file. Only clean
                # up this run after the service confirms its versioned Stop.
                try { $held = $mutex.WaitOne(15000) } catch [Threading.AbandonedMutexException] { $held = $true }
                if ($held -and [IO.File]::Exists($file)) {
                    $pending = ConvertFrom-Json ([IO.File]::ReadAllText($file))
                    if ($pending.id -eq $run.id) {
                        $receipt = Invoke-SyntheticRequest $http 'stop' $run $null
                        if ($receipt.stopped -eq $true -and $receipt.run -eq $run.id) { [IO.File]::Delete($file) }
                    }
                }
            }
            return
        }
        if ($mode -eq 'ShareCockpit') {
            $current = ConvertFrom-Json $payload
            if (!$state.shard_supported) {
                foreach ($field in 'shard_name','shard_id') { $current.PSObject.Properties.Remove($field) }
            }
            if (!$state.quantum_supported) {
                foreach ($field in $quantumFields) { $current.PSObject.Properties.Remove($field) }
            }
            if (!$state.shield_faces_supported) { $current.PSObject.Properties.Remove('shield_faces_pct') }
            if (!$state.location_detail_supported) {
                foreach ($key in 'location_path','location_jurisdiction','location_armistice') { $current.PSObject.Properties.Remove($key) }
            }
            $payload = ConvertTo-Json -InputObject $current -Compress
            $ack = Invoke-SyntheticRequest $http 'cockpit' $run $payload
            $expectedSequence = 1
        } else {
            $started = Invoke-SyntheticRequest $http 'start' $run $null
            if ($started.generation -ne $expectedGeneration) { throw 'Unexpected start acknowledgment.' }
            $ack = Invoke-SyntheticRequest $http 'snapshot' $run $payload
            $expectedSequence = 42
        }
        if ($ack.sequence -ne $expectedSequence -or $ack.lease_generation -ne $expectedGeneration -or
            $ack.received_at -notmatch '^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z$') { throw 'Unexpected snapshot acknowledgment.' }
        Write-Output ("Acknowledged by Wyvern at " + $ack.received_at)
        Write-Output $payload
        Write-Output 'Run with -Action Stop to withdraw this test and clear the sample.'
    } finally { if ($held) { $mutex.ReleaseMutex() }; $mutex.Dispose() }
}

if ($Action -eq 'Forget') {
    [Wyvern.CredentialStore]::Forget()
    Write-Output 'Removed the saved token from this Windows account.'
    return
}
if ($Action -ne 'Connect') {
    $token = [Wyvern.CredentialStore]::Read()
    if (!$token) { throw 'No client token saved. Run Connect first.' }
} else {
    if ($DesktopParentId) { $token = [Console]::ReadLine() } else {
    $inputToken = Read-Host 'Paste the token from My Telemetry' -AsSecureString
    $pointer = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($inputToken)
    try { $token = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($pointer) }
    finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($pointer); $inputToken.Dispose() }
    }
}
# Verify the complete signed connection token offline before creating an HTTP client.
$legacy = $token -cmatch '\Awvn_client_[A-Za-z0-9_-]{43}\z'
$script:intakeOrigin = $null
$verifier = Join-Path $PSScriptRoot '../protocol/client-token.cjs'
$env:NODE_OPTIONS = $null
$env:NODE_PATH = $null
$verified = $null
if ($legacy) {
    $profilePath = Join-Path $PSScriptRoot 'bin/legacy-route.signed'
    if ($RequireBundledRuntime -or !(Test-Path -LiteralPath $profilePath -PathType Leaf)) {
        if ($DesktopParentId) { exit 26 }
        throw 'The site issued a token without routing information. Use a compatible client until the site is updated.'
    }
    $profileText = [IO.File]::ReadAllText($profilePath)
    $verified = $profileText | & $gameNode $verifier --legacy-profile
} elseif ($token -and $token.Length -le 1024 -and $token -cmatch '\A(?:wvn2|wvn3\.[A-Za-z0-9_-]{1,348})\.[A-Za-z0-9_-]{1,348}\.[A-Za-z0-9_-]{43}\.[A-Za-z0-9_-]{86}\z') {
    $verified = $token | & $gameNode $verifier
}
if ($LASTEXITCODE -eq 0 -and $verified -is [string]) {
    $routes = ConvertFrom-Json -InputObject $verified
    if ($routes.upload -cmatch '\Ahttps://[a-z0-9.-]+\z') { $script:intakeOrigin = $routes.upload }
}
if (!$script:intakeOrigin) {
    if ($DesktopParentId) { exit 25 }
    throw 'Invalid token or untrusted server. Copy the complete token from My Telemetry.'
}
$bearer = if ($legacy) { $token } else { 'wvn_client_' + $token.Split('.')[-2] }
$handler = [Net.Http.HttpClientHandler]::new()
$handler.AllowAutoRedirect = $false
$handler.UseCookies = $false
$client = [Net.Http.HttpClient]::new($handler)
$client.Timeout = [TimeSpan]::FromSeconds(10)
$client.MaxResponseContentBufferSize = 8192
try {
    $client.DefaultRequestHeaders.Authorization = [Net.Http.Headers.AuthenticationHeaderValue]::new('Bearer',$bearer)
    if ($Action -in @('Start','ShareCockpit','StreamCockpit','Stop')) {
        Invoke-SharingTest $client $bearer $Action $payload
        return
    }
    $response = $client.GetAsync($script:intakeOrigin + '/api/telemetry/client/access').GetAwaiter().GetResult()
    try {
        if ([int]$response.StatusCode -eq 401) { $script:tokenRejected = $true; throw 'Token rejected. Check your token and account access.' }
        if ([int]$response.StatusCode -ne 204) { throw 'Could not verify the token. Try again later.' }
        if ($Action -eq 'Connect') { [Wyvern.CredentialStore]::Write($token) }
        if ($DesktopParentId -and $routes.website) { Write-Output ('Website ' + $routes.website) }
        Write-Output 'Client token verified.'
    } finally { $response.Dispose() }
 } catch {
    # Report an explicit authorization rejection separately from network and service failures.
    if ($DesktopParentId -and $script:gamePassphraseRejected) { exit 24 }
    if ($DesktopParentId -and $script:tokenRejected) { exit 23 }
    throw
} finally { $client.Dispose(); Remove-Variable token,bearer }

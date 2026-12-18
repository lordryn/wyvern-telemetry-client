using System;
using System.Diagnostics;
using System.IO;
using System.Text;
using System.Text.RegularExpressions;
using System.Globalization;
using System.Security.Cryptography;
using Microsoft.Win32;

internal static class GameFeedStatus {
    const string FlagName = "GRPC_CLIENT_SERVER_ENABLED";
    const string SettingsKey = @"Software\Wyvern\Telemetry";
    const string PassphraseKey = "GameTelemetryPassphrase";

    internal static string ReadPassphrase() {
        using(var settings = Registry.CurrentUser.OpenSubKey(SettingsKey)) {
            var encrypted=settings == null ? null : settings.GetValue(PassphraseKey) as byte[];
            if(encrypted==null) return "";
            var bytes=ProtectedData.Unprotect(encrypted,null,DataProtectionScope.CurrentUser);
            try { return Encoding.ASCII.GetString(bytes); }
            finally { Array.Clear(bytes,0,bytes.Length); }
        }
    }

    internal static void SavePassphrase(string value) {
        if(String.IsNullOrEmpty(value)) {
            using(var settings = Registry.CurrentUser.OpenSubKey(SettingsKey,true)) {
                if(settings!=null) settings.DeleteValue(PassphraseKey,false);
            }
            return;
        }
        var bytes=Encoding.ASCII.GetBytes(value);
        try {
            var encrypted=ProtectedData.Protect(bytes,null,DataProtectionScope.CurrentUser);
            using(var settings=Registry.CurrentUser.CreateSubKey(SettingsKey))
                settings.SetValue(PassphraseKey,encrypted,RegistryValueKind.Binary);
        } finally { Array.Clear(bytes,0,bytes.Length); }
    }

    internal static bool HasSavedEnablement() {
        var setting=ReadSavedSetting();
        return setting==SavedSetting.Account || setting==SavedSetting.Computer;
    }

    internal static void EnableForCurrentUser() {
        Environment.SetEnvironmentVariable(FlagName, "true", EnvironmentVariableTarget.User);
    }

    // Only inspect the bounded startup section of the running game's log.
    static readonly Regex Setting = new Regex(@"^<([^>]+)>[^\r\n]*?\bGRPC_CLIENT_SERVER_ENABLED=(true|false|1|0)\b", RegexOptions.Multiline | RegexOptions.IgnoreCase);
    internal static bool? LaunchSetting(string path, DateTime startedUtc) {
        using(var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
        using(var reader = new StreamReader(stream, Encoding.UTF8, true)) {
            var header = new char[32768];
            int length=reader.ReadBlock(header,0,header.Length);
            foreach(Match marker in Setting.Matches(new string(header,0,length))) {
                DateTimeOffset stamp;
                if(!DateTimeOffset.TryParse(marker.Groups[1].Value,CultureInfo.InvariantCulture,DateTimeStyles.AssumeUniversal,out stamp)
                    || stamp.UtcDateTime < startedUtc.AddSeconds(-2) || stamp.UtcDateTime > startedUtc.AddMinutes(5)) continue;
                string value=marker.Groups[2].Value;
                return value=="1" || value.Equals("true",StringComparison.OrdinalIgnoreCase);
            }
        }
        return null;
    }
    internal enum State { Checking, Offline, Waiting, Disabled, Live, Error }
    internal enum SavedSetting { Off, Account, Computer, Unknown }

    internal static SavedSetting ReadSavedSetting() {
        try {
            var user=Environment.GetEnvironmentVariable(FlagName, EnvironmentVariableTarget.User);
            if (user!=null) return String.Equals(user,"true",StringComparison.OrdinalIgnoreCase) ? SavedSetting.Account : SavedSetting.Off;
            var machine=Environment.GetEnvironmentVariable(FlagName, EnvironmentVariableTarget.Machine);
            return String.Equals(machine,"true",StringComparison.OrdinalIgnoreCase) ? SavedSetting.Computer : SavedSetting.Off;
        } catch(System.Security.SecurityException) { return SavedSetting.Unknown; }
          catch(UnauthorizedAccessException) { return SavedSetting.Unknown; }
    }

    internal static void SetLogContext(ProcessStartInfo info) {
        var games = Process.GetProcessesByName("StarCitizen");
        try {
            if (games.Length != 1) return;
            var game = games[0];
            info.EnvironmentVariables["WYVERN_GAME_STARTED_AT"] = game.StartTime.ToUniversalTime().ToString("o");
            var module = game.MainModule;
            if (module != null && !String.IsNullOrEmpty(module.FileName)) {
                var gameDirectory = Directory.GetParent(Path.GetDirectoryName(module.FileName));
                if (gameDirectory != null) info.EnvironmentVariables["WYVERN_GAME_LOG"] = Path.Combine(gameDirectory.FullName,"Game.log");
            }
        } catch(System.ComponentModel.Win32Exception) {} catch(InvalidOperationException) {}
        finally { foreach(var game in games) game.Dispose(); }
    }

    internal static State Read() {
        var games=Process.GetProcessesByName("StarCitizen");
        try {
            if(games.Length==0) return State.Offline;
            foreach(var game in games) {
                try {
                    // Protected game processes can hide the executable path on Windows.
                    string log=Path.Combine(Environment.GetEnvironmentVariable("ProgramW6432") ?? Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles),
                        @"Roberts Space Industries\StarCitizen\LIVE\Game.log");
                    try {
                        var module=game.MainModule;
                        if(module!=null && !String.IsNullOrEmpty(module.FileName)) {
                            log=Path.Combine(Directory.GetParent(Path.GetDirectoryName(module.FileName)).FullName,"Game.log");
                        }
                    } catch(System.ComponentModel.Win32Exception) {} catch(InvalidOperationException) {}
                    var enabled=LaunchSetting(log,game.StartTime.ToUniversalTime());
                    if(enabled==true) return State.Waiting;
                    if(enabled==false) return State.Disabled;
                } catch(IOException) {} catch(UnauthorizedAccessException) {} catch(System.ComponentModel.Win32Exception) {} catch(InvalidOperationException) {}
            }
            return State.Waiting;
        } finally { foreach(var game in games) game.Dispose(); }
    }
}

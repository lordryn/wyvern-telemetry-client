using System;
using System.Diagnostics;
using System.IO;
using System.Text;
using System.Security.Cryptography;
using Microsoft.Win32;

internal static class GameFeedStatus {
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

    internal enum State { Checking, Offline, Waiting, Live, Error }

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
            return games.Length==0 ? State.Offline : State.Waiting;
        } finally { foreach(var game in games) game.Dispose(); }
    }
}

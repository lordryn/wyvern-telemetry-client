using System;
using System.Collections.Generic;
using System.IO;
using System.Reflection;
using System.Security.Cryptography;

internal static class ReleaseIntegrity {
    static readonly string[] Trees = {"runtime", "windows", "preview", "protocol", "node_modules"};
    static readonly string[] Required = {"runtime/node.exe","windows/Client-Token.ps1","windows/ShipLoss.ps1",
        "preview/game.mjs","protocol/cockpit.cjs","protocol/client-token.cjs","package.json","package-lock.json","Wyvern Telemetry.exe.config"};

    internal static void VerifyInstalledRelease() {
        using (var manifest = Assembly.GetExecutingAssembly().GetManifestResourceStream("WyvernReleaseManifest")) {
            if (manifest == null) throw new InvalidDataException("Release manifest is missing.");
            Verify(AppDomain.CurrentDomain.BaseDirectory, manifest);
        }
    }

    internal static void Verify(string root, Stream manifest) {
        var expected = new Dictionary<string,string>(StringComparer.OrdinalIgnoreCase);
        using (var reader = new StreamReader(manifest)) {
            string line;
            while ((line = reader.ReadLine()) != null) {
                int delimiter = line.IndexOf('|');
                if (delimiter != 64) throw new InvalidDataException("Invalid release manifest.");
                expected.Add(line.Substring(delimiter + 1), line.Substring(0, delimiter));
            }
        }
        foreach (var file in Required)
            if (!expected.ContainsKey(file)) throw new InvalidDataException("Release manifest is incomplete.");
        RejectLink(root);
        foreach (var file in Required)
            if (file.IndexOf('/') < 0) VerifyFile(Path.Combine(root,file),file,expected);
        foreach (var tree in Trees) VerifyTree(Path.Combine(root,tree),tree,expected);
        if (expected.Count != 0) throw new InvalidDataException("A release file is missing.");
    }

    static void VerifyTree(string directory, string relative, Dictionary<string,string> expected) {
        RejectLink(directory);
        foreach (var path in Directory.EnumerateFileSystemEntries(directory)) {
            var child = relative + "/" + Path.GetFileName(path);
            if ((RejectLink(path) & FileAttributes.Directory) != 0) VerifyTree(path,child,expected);
            else VerifyFile(path,child,expected);
        }
    }

    static FileAttributes RejectLink(string path) {
        var attributes = File.GetAttributes(path);
        if ((attributes & FileAttributes.ReparsePoint) != 0) throw new InvalidDataException("Release contains a linked path.");
        return attributes;
    }

    static void VerifyFile(string path, string relative, Dictionary<string,string> expected) {
        string digest;
        if (!expected.TryGetValue(relative,out digest)) throw new InvalidDataException("Unexpected release file.");
        RejectLink(path);
        using (var stream = File.OpenRead(path))
        using (var hash = SHA256.Create()) {
            var actual = BitConverter.ToString(hash.ComputeHash(stream)).Replace("-","");
            if (!String.Equals(actual,digest,StringComparison.OrdinalIgnoreCase)) throw new InvalidDataException("A release file has changed.");
        }
        expected.Remove(relative);
    }
}

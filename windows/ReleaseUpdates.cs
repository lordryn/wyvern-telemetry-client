using System;
using System.Net.Http;
using System.Threading.Tasks;
using System.Web.Script.Serialization;

internal static class ReleaseUpdates {
    const string Feed = "https://api.github.com/repos/eggmastadev/wyvern-telemetry-client/releases?per_page=30";
    const string Releases = "https://github.com/eggmastadev/wyvern-telemetry-client/releases/";
    const string Installer = "Wyvern-Telemetry-Setup.exe";
    internal static readonly Version Current = new Version(typeof(ReleaseUpdates).Assembly.GetName().Version.ToString(3));

    internal static string Download(Version version) {
        return Releases + "download/v" + version.ToString(3) + "/" + Installer;
    }

    public sealed class Asset {
        public string name { get; set; }
        public string state { get; set; }
        public string browser_download_url { get; set; }
    }
    public sealed class Release {
        public string tag_name { get; set; }
        public bool? draft { get; set; }
        public Asset[] assets { get; set; }
    }

    // Preview releases are eligible. Never use a server-supplied URL to launch the browser.
    internal static Version Latest(string json) {
        var items = new JavaScriptSerializer().Deserialize<Release[]>(json);
        Version latest = null;
        foreach (var item in items ?? new Release[0]) {
            Version version;
            if (item == null || item.draft != false || item.assets == null ||
                String.IsNullOrEmpty(item.tag_name) || item.tag_name[0] != 'v' ||
                !Version.TryParse(item.tag_name.Substring(1),out version) ||
                version.Build < 0 || version.Revision >= 0 || item.tag_name != "v" + version.ToString()) continue;
            if (Array.Exists(item.assets, a => a != null && a.name == Installer && a.state == "uploaded" &&
                a.browser_download_url == Download(version)) && (latest == null || version > latest)) latest = version;
        }
        if (latest == null) throw new InvalidOperationException("No eligible releases.");
        return latest;
    }

    internal static async Task<Version> Check() {
        using (var http = new HttpClient(new HttpClientHandler { AllowAutoRedirect=false, UseCookies=false })) {
            http.Timeout=TimeSpan.FromSeconds(12);
            http.MaxResponseContentBufferSize=1024*1024;
            http.DefaultRequestHeaders.UserAgent.ParseAdd("Wyvern-Telemetry/" + Current);
            return Latest(await http.GetStringAsync(Feed).ConfigureAwait(false));
        }
    }
}

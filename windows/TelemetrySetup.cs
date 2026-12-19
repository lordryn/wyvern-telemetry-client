using System;
using System.Diagnostics;
using System.Collections.Generic;
using System.Drawing;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Security.Cryptography;
using System.Threading;
using System.Threading.Tasks;
using System.Windows.Forms;

internal sealed class TelemetrySetup : Form {
    readonly Label message = new Label { AutoSize = true, MaximumSize = new Size(395,0) };
    readonly Button next = new Button { Text = "Install update", AutoSize = true };
    readonly Button cancel = new Button { Text = "Cancel", AutoSize = true };
    readonly Button remove = new Button { Text = "Uninstall", AutoSize = true };
    readonly CheckBox openAfter = new CheckBox { Text = "Open after setup", Checked = true, AutoSize = true };
    static readonly string releasesPath=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),@"Wyvern\Telemetry\Releases");
    static readonly string programsPath=Environment.GetFolderPath(Environment.SpecialFolder.Programs);
    bool installing;
    string installed;

    TelemetrySetup() {
        Text = "Wyvern Telemetry Setup";
        Icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath);
        AutoScaleMode = AutoScaleMode.Dpi;
        Font = new Font("Segoe UI",10);
        StartPosition = FormStartPosition.CenterScreen;
        FormBorderStyle = FormBorderStyle.FixedDialog;
        MaximizeBox = false;
        MinimizeBox = false;
        AutoSize = true;
        AutoSizeMode = AutoSizeMode.GrowAndShrink;
        BackColor = Color.FromArgb(22,27,35); ForeColor = Color.WhiteSmoke;
        var layout = new FlowLayoutPanel { AutoSize = true, FlowDirection = FlowDirection.TopDown, WrapContents = false, Padding = new Padding(22) };
        layout.Controls.Add(new Label { Text = "Wyvern Telemetry  v" + Assembly.GetExecutingAssembly().GetName().Version.ToString(3), AutoSize = true, Font = new Font(Font,FontStyle.Bold) });
        bool updating = File.Exists(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs),"Wyvern Telemetry.lnk"));
        message.Text = updating ? "Update Wyvern Telemetry for this Windows account. Compatible saved tokens are retained." :
            "Install Wyvern Telemetry for this Windows account. Setup adds a Start menu shortcut. Sharing stays off until you confirm.";
        layout.Controls.Add(message);
        using(var input=new StreamReader(Assembly.GetExecutingAssembly().GetManifestResourceStream("PrivacyPolicy"))) {
            layout.Controls.Add(new TextBox { Text=input.ReadToEnd().Replace("\r\n","\n").Replace("\n",Environment.NewLine),
                Multiline=true, ReadOnly=true, ScrollBars=ScrollBars.Vertical, Width=410, Height=185,
                BackColor=Color.FromArgb(32,39,50), ForeColor=Color.WhiteSmoke, AccessibleName="Privacy policy" });
        }
        layout.Controls.Add(openAfter);
        next.Text=updating ? "Update" : "Install";
        remove.Visible=updating || Directory.Exists(releasesPath);
        remove.Click+=async delegate { await Uninstall(); };
        var buttons = new FlowLayoutPanel { AutoSize = true, Margin = new Padding(0,14,0,0) };
        foreach (var b in new[]{next,remove,cancel}) { b.FlatStyle=FlatStyle.Flat; b.BackColor=Color.FromArgb(48,58,73); buttons.Controls.Add(b); }
        next.BackColor = Color.FromArgb(160,29,40);
        layout.Controls.Add(buttons); Controls.Add(layout);
        next.Click += async delegate { await Advance(); };
        cancel.Click += delegate { Close(); };
        FormClosing += delegate(object sender,FormClosingEventArgs e){ if(installing)e.Cancel=true; };
    }

    async Task Advance() {
        if (installed != null) { OpenInstalled(); return; }
        installing=true; next.Enabled=cancel.Enabled=remove.Enabled=openAfter.Enabled=false;
        message.Text="Installing the client and updating the Start menu shortcut...";
        try {
            string releases=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),@"Wyvern\Telemetry\Releases");
            string programs=Environment.GetFolderPath(Environment.SpecialFolder.Programs);
            installed=await Task.Run(()=>Install(releases,programs));
            message.Text="Installation complete. Launch the updated client here or from Start.";
            next.Text="Launch"; cancel.Text="Finish";
        } catch(Exception ex){message.Text="Installation could not finish. "+ex.Message; next.Text="Retry";}
        finally{installing=false;next.Enabled=cancel.Enabled=remove.Enabled=openAfter.Enabled=true;}
        if (installed != null) {
            remove.Visible=true;
            openAfter.Visible=false;
            if (openAfter.Checked) OpenInstalled();
        }
    }

    [System.Runtime.InteropServices.DllImport("advapi32.dll",CharSet=System.Runtime.InteropServices.CharSet.Unicode,SetLastError=true)]
    static extern bool CredDeleteW(string target,uint type,uint flags);

    async Task Uninstall() {
        if(MessageBox.Show(this,"Remove all installed Wyvern Telemetry versions and the Start menu shortcut?","Uninstall",MessageBoxButtons.YesNo,MessageBoxIcon.Question,MessageBoxDefaultButton.Button2)!=DialogResult.Yes) return;
        var clear=MessageBox.Show(this,"Also remove your saved account token and game passphrase from this PC? This affects portable copies too.","Saved credentials",MessageBoxButtons.YesNoCancel,MessageBoxIcon.Question,MessageBoxDefaultButton.Button2);
        if(clear==DialogResult.Cancel) return;
        installing=true; next.Enabled=remove.Enabled=cancel.Enabled=false;
        try {
            using(var guard=new Mutex(false,@"Local\WyvernTelemetryPilotUI")){
                bool acquired;
                try{acquired=guard.WaitOne(0);}catch(AbandonedMutexException){acquired=true;}
                if(!acquired) throw new IOException("Close Wyvern Telemetry first.");
                try {
                    await Task.Run(()=>RemoveFiles(releasesPath,programsPath));
                    if(clear==DialogResult.Yes){
                        if(!CredDeleteW("Wyvern.Telemetry.ClientToken",1,0) && System.Runtime.InteropServices.Marshal.GetLastWin32Error()!=1168)
                            throw new IOException("Could not remove the saved token.");
                        using(var key=Microsoft.Win32.Registry.CurrentUser.OpenSubKey(@"Software\Wyvern\Telemetry",true))
                            if(key!=null) key.DeleteValue("GameTelemetryPassphrase",false);
                    }
                    message.Text="Wyvern Telemetry was removed.";
                    next.Visible=remove.Visible=openAfter.Visible=false;
                    cancel.Text="Finish";
                } finally {guard.ReleaseMutex();}
            }
        } catch(Exception ex){message.Text="Removal incomplete. "+ex.Message; installed=null;next.Text="Install";}
        finally {installing=false;next.Enabled=remove.Enabled=cancel.Enabled=true;}
    }

    static void RejectLink(string path) {
        if((File.GetAttributes(path)&FileAttributes.ReparsePoint)!=0) throw new IOException("Unexpected linked path in installation.");
    }

    static void CheckTree(string dir) {
        RejectLink(dir);
        foreach(var entry in Directory.EnumerateFileSystemEntries(dir)){
            RejectLink(entry);
            if(Directory.Exists(entry)) CheckTree(entry);
        }
    }

    internal static void RemoveFiles(string releases,string programs) {
        if(Directory.Exists(releases)){
            RejectLink(Directory.GetParent(releases).Parent.FullName);
            RejectLink(Directory.GetParent(releases).FullName);
            RejectLink(releases);
            foreach(var dir in Directory.GetDirectories(releases)){
                if(!System.Text.RegularExpressions.Regex.IsMatch(Path.GetFileName(dir),@"\A[A-F0-9]{64}(-repair-[a-f0-9]{32})?\z")) continue;
                CheckTree(dir);
                if(File.Exists(Path.Combine(dir,"Wyvern Telemetry.exe")) && File.Exists(Path.Combine(dir,@"windows\Client-Token.ps1")))
                    Directory.Delete(dir,true);
            }
        }
        var link=Path.Combine(programs,"Wyvern Telemetry.lnk");
        if(File.Exists(link)){
            RejectLink(link);
            dynamic shell=Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell",true));
            string target=shell.CreateShortcut(link).TargetPath;
            if(!String.IsNullOrEmpty(target) && Path.GetFullPath(target).StartsWith(Path.GetFullPath(releases)+Path.DirectorySeparatorChar,StringComparison.OrdinalIgnoreCase))
                File.Delete(link);
        }
    }

    void OpenInstalled() {
        try {
            using(var current=Mutex.OpenExisting(@"Local\WyvernTelemetryPilotUI")) {
                message.Text="Close the running Wyvern Telemetry client, then choose Launch.";
                return;
            }
        } catch(WaitHandleCannotBeOpenedException) {}
        try { Process.Start(new ProcessStartInfo(installed){ WorkingDirectory=Path.GetDirectoryName(installed),UseShellExecute=false }); Close(); }
        catch(Exception ex){message.Text="Could not launch the client. "+ex.Message;}
    }

    static bool ReleaseMatches(string root, ZipArchive archive) {
        var expected = new Dictionary<string,ZipArchiveEntry>(StringComparer.OrdinalIgnoreCase);
        foreach (var entry in archive.Entries) {
            if (entry.Name.Length != 0) expected.Add(Path.Combine(root,entry.FullName.Replace('/',Path.DirectorySeparatorChar)),entry);
        }
        var dirs = new Stack<string>();
        dirs.Push(root);
        using (var sha = SHA256.Create()) {
            while (dirs.Count > 0) {
                string dir = dirs.Pop();
                if ((File.GetAttributes(dir) & FileAttributes.ReparsePoint) != 0) return false;
                foreach (var path in Directory.EnumerateFileSystemEntries(dir)) {
                    var attrs = File.GetAttributes(path);
                    if ((attrs & FileAttributes.ReparsePoint) != 0) return false;
                    if ((attrs & FileAttributes.Directory) != 0) { dirs.Push(path); continue; }
                    ZipArchiveEntry entry;
                    if (!expected.TryGetValue(path,out entry) || new FileInfo(path).Length != entry.Length) return false;
                    using (var stored=File.OpenRead(path))
                    using (var bundled=entry.Open()) {
                        if (Convert.ToBase64String(sha.ComputeHash(stored)) != Convert.ToBase64String(sha.ComputeHash(bundled))) return false;
                    }
                    expected.Remove(path);
                }
            }
        }
        return expected.Count == 0;
    }

    internal static string Install(string releases,string programs) {
        Directory.CreateDirectory(releases); Directory.CreateDirectory(programs);
        using(var payload=Assembly.GetExecutingAssembly().GetManifestResourceStream("WyvernPackage"))
        using(var hash=SHA256.Create()){
            string id=BitConverter.ToString(hash.ComputeHash(payload)).Replace("-","");
            payload.Position=0;
            string dest=Path.Combine(releases,id);
            string stage=Path.Combine(releases,"stage-"+Guid.NewGuid().ToString("N"));
            const string app="Wyvern Telemetry.exe";
            using (var check=new ZipArchive(payload,ZipArchiveMode.Read,true)) {
                if (Directory.Exists(dest) && !ReleaseMatches(dest,check))
                    dest=Path.Combine(releases,id+"-repair-"+Guid.NewGuid().ToString("N"));
            }
            payload.Position=0;
            if(!Directory.Exists(dest)){
                Directory.CreateDirectory(stage);
                try{
                    using(var zip=new ZipArchive(payload,ZipArchiveMode.Read,true)) zip.ExtractToDirectory(stage);
                    foreach(var file in new[]{app,@"windows\Client-Token.ps1",@"runtime\node.exe",@"preview\game.mjs",@"protocol\client-token.cjs"})
                        if(!File.Exists(Path.Combine(stage,file)))throw new InvalidDataException("Incomplete client package.");
                    Directory.Move(stage,dest);
                }finally{if(Directory.Exists(stage))Directory.Delete(stage,true);}
            }
            string exe=Path.Combine(dest,app);
            string link=Path.Combine(programs,"Wyvern Telemetry.lnk");
            string temp=Path.Combine(programs,"Wyvern-"+Guid.NewGuid().ToString("N")+".lnk");
            try{
                dynamic shell=Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell",true));
                dynamic shortcut=shell.CreateShortcut(temp);
                shortcut.TargetPath=exe; shortcut.WorkingDirectory=dest; shortcut.IconLocation=exe+",0"; shortcut.Save();
                TaskbarIdentity.RegisterShortcut(temp);
                if(File.Exists(link))File.Replace(temp,link,null);else File.Move(temp,link);
            }finally{if(File.Exists(temp))File.Delete(temp);}
            return exe;
        }
    }
    [STAThread] static void Main(){
        Application.EnableVisualStyles(); Application.SetCompatibleTextRenderingDefault(false);
        using(var guard=new Mutex(false,@"Local\WyvernTelemetrySetup")){
            bool acquired;
            try{acquired=guard.WaitOne(0);}catch(AbandonedMutexException){acquired=true;}
            if(!acquired){MessageBox.Show("Wyvern Telemetry Setup is already open.");return;}
            try{Application.Run(new TelemetrySetup());}finally{guard.ReleaseMutex();}
        }
    }
}

using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Globalization;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using System.Threading.Tasks;
using System.Web.Script.Serialization;
using System.Windows.Forms;

[assembly: System.Runtime.Versioning.TargetFramework(".NETFramework,Version=v4.8")]

internal class WyvernWindow : Form
{
    static readonly Icon CrestIcon = LoadCrest();

    static Icon LoadCrest() {
        using (var stream=typeof(WyvernWindow).Assembly.GetManifestResourceStream("WyvernCrest"))
            return new Icon(stream,SystemInformation.IconSize);
    }

    internal WyvernWindow() { Icon = CrestIcon; AutoScaleDimensions = new SizeF(96,96); AutoScaleMode = AutoScaleMode.Dpi; }

    enum FrameAttribute { DarkMode = 20, BorderColor = 34, CaptionColor = 35, TextColor = 36 }

    [DllImport("dwmapi.dll")]
    static extern int DwmSetWindowAttribute(IntPtr hwnd, FrameAttribute attribute, ref int value, int size);

    void SetFrame(FrameAttribute attribute, int value) {
        DwmSetWindowAttribute(Handle, attribute, ref value, sizeof(int));
    }

    protected override void OnHandleCreated(EventArgs e) {
        base.OnHandleCreated(e);
        if (SystemInformation.HighContrast) return;
        SetFrame(FrameAttribute.DarkMode, 1);
        SetFrame(FrameAttribute.BorderColor, ColorTranslator.ToWin32(Color.FromArgb(53,64,82)));
        SetFrame(FrameAttribute.CaptionColor, ColorTranslator.ToWin32(Color.FromArgb(18,22,29)));
        SetFrame(FrameAttribute.TextColor, ColorTranslator.ToWin32(Color.FromArgb(243,245,249)));
    }
}

internal sealed class PilotApp : WyvernWindow
{
    static readonly Color Canvas = CockpitDisplay.Canvas, Surface = CockpitDisplay.Card,
        Ink = Color.FromArgb(243,245,249), Muted = Color.FromArgb(189,199,214), Crimson = Color.FromArgb(185,28,39);
#if WYVERN_RELEASE
    readonly string root = AppDomain.CurrentDomain.BaseDirectory;
#else
    readonly string root = File.Exists(Path.Combine(AppDomain.CurrentDomain.BaseDirectory, @"runtime\node.exe"))
        ? AppDomain.CurrentDomain.BaseDirectory : Path.GetFullPath(Path.Combine(AppDomain.CurrentDomain.BaseDirectory, @"..\.."));
#endif
    readonly Guid session = Guid.NewGuid();
    readonly EventWaitHandle stopSignal;
    readonly System.Windows.Forms.Timer previewTimer = new System.Windows.Forms.Timer { Interval = 3000 };
    const int TokenRejected = 23, GamePassphraseRejected = 24;
    readonly System.Windows.Forms.Timer accountTimer = new System.Windows.Forms.Timer { Interval = 60000 };
    int accountRevision;
    bool checkingSavedToken;
    readonly Label feed = LabelLine("");
    readonly TableLayoutPanel feedSetup = Card("Game feed setup");
    bool showFeedSetup, gameAuthRejected;
    string gamePassphrase = "";
    int gamePassphraseRevision;
    readonly TextBox passphraseInput = new TextBox { UseSystemPasswordChar = true, Width = 220, MaxLength = 128, AccessibleName = "Star Citizen game telemetry passphrase" };
    readonly Button applyPassphrase = new ThemedButton { Text = "Use passphrase", AutoSize = true };
    readonly Button clearPassphrase = new ThemedButton { Text = "Clear", AutoSize = true };
    readonly Label passphraseStatus = LabelLine("No passphrase set");
    readonly CheckBox rememberPassphrase = new ThemedCheckBox { Text="Remember on this PC", AutoSize=true };
    readonly Label hullReading=LabelLine(""), shieldReading=LabelLine(""), faceReading=LabelLine("");
    readonly CockpitDisplay.HealthBar hullGauge=new CockpitDisplay.HealthBar("Ship health",Color.FromArgb(241,197,123));
    readonly CockpitDisplay.HealthBar shieldGauge=new CockpitDisplay.HealthBar("Shield charge",Color.FromArgb(126,199,241));
    readonly TableLayoutPanel hullMetric, shieldMetric, playerHealthMetric;
    bool passphraseRemembered;
    bool passphraseStorageError;
    readonly TableLayoutPanel readings = Column();
    readonly Label health = LabelLine("Unavailable"), ship = Heading("Awaiting instruments"), context = LabelLine("");
    readonly Label signal = LabelLine(""), detail = LabelLine(""), tokenStatus = LabelLine("");
    readonly CockpitDisplay.HealthBar gauge = new CockpitDisplay.HealthBar();
    readonly CockpitDisplay.Fields fields = new CockpitDisplay.Fields();
    readonly FlowLayoutPanel indicators = Row();
    readonly ToolTip tips = new ToolTip();
    readonly Label[] lights = {LabelLine("HIT"), LabelLine("MSL")};
    readonly Button personal = new ThemedButton {Text="Open My Telemetry",AutoSize=true,Visible=false};
    readonly Label firstToken = LabelLine("Create your first token in My Telemetry on the website.");
    Uri personalPage;
    readonly Label account = LabelLine("Checking saved token...");
    readonly Label localTarget = LabelLine("");
    DateTime targetExpires;
    readonly Label sharingError = LabelLine("");
    DateTimeOffset? lastReceipt;
    readonly TextBox token = new TextBox { UseSystemPasswordChar = true, Width = 245, MaxLength = 1024, AccessibleName = "Wyvern client token" };
    readonly Button connect = new ThemedButton { Text = "Save token", AutoSize = true };
    readonly Button toggle = new ThemedButton { Text = "Start sharing", AutoSize = true };
    bool polling, connected, verifying, running, stopping, closing, hasFeed;
    Dictionary<string,object> latest;
    readonly Label travel = LabelLine("");
    readonly Button[] tabs = new Button[3];
    readonly TableLayoutPanel previewCard = Card("Upload preview");

    const string GameSetup =
        "Options > COMMS, FOIP, VR & HEAD TRACKING\nScroll to the bottom and set the following options.\n\n" +
        "1. Local Services Access  -  Local Only\n2. Game Telemetry  -  Yes\n" +
        "3. Game Telemetry Debug Info  -  Yes\n4. Game Telemetry Actions  -  No\n\n" +
        "Select Game Telemetry Passphrase to copy it.";
    static Label LabelLine(string text) {
        return new Label { Text = text, AutoSize = true, UseMnemonic = false, Anchor = AnchorStyles.Left | AnchorStyles.Right, Margin = new Padding(0, 3, 0, 3) };
    }
    static Label Heading(string text) {
        var label = LabelLine(text);
        label.Font = new Font("Segoe UI", 13, FontStyle.Bold);
        label.Margin = new Padding(0,0,0,6);
        return label;
    }
    static FlowLayoutPanel Row() {
        return new FlowLayoutPanel { AutoSize = true, WrapContents = true, Margin = Padding.Empty };
    }

    static TableLayoutPanel Column() {
        var panel = new TableLayoutPanel { AutoSize = true, AutoSizeMode = AutoSizeMode.GrowAndShrink,
            ColumnCount = 1, Dock = DockStyle.Top, Margin = Padding.Empty };
        panel.ColumnStyles.Add(new ColumnStyle(SizeType.Percent,100));
        return panel;
    }
    static TableLayoutPanel Card(string title) {
        var card = Column();
        card.Padding = new Padding(18,12,18,14);
        card.Margin = new Padding(0,0,0,12);
        card.BackColor = Surface;
        card.Controls.Add(Heading(title));
        return card;
    }
    static void Instrument(TableLayoutPanel grid,string title,Label value) {
        var label = LabelLine(title);
        label.ForeColor = Muted;
        grid.Controls.Add(label);
        grid.Controls.Add(value);
    }
    sealed class Crest : Control {
        readonly Image image;
        public Crest() {
            using (var stream = typeof(PilotApp).Assembly.GetManifestResourceStream("WyvernMark"))
            using (var original = Image.FromStream(stream)) image = new Bitmap(original);
            Size = new Size(44,44);
            DoubleBuffered = true;
        }
        protected override void OnPaint(PaintEventArgs e) {
            base.OnPaint(e);
            e.Graphics.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.HighQualityBicubic;
            e.Graphics.PixelOffsetMode = System.Drawing.Drawing2D.PixelOffsetMode.HighQuality;
            float scale = Math.Min((float)Width/image.Width,(float)Height/image.Height);
            float w=image.Width*scale, h=image.Height*scale;
            e.Graphics.DrawImage(image,(Width-w)/2,(Height-h)/2,w,h);
        }
        protected override void Dispose(bool disposing) { if(disposing) image.Dispose(); base.Dispose(disposing); }
    }
    static TableLayoutPanel Metric(string name, Label reading, Control meter) {
        var metric=Column();
        metric.Margin=new Padding(0,2,0,2);
        var caption=new TableLayoutPanel { AutoSize=true, Dock=DockStyle.Top, ColumnCount=2, Margin=Padding.Empty };
        caption.ColumnStyles.Add(new ColumnStyle(SizeType.Percent,100));
        caption.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
        var label=LabelLine(name);
        label.ForeColor=Muted;
        label.Margin=reading.Margin=new Padding(0,1,0,2);
        meter.Margin=new Padding(0,0,0,2);
        caption.Controls.Add(label,0,0);
        caption.Controls.Add(reading,1,0);
        metric.Controls.Add(caption,0,0);
        metric.Controls.Add(meter,0,1);
        return metric;
    }

    sealed class ScrollPage : Panel {
        [DllImport("uxtheme.dll",CharSet=CharSet.Unicode)]
        static extern int SetWindowTheme(IntPtr handle,string appName,string idList);

        protected override void OnHandleCreated(EventArgs e) {
            base.OnHandleCreated(e);
            if (!SystemInformation.HighContrast) SetWindowTheme(Handle,"DarkMode_Explorer",null);
        }
    }

    sealed class ThemedButton : Button {
        protected override void OnPaint(PaintEventArgs e) {
            if (Enabled || SystemInformation.HighContrast) { base.OnPaint(e); return; }
            e.Graphics.Clear(Surface);
            using (var border=new Pen(CockpitDisplay.Line))
                e.Graphics.DrawRectangle(border,0,0,Width-1,Height-1);
            TextRenderer.DrawText(e.Graphics,Text,Font,ClientRectangle,Muted,
                TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine);
        }
    }

    sealed class ThemedCheckBox : CheckBox {
        protected override void OnPaint(PaintEventArgs e) {
            if (Enabled || SystemInformation.HighContrast) { base.OnPaint(e); return; }
            e.Graphics.Clear(Parent.BackColor);
            int size=Math.Min(Height-4,Font.Height), top=(Height-size)/2;
            using (var border=new Pen(CockpitDisplay.Line))
                e.Graphics.DrawRectangle(border,0,top,size-1,size-1);
            if (Checked) TextRenderer.DrawText(e.Graphics,"✓",Font,new Rectangle(0,top,size,size),
                Muted,TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | TextFormatFlags.NoPadding);
            TextRenderer.DrawText(e.Graphics,Text,Font,new Rectangle(size+5,0,Math.Max(0,Width-size-5),Height),
                Muted,TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPadding);
        }
    }

    static void StyleEntry(TextBox input) {
        input.BackColor=Canvas; input.ForeColor=Ink; input.BorderStyle=BorderStyle.FixedSingle;
        input.Anchor=AnchorStyles.Left | AnchorStyles.Right;
        input.Margin=new Padding(0,4,6,4);
    }

    static TableLayoutPanel EntryRow(TextBox input, params Button[] buttons) {
        var row=new TableLayoutPanel { Dock=DockStyle.Top, AutoSize=true, ColumnCount=1+buttons.Length, Margin=Padding.Empty };
        row.ColumnStyles.Add(new ColumnStyle(SizeType.Percent,100));
        row.Controls.Add(input,0,0);
        for (int i=0;i<buttons.Length;i++) {
            row.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
            row.Controls.Add(buttons[i],i+1,0);
        }
        return row;
    }

    static void StyleButton(Button button, bool primary) {
        button.FlatStyle = FlatStyle.Flat;
        button.BackColor = primary ? Crimson : Color.FromArgb(48,58,73);
        button.ForeColor = Ink;
        button.FlatAppearance.BorderColor = primary ? Color.FromArgb(218,62,75) : Color.FromArgb(80,94,113);
        button.Padding = new Padding(7,2,7,2);
    }

    PilotApp() {
        Text = "Wyvern Telemetry";
        ShowIcon = true;
        ShowInTaskbar = true;
        Font = new Font("Bahnschrift", 11);
        ClientSize = new Size(680, 550);
        MinimumSize = new Size(400,450);
        BackColor = Canvas; ForeColor = Ink;
        StyleEntry(token); StyleEntry(passphraseInput);
        StyleButton(connect,false); StyleButton(toggle,true);
        StartPosition = FormStartPosition.CenterScreen;
        stopSignal = new EventWaitHandle(false, EventResetMode.ManualReset, @"Local\WyvernCockpit-" + session);
        var layout = Column();
        layout.AutoSize=false; layout.Dock=DockStyle.Fill;
        layout.Padding=new Padding(18,10,18,12);
        foreach (var mode in new[]{ SizeType.AutoSize, SizeType.AutoSize, SizeType.Percent, SizeType.AutoSize })
            layout.RowStyles.Add(new RowStyle(mode,mode==SizeType.Percent ? 100 : 0));
        Controls.Add(layout);
        var brand = Row(); brand.Dock=DockStyle.Top;
        brand.Controls.Add(new Crest());
        var name = Heading("WYVERN IMPERIAL ORDER");
        name.Margin=new Padding(10,9,12,3);
        brand.Controls.Add(name); brand.Controls.Add(tokenStatus);
        tokenStatus.ForeColor=Muted; layout.Controls.Add(brand);
        var nav = Row(); nav.Dock=DockStyle.Top; nav.Margin=new Padding(0,8,0,8);
        layout.Controls.Add(nav);
        var pages = new Panel { Dock=DockStyle.Fill };
        layout.Controls.Add(pages);
        var overview = new ScrollPage {Dock=DockStyle.Fill,AutoScroll=true};
        var accountPage = new ScrollPage {Dock=DockStyle.Fill,AutoScroll=true};
        pages.Controls.Add(overview); pages.Controls.Add(fields); pages.Controls.Add(accountPage);
        var views = new Control[]{overview,fields,accountPage};
        string[] titles={"Overview","Local fields","Account"};
        Action<int> select = selected => {
            for(int i=0;i<views.Length;i++) {
                views[i].Visible=i==selected;
                tabs[i].BackColor=i==selected ? Crimson : Canvas;
            }
            views[selected].BringToFront();
        };
        for(int i=0;i<tabs.Length;i++) {
            int index=i;
            tabs[i]=new ThemedButton { Text=titles[i], AutoSize=true, Margin=new Padding(0,0,4,0) };
            StyleButton(tabs[i],false); tabs[i].Click+=delegate {select(index);}; nav.Controls.Add(tabs[i]);
        }
        select(0);
        var preview = previewCard; overview.Controls.Add(preview);
        preview.Controls.Add(feed);
        localTarget.ForeColor=CockpitDisplay.Mint;
        localTarget.MaximumSize=new Size(480,0);
        localTarget.Visible=false;
        preview.Controls.Add(localTarget);
        UpdateFeedBadge(GameFeedStatus.State.Checking);
        preview.Controls.Add(readings);
        preview.Controls.Add(feedSetup);
        var setupInstructions=LabelLine(GameSetup);
        setupInstructions.MaximumSize=new Size(500,0);
        feedSetup.Controls.Add(setupInstructions);
        var openGameAccount=new ThemedButton {Text="Enter game passphrase",AutoSize=true};
        StyleButton(openGameAccount,true);
        openGameAccount.Click+=delegate {select(2);passphraseInput.Focus();};
        feedSetup.Controls.Add(openGameAccount);
        feedSetup.Visible=false;
        readings.Visible=false;
        feedSetup.SizeChanged+=delegate {
            setupInstructions.MaximumSize=new Size(Math.Max(100,feedSetup.ClientSize.Width-feedSetup.Padding.Horizontal),0);
        };

        ship.Font=new Font("Bahnschrift SemiCondensed",21,FontStyle.Bold);
        readings.Controls.Add(ship,0,0); context.ForeColor=Muted; readings.Controls.Add(context,0,1);
        signal.ForeColor=Color.LightCoral; signal.Visible=false; readings.Controls.Add(signal,0,2);
        health.ForeColor=CockpitDisplay.Mint;
        hullReading.ForeColor=Color.FromArgb(241,197,123);
        shieldReading.ForeColor=Color.FromArgb(126,199,241);
        faceReading.ForeColor=Muted;
        hullMetric=Metric("Ship health",hullReading,hullGauge);
        shieldMetric=Metric("Shield charge",shieldReading,shieldGauge);
        readings.Controls.Add(hullMetric,0,3);
        readings.Controls.Add(shieldMetric,0,4);
        readings.Controls.Add(faceReading,0,5);
        playerHealthMetric=Metric("Player health",health,gauge);
        readings.Controls.Add(playerHealthMetric,0,6);
        hullMetric.Visible=shieldMetric.Visible=faceReading.Visible=false;
        indicators.Margin=new Padding(0,10,0,4);
        foreach(var light in lights) {
            light.Padding=new Padding(9,3,9,3); light.Margin=new Padding(0,0,5,0); light.BorderStyle=BorderStyle.FixedSingle;
            indicators.Controls.Add(light);
        }
        indicators.Visible=false; readings.Controls.Add(indicators,0,7); readings.Controls.Add(detail,0,8);
        readings.Controls.Add(travel,0,9);
        var accountSections=Column(); accountPage.Controls.Add(accountSections);
        var identity=Card("Wyvern account"); accountSections.Controls.Add(identity); identity.Controls.Add(account);
        var gameSettings=Card("Star Citizen 5.0 game feed"); accountSections.Controls.Add(gameSettings);
        var updates=Card("Client updates"); accountSections.Controls.Add(updates);
        var versionLabel=LabelLine("Installed v"+ReleaseUpdates.Current+"  |  Includes previews from GitHub");
        versionLabel.ForeColor=Muted;
        updates.Controls.Add(versionLabel);
        var check=new ThemedButton { Text="Check for updates",AutoSize=true };
        StyleButton(check,false);
        updates.Controls.Add(check);
        var download=new ThemedButton { Text="Download setup",AutoSize=true,Visible=false };
        StyleButton(download,true);
        updates.Controls.Add(download);
        var updateNote=LabelLine("");
        updateNote.Visible=false;
        updates.Controls.Add(updateNote);
        updates.SizeChanged+=delegate {
            updateNote.MaximumSize=versionLabel.MaximumSize=new Size(Math.Max(100,updates.ClientSize.Width-updates.Padding.Horizontal),0);
        };
        Version available=null;
        check.Click+=async delegate {
            check.Enabled=false; download.Visible=false; available=null;
            updateNote.Visible=true; updateNote.ForeColor=Muted; updateNote.Text="Checking GitHub...";
            try {
                var latest=await ReleaseUpdates.Check();
                if (IsDisposed || Disposing) return;
                if (latest>ReleaseUpdates.Current) {
                    available=latest;
                    download.Text="Download v"+latest+" setup";
                    download.Visible=true;
                    updateNote.Text="Download Wyvern-Telemetry-Setup.exe (unsigned). Stop sharing, close Wyvern Telemetry, run the installer and choose Update to keep your settings.";
                } else {
                    updateNote.Text="Up to date"; updateNote.ForeColor=CockpitDisplay.Mint;
                }
            } catch (Exception) {
                if (IsDisposed || Disposing) return;
                updateNote.Text="Could not check GitHub. Try again later."; updateNote.ForeColor=Color.LightCoral;
            } finally { if (!check.IsDisposed) check.Enabled=true; }
        };
        download.Click+=delegate {
            if (available==null || available<=ReleaseUpdates.Current) return;
            try { Process.Start(new ProcessStartInfo(ReleaseUpdates.Download(available)) {UseShellExecute=true}); }
            catch (System.ComponentModel.Win32Exception) { updateNote.Text="Could not open your browser. Try downloading from GitHub Releases."; }
        };
        var live=Column(); live.BackColor=Canvas; live.Padding=new Padding(0,8,0,0); layout.Controls.Add(live);

        identity.Controls.Add(EntryRow(token,connect));
        identity.Controls.Add(firstToken);
        StyleButton(personal,false);
        identity.Controls.Add(personal);
        personal.Click += delegate {
            if (!connected || verifying || personalPage==null) return;
            try { Process.Start(new ProcessStartInfo(personalPage.AbsoluteUri) {UseShellExecute=true}); }
            catch (System.ComponentModel.Win32Exception) { MessageBox.Show("Could not open your default browser."); }
        };
        var gameNote = LabelLine(GameSetup + " Paste it below and choose Use passphrase.");
        gameNote.ForeColor=Muted;
        gameSettings.SizeChanged+=delegate {
            gameNote.MaximumSize=new Size(Math.Max(80,gameSettings.ClientSize.Width-gameSettings.Padding.Horizontal),0);
        };
        gameSettings.Controls.Add(gameNote);
        StyleButton(applyPassphrase,true);
        StyleButton(clearPassphrase,false);
        gameSettings.Controls.Add(EntryRow(passphraseInput,applyPassphrase,clearPassphrase));
        rememberPassphrase.ForeColor=Ink;
        gameSettings.Controls.Add(rememberPassphrase);
        gameSettings.Controls.Add(passphraseStatus);
        try {
            gamePassphrase=GameFeedStatus.ReadPassphrase();
            rememberPassphrase.Checked=passphraseRemembered=gamePassphrase.Length>0;
        } catch (Exception ex) {
            if (!(ex is IOException || ex is UnauthorizedAccessException || ex is System.Security.SecurityException ||
                ex is System.Security.Cryptography.CryptographicException)) throw;
            passphraseStorageError=true;
        }
        UpdatePassphraseStatus();
        rememberPassphrase.CheckedChanged += delegate { if (gamePassphrase.Length>0) RememberGamePassphrase(); };
        passphraseInput.TextChanged += delegate { Buttons(); };
        applyPassphrase.Click += delegate {
            string value=passphraseInput.Text;
            if (!System.Text.RegularExpressions.Regex.IsMatch(value,@"\A[ -~]{1,128}\z") || value != value.Trim()) {
                SetBadge(passphraseStatus,"!","Use printable ASCII with no leading or trailing spaces",BadgeTone.Error);
                return;
            }
            gamePassphrase=value;
            RememberGamePassphrase();
            passphraseInput.Clear();
            RefreshGamePassphrase();
        };
        clearPassphrase.Click += delegate {
            gamePassphrase="";
            RememberGamePassphrase();
            passphraseInput.Clear();
            RefreshGamePassphrase();
        };
        sharingError.Visible=false; sharingError.ForeColor=Color.LightCoral; live.Controls.Add(sharingError);
        toggle.Anchor = AnchorStyles.Left; live.Controls.Add(toggle);
        token.TextChanged += delegate { Buttons(); };
        connect.Click += async delegate { await Verify(true); };
        toggle.Click += async delegate {
            if (running) { StopSharing(); return; }
            if (!connected) {
                select(2); token.Focus();
                account.Text = "Paste your My Telemetry token and choose Save token.";
                return;
            }
            if (!hasFeed) {
                select(0);
                if (gameAuthRejected || gamePassphrase.Length==0) { select(2); passphraseInput.Focus(); return; }
                showFeedSetup=!showFeedSetup;
                feedSetup.Visible=showFeedSetup;
                Buttons();
                return;
            }
            await Share();
        };
        previewTimer.Tick += async delegate {
            if(DateTime.UtcNow>=targetExpires) localTarget.Visible=false;
            if (running && lastReceipt.HasValue && DateTimeOffset.UtcNow-lastReceipt.Value>=TimeSpan.FromSeconds(30)) {
                ClearReading(); Buttons();
            } else await Preview();
        };
        accountTimer.Tick += async delegate { await CheckIdleToken(); };
        Shown += async delegate { accountTimer.Start(); previewTimer.Start(); var firstReading = Preview(); await Verify(false); await firstReading; };
        FormClosing += delegate(object sender, FormClosingEventArgs e) {
            closing = true;
            accountTimer.Stop();
            previewTimer.Stop();
            if (running) { e.Cancel = true; StopSharing(); }
        };
        FormClosed += delegate { tips.Dispose(); previewTimer.Dispose(); accountTimer.Dispose(); stopSignal.Dispose(); };
        Buttons();
    }

    void Buttons() {
        SetBadge(tokenStatus, verifying ? "⋯" : connected ? "✓" : "○",
            verifying ? "Checking account" : connected ? "Account connected" : "Account disconnected",
            verifying ? BadgeTone.Waiting : connected ? BadgeTone.Good : BadgeTone.Neutral);
        personal.Visible = connected && personalPage!=null;
        personal.Enabled = !verifying;
        firstToken.Visible = !verifying && !connected;
        connect.Enabled = !running && !verifying && token.TextLength > 0;
        token.ReadOnly=running || verifying;
        passphraseInput.ReadOnly=running;
        token.TabStop=!token.ReadOnly;
        passphraseInput.TabStop=!passphraseInput.ReadOnly;
        rememberPassphrase.Enabled=!running;
        applyPassphrase.Enabled=!running && passphraseInput.TextLength>0;
        clearPassphrase.Enabled=!running && (gamePassphrase.Length>0 || passphraseStorageError);
        toggle.Enabled = !closing && (running ? !stopping : !verifying);
        bool fresh = lastReceipt.HasValue && DateTimeOffset.UtcNow-lastReceipt.Value < TimeSpan.FromSeconds(30);
        tabs[1].Text=running ? "Shared fields" : "Local fields";
        previewCard.Controls[0].Text=!running ? "Upload preview" : fresh ? "Shared telemetry" : "Awaiting server";
        toggle.Text = running ? (stopping ? "Stopping..." : !lastReceipt.HasValue ? "Starting… Cancel" :
            fresh ? "●  Stop sharing" : "Stop sharing (awaiting receipt)") : verifying ? "Checking token..." :
            !connected ? "Connect account" : !hasFeed ? ((gameAuthRejected || gamePassphrase.Length==0) ? "Set game passphrase" : showFeedSetup ? "Hide feed setup" : "Set up game feed") : "Start sharing";
        toggle.BackColor = running && fresh && !stopping ? Color.FromArgb(16,95,67) : Crimson;
        toggle.AccessibleDescription = running && lastReceipt.HasValue ?
            (fresh ? "Live. " : "Awaiting receipt. ") + "Last server acknowledgment " + lastReceipt.Value.ToLocalTime().ToString("T") : toggle.Text;
    }

    enum BadgeTone { Neutral, Good, Waiting, Error }

    static void SetBadge(Label label, string icon, string text, BadgeTone tone) {
        string display=icon+"   "+text;
        label.Anchor=AnchorStyles.Left;
        label.AccessibleName=text;
        label.Padding=new Padding(8,4,8,4);
        label.MinimumSize=new Size(TextRenderer.MeasureText(display,label.Font).Width+label.Padding.Horizontal+4,0);
        label.Text=display;
        switch(tone) {
            case BadgeTone.Good:
                label.ForeColor=CockpitDisplay.Mint; label.BackColor=Color.FromArgb(23,58,47); break;
            case BadgeTone.Waiting:
                label.ForeColor=Color.FromArgb(255,220,153); label.BackColor=Color.FromArgb(63,49,30); break;
            case BadgeTone.Error:
                label.ForeColor=Color.FromArgb(255,182,182); label.BackColor=Color.FromArgb(66,34,38); break;
            default:
                label.ForeColor=Muted; label.BackColor=Canvas; break;
        }
    }

    void UpdateFeedBadge(GameFeedStatus.State status) {
        switch(status) {
            case GameFeedStatus.State.Live: SetBadge(feed,"✓","gRPC connected",BadgeTone.Good); break;
            case GameFeedStatus.State.Waiting: SetBadge(feed,"⋯","gRPC waiting for readings",BadgeTone.Waiting); break;
            case GameFeedStatus.State.Error: SetBadge(feed,"!","gRPC preview unavailable",BadgeTone.Error); break;
            case GameFeedStatus.State.Offline: SetBadge(feed,"○","gRPC offline · Game closed",BadgeTone.Neutral); break;
            default: SetBadge(feed,"⋯","Checking gRPC",BadgeTone.Waiting); break;
        }
    }

    async Task<int> Run(string exe, string args, string input, Action<string> output, Action<string> errors, bool includeGameLog = false) {
        var info = new ProcessStartInfo(exe,args) { WorkingDirectory = root, UseShellExecute = false,
            CreateNoWindow = true, RedirectStandardInput = true, RedirectStandardOutput = true, RedirectStandardError = true };
        info.EnvironmentVariables.Remove("NODE_OPTIONS");
        info.EnvironmentVariables.Remove("NODE_PATH");
        if (includeGameLog) GameFeedStatus.SetLogContext(info);
        using (var child = Process.Start(info)) {
            var stderr = child.StandardError.ReadToEndAsync();
            try {
                if (input != null) await child.StandardInput.WriteLineAsync(input);
                child.StandardInput.Close();
                string line;
                while ((line = await child.StandardOutput.ReadLineAsync()) != null) {
                    if (!IsDisposed && output != null) output(line);
                }
                var message = await stderr;
                if (errors != null) errors(message);
                await Task.Run((Action)child.WaitForExit);
                return child.ExitCode;
            } finally { if (!child.HasExited) child.Kill(); }
        }
    }

    Task<int> Sender(string action, string input, Action<string> output, Action<string> errors) {
        string shell = Path.Combine(Environment.SystemDirectory, @"WindowsPowerShell\v1.0\powershell.exe");
        string script = Path.Combine(root, @"windows\Client-Token.ps1");
        string args = "-NoProfile -NonInteractive -ExecutionPolicy RemoteSigned -File \"" + script + "\" -Action " + action
            + " -DesktopParentId " + Process.GetCurrentProcess().Id + " -DesktopSession " + session
            + (action=="StreamCockpit" ? " -IncludeShieldFaces -IncludeKillCredit" : "");
#if WYVERN_RELEASE
        args += " -RequireBundledRuntime";
#endif
        return Run(shell,args,input,output,errors);
    }

    static Uri PersonalPage(string line) {
        if (!line.StartsWith("Website ",StringComparison.Ordinal)) return null;
        Uri origin;
        if (!Uri.TryCreate(line.Substring(8),UriKind.Absolute,out origin) ||
            origin.Scheme!=Uri.UriSchemeHttps || origin.HostNameType!=UriHostNameType.Dns ||
            !origin.IsDefaultPort || origin.UserInfo.Length!=0 ||
            origin.GetLeftPart(UriPartial.Authority)!=line.Substring(8)) return null;
        return new Uri(origin,"/personal");
    }

    void NotifyTokenRejected() {
        personalPage=null;
        connected = false;
        account.ForeColor = Color.FromArgb(245,207,131);
        account.Text = "Your saved token is no longer accepted. If you revoked or rotated it, open My Telemetry and paste a new token here.";
        ShowSharingError("Token rejected. Open Account to reconnect.");
        Buttons();
    }

    async Task CheckIdleToken() {
        if (!connected || running || verifying || closing || checkingSavedToken) return;
        int revision = accountRevision;
        checkingSavedToken = true;
        try {
            int result = await Sender("Check",null,null,null);
            if (!closing && revision == accountRevision && result == TokenRejected) NotifyTokenRejected();
        } catch (System.ComponentModel.Win32Exception) {
            // A failed background launch provides no information about token validity.
        } catch (IOException) {
            // Retry transient process I/O failures on the next idle check.
        } finally { checkingSavedToken = false; }
    }

    async Task Verify(bool save) {
        if (verifying || running) return;
        accountRevision++;
        verifying = true;
        string value = save ? token.Text.Trim() : null;
        token.Clear();
        Buttons();
        account.ForeColor = Ink;
        account.Text = "Verifying token...";
        try {
            Uri page=null;
            int result = await Sender(save ? "Connect" : "Check",value,line => {
                if (line.StartsWith("Website ",StringComparison.Ordinal)) page=PersonalPage(line);
            },null);
            personalPage=result==0 ? page : null;
            if (closing) return;
            connected = result == 0;
            if (result == 25 || result == 26) {
                account.ForeColor = Color.FromArgb(245,207,131);
                account.Text = result == 26 ? "This site still issues older tokens. Use a compatible build until the site is updated."
                    : "Invalid token or untrusted server. Copy the full token from My Telemetry.";
                return;
            }
            if (result == TokenRejected) {
                if (!save) NotifyTokenRejected();
                else {
                    account.ForeColor = Color.FromArgb(245,207,131);
                    account.Text = "Wyvern declined that token. Paste the current token from My Telemetry.";
                }
                return;
            }
            if (connected && save) ShowSharingError("");
            account.Text = connected ? (save ? "New token verified and saved." : "Connected with your saved token.") : "Token could not be verified. Check your connection or paste a token from My Telemetry.";
        } catch { connected = false; account.Text = "Could not open the Windows token client."; }
        finally { verifying = false; if (!IsDisposed) Buttons(); }
    }

    static object RatioPercent(object value) {
        if (value==null) return null;
        double ratio=Convert.ToDouble(value,CultureInfo.InvariantCulture);
        return ratio>=0 && ratio<=1 ? (object)(ratio*100) : null;
    }

    void RenderFrame(Dictionary<string,object> frame, System.Collections.IList faces = null) {
        fields.UpdateFrame(frame);
        RenderTravel(frame);
        Func<string,string> text = key => CockpitDisplay.Format(key,CockpitDisplay.Get(frame,key));
        string movement = text("movement_state"), model=text("ship_model"), state=text("ship_state");
        bool onFoot=movement=="on foot" || movement=="eva" || state=="on foot";
        bool aboard=hasFeed && !onFoot && (movement=="seated" || model!="Unavailable" || state=="in flight" || state=="landed");
        ship.Text=aboard && model!="Unavailable" ? model : hasFeed && movement!="Unavailable" ? movement : "Awaiting instruments";
        var parts = new List<string>();
        string locationKey=CockpitDisplay.Get(frame,"location_path")==null ? "location_label" : "location_path";
        foreach (string key in new[]{locationKey,aboard ? "crew_role" : "movement_state","ship_state"}) {
            string value=text(key);
            if(value!="Unavailable" && value!=ship.Text && !parts.Contains(value)) parts.Add(value);
        }
        context.Text=String.Join("   /   ",parts.ToArray()); context.Visible=parts.Count>0;
        string actor=text("actor_status");
        var playerHealth=CockpitDisplay.Get(frame,"player_health_pct");
        bool healthy=playerHealth!=null && Convert.ToDouble(playerHealth)>0;
        bool downed=actor=="downed" && !healthy || playerHealth!=null && Convert.ToDouble(playerHealth)==0;
        signal.Visible=hasFeed && !healthy && (actor=="dead" || (movement!="seated" && downed));
        signal.Text=actor=="dead" ? "Dead" : "Downed";
        string crewRole=text("crew_role");
        playerHealthMetric.Visible=playerHealth!=null && !(aboard && (crewRole=="pilot" || crewRole=="gunner"));
        health.Text=text("player_health_pct"); gauge.SetLevel(CockpitDisplay.Get(frame,"player_health_pct"));
        var hull=RatioPercent(CockpitDisplay.Get(frame,"vehicle_health_raw"));
        var shields=CockpitDisplay.Get(frame,"ship_shield_pct");
        hullMetric.Visible=aboard && hull!=null;
        shieldMetric.Visible=aboard && shields!=null;
        hullReading.Text=CockpitDisplay.Format("hull_pct",hull); hullGauge.SetLevel(hull);
        shieldReading.Text=CockpitDisplay.Format("ship_shield_pct",shields); shieldGauge.SetLevel(shields);
        var reportedFaces=new List<string>();
        if (aboard && faces!=null) {
            for(int i=0;i<faces.Count;i++) {
                string label=CockpitDisplay.ShieldFaceName(faces.Count,i);
                reportedFaces.Add(label+" "+CockpitDisplay.Format("shield_pct",faces[i]));
            }
        }
        faceReading.Visible=reportedFaces.Count>0;
        faceReading.Text=String.Join("  ·  ",reportedFaces.ToArray());
        string[] keys={"hit","missile"};
        indicators.Visible=aboard && (CockpitDisplay.Get(frame,"warning_hit")!=null || CockpitDisplay.Get(frame,"warning_missile")!=null);
        for(int i=0;i<keys.Length;i++) {
            string status=text("warning_"+keys[i]); var light=lights[i];
            light.Visible=status!="Unavailable";
            light.BackColor=status=="nominal" ? Color.FromArgb(16,59,52) : status.StartsWith("minor") ?
                Color.FromArgb(255,223,136) : status.StartsWith("major") ? Color.FromArgb(166,35,52) : Canvas;
            light.ForeColor=status=="nominal" ? CockpitDisplay.Mint : status.StartsWith("minor") ? Canvas : status=="Unavailable" ? Muted : Ink;
            light.BorderStyle=status.Contains("flashing") ? BorderStyle.Fixed3D : BorderStyle.FixedSingle;
            light.AccessibleDescription=keys[i]+" indicator: "+status;
            tips.SetToolTip(light,light.AccessibleDescription);
        }
        parts.Clear();
        if(aboard){
            string[] metrics={"landing_gear","hydrogen_fuel_pct","master_mode"};
            string[] labels={"Gear","Hydrogen","Mode"};
            for(int i=0;i<metrics.Length;i++) if(CockpitDisplay.Get(frame,metrics[i])!=null) parts.Add(labels[i]+"  "+text(metrics[i]));
        }
        detail.Text=String.Join("    /    ",parts.ToArray()); detail.Visible=parts.Count>0;
    }
    void ClearReading() {
        latest=null;
        hasFeed=false;
        readings.Visible=false;
        fields.UpdateFrame(null);
    }

    void RenderTravel(Dictionary<string,object> frame) {
        var state=CockpitDisplay.Get(frame,"quantum_state") as string;
        travel.Visible=state=="traveling";
        if (state!="traveling") { travel.Text=""; return; }
        var items=new List<string>{"IN QUANTUM"};
        var eta=CockpitDisplay.Get(frame,"quantum_eta_seconds");
        if (eta!=null) {
            int seconds=(int)Math.Round(Convert.ToDouble(eta));
            items.Add("ETA "+seconds/60+":"+(seconds%60).ToString("00"));
        }
        var distance=CockpitDisplay.Get(frame,"quantum_remaining_m");
        if (distance!=null) {
            double m=Convert.ToDouble(distance);
            items.Add(m>=1e9 ? (m/1e9).ToString("0.##")+" GM" : (m/1e6).ToString("0.##")+" MM");
        }
        var lines=new List<string>{String.Join("   ",items.ToArray())};
        string to=CockpitDisplay.Get(frame,"quantum_destination") as string;
        string from=CockpitDisplay.Get(frame,"quantum_origin") as string;
        if (!String.IsNullOrEmpty(to)) lines.Add("To     "+to);
        if (!String.IsNullOrEmpty(from)) lines.Add("From   "+from);
        travel.ForeColor=Color.FromArgb(126,199,241);
        travel.Text=String.Join(Environment.NewLine,lines.ToArray());
    }
    async void RefreshGamePassphrase() {
        gamePassphraseRevision++;
        gameAuthRejected=false;
        showFeedSetup=false;
        ClearReading();
        UpdatePassphraseStatus();
        Buttons();
        await Preview();
    }

    void RememberGamePassphrase() {
        try {
            GameFeedStatus.SavePassphrase(rememberPassphrase.Checked ? gamePassphrase : "");
            passphraseStorageError=false;
            passphraseRemembered=rememberPassphrase.Checked && gamePassphrase.Length>0;
        } catch (Exception ex) {
            if (!(ex is IOException || ex is UnauthorizedAccessException || ex is System.Security.SecurityException ||
                ex is System.Security.Cryptography.CryptographicException)) throw;
            passphraseStorageError=true;
        }
        UpdatePassphraseStatus();
    }

    void UpdatePassphraseStatus() {
        if (passphraseStorageError && !gameAuthRejected) {
            SetBadge(passphraseStatus,"!","Could not update the saved passphrase",BadgeTone.Error);
            return;
        }
        SetBadge(passphraseStatus,gameAuthRejected ? "!" : gamePassphrase.Length > 0 ? "✓" : "○",
            gameAuthRejected ? (gamePassphrase.Length > 0 ? "Passphrase declined · copy the current one from Star Citizen" : "Star Citizen requires a passphrase") :
            gamePassphrase.Length > 0 ? (passphraseRemembered ? "Passphrase saved on this PC" : "Passphrase set for this session") : "No passphrase set",
            gameAuthRejected ? BadgeTone.Error : gamePassphrase.Length > 0 ? BadgeTone.Good : BadgeTone.Neutral);
    }

    async Task Preview() {
        if (polling || closing || running) return;
        polling = true;
        int revision = gamePassphraseRevision;
        Buttons();
        try {
            if (gamePassphrase.Length==0) {
                ClearReading();
                SetBadge(feed,"!","Game passphrase required - Account",BadgeTone.Waiting);
                feedSetup.Visible=true;
                return;
            }
            string sample = null;
            string bundled = Path.Combine(root, @"runtime\node.exe");
#if !WYVERN_RELEASE
            if (!File.Exists(bundled)) bundled = "node.exe";
#endif
            if (await Run(bundled,"preview/game.mjs --passphrase-stdin --desktop-preview-faces",gamePassphrase,line => sample = line,null,includeGameLog:true) != 0)
                throw new InvalidDataException();
            if (revision != gamePassphraseRevision || running) return;
            var preview = new JavaScriptSerializer().Deserialize<Dictionary<string,object>>(sample);
            var frame = (Dictionary<string,object>)preview["reading"];
            hasFeed = (string)frame["source_state"] == "available";
            gameAuthRejected = (string)preview["reason"] == "game_passphrase_required_or_rejected";
            UpdatePassphraseStatus();
            latest = frame;
            var status = hasFeed ? GameFeedStatus.State.Live : await Task.Run((Func<GameFeedStatus.State>)GameFeedStatus.Read);
            if (closing || revision != gamePassphraseRevision) return;
            if (gameAuthRejected) SetBadge(feed,"!","Game passphrase required · Account",BadgeTone.Error);
            else UpdateFeedBadge(status);
            readings.Visible=hasFeed;
            feedSetup.Visible=showFeedSetup && !hasFeed;
            RenderFrame(frame,CockpitDisplay.Get(frame,"shield_faces_pct") as System.Collections.IList);
        } catch {
            hasFeed = false; latest = null;
            if (closing) return;
            UpdateFeedBadge(GameFeedStatus.State.Error);
            readings.Visible=false;
            feedSetup.Visible=showFeedSetup;
            RenderFrame(null);
        } finally {
            polling = false;
            if (!IsDisposed && !closing) {
                Buttons();
                if (revision != gamePassphraseRevision) BeginInvoke((Action)(async () => await Preview()));
            }
        }
    }

    void ShowSharingError(string message) {
        sharingError.Text=message; sharingError.Visible=message.Length>0;
    }

    void StopSharing() {
        if (stopping) return;
        stopping = true;
        stopSignal.Set();

        Buttons();
    }

    async Task Share() {
        if (!connected || !hasFeed || running) return;
        using (var dialog = new WyvernWindow { Text = "Share your telemetry?", StartPosition = FormStartPosition.CenterParent,
            ClientSize = new Size(550,440), MinimumSize = new Size(380,320), MinimizeBox = false, MaximizeBox = false }) {
            dialog.BackColor = Canvas; dialog.ForeColor = Ink; dialog.Font = Font;
            var frame = latest;
            var review = new CockpitDisplay.Fields();
            review.UpdateFrame(frame);
            var note = new Label { AutoSize = true, Dock = DockStyle.Fill, Padding = new Padding(8),
                Text = "Share these readings with authorized viewers on the Wyvern dashboard? Includes game-reported location, shard name and ID, active quantum jumps, shield faces when available, and ship losses, actor kills and destroyed ship classes from your game log. You can stop here or in My Telemetry." };
            var actions = Row(); actions.Dock = DockStyle.Bottom;
            var yes = new ThemedButton { Text = "Start sharing", DialogResult = DialogResult.OK, AutoSize = true };
            var no = new ThemedButton { Text = "Cancel", DialogResult = DialogResult.Cancel, AutoSize = true };
            StyleButton(no,false); StyleButton(yes,true);
            actions.Controls.Add(no); actions.Controls.Add(yes);
            var layout = Column();
            layout.AutoSize = false; layout.Dock = DockStyle.Fill; layout.Padding = new Padding(12);
            layout.RowStyles.Add(new RowStyle(SizeType.AutoSize));
            layout.RowStyles.Add(new RowStyle(SizeType.Percent,100));
            layout.RowStyles.Add(new RowStyle(SizeType.AutoSize));
            layout.Controls.Add(note); layout.Controls.Add(review); layout.Controls.Add(actions);
            dialog.Controls.Add(layout);
            dialog.AcceptButton = no; dialog.CancelButton = no;
            if (dialog.ShowDialog(this) != DialogResult.OK) return;
        }
        if (closing) return;
        if (!connected || !hasFeed) {
            ShowSharingError(!connected ? "Account disconnected during review. Reconnect before sharing." :
                "Game feed disconnected during review. Reconnect the feed and start again.");
            return;
        }
        accountRevision++;
        stopSignal.Reset();
        running = true; stopping = false;
        lastReceipt=null; ClearReading(); ShowSharingError("");
        Buttons();
        string error = "";
        try {
            while (polling && !stopping) await Task.Delay(50);
            if (stopping) return;
            int code = await Sender("StreamCockpit",gamePassphrase + "\r\nSTREAM COCKPIT",line => {
                const string localPrefix = "LocalTarget ";
                if (!stopping && line.StartsWith(localPrefix,StringComparison.Ordinal)) {
                    string model=line.Substring(localPrefix.Length).Replace('_',' ');
                    localTarget.Text="Target Neutralized"+(model.Length>0 ? " - "+model : "");
                    targetExpires=DateTime.UtcNow.AddSeconds(15);
                    localTarget.Visible=true;
                    return;
                }
                const string previewPrefix = "Accepted ";
                if (!stopping && line.StartsWith(previewPrefix,StringComparison.Ordinal)) {
                    latest = new JavaScriptSerializer().Deserialize<Dictionary<string,object>>(line.Substring(previewPrefix.Length));
                    lastReceipt=DateTimeOffset.UtcNow;
                    hasFeed = (string)latest["source_state"] == "available";
                    UpdateFeedBadge(hasFeed ? GameFeedStatus.State.Live : GameFeedStatus.State.Waiting);
                    readings.Visible=hasFeed;
                    feedSetup.Visible=showFeedSetup && !hasFeed;
                    RenderFrame(latest,CockpitDisplay.Get(latest,"shield_faces_pct") as System.Collections.IList);
                    Buttons();
                    return;
                }
                const string marker = " acknowledged at ";
                int split = line.IndexOf(marker,StringComparison.Ordinal);
                DateTimeOffset stamp;
                if (!stopping && line.StartsWith("Reading ") && split > 0 &&
                    DateTimeOffset.TryParse(line.Substring(split+marker.Length),out stamp))
                { lastReceipt=DateTimeOffset.UtcNow; Buttons(); }
            }, message => error = message);
            if (code == TokenRejected) NotifyTokenRejected();
            else if (code == GamePassphraseRejected) ShowSharingError("Game passphrase declined. Copy the current passphrase from Star Citizen and update it in Account.");
            else if (code == 0) ShowSharingError("");
            else if (error.Contains("HTTP 409")) ShowSharingError("Sharing ended. The run was stopped, replaced, or expired.");
            else if (error.Contains("HTTP 423")) ShowSharingError("Telemetry uploads are currently paused.");
            else if (error.Contains("HTTP 403")) ShowSharingError("Sharing denied. Check your Wyvern role.");
            else if (error.Contains("HTTP 400")) ShowSharingError("Wyvern rejected a telemetry reading (HTTP 400). Reopen the latest client and retry.");
            else if (error.Contains("HTTP 429")) ShowSharingError("Wyvern is receiving too many updates (HTTP 429). Wait a few seconds and retry.");
            else if (error.Contains("HTTP 503")) ShowSharingError("Wyvern intake is temporarily unavailable (HTTP 503). Try sharing again shortly.");
            else if (error.Contains("Cockpit feed stopped responding") || error.Contains("Could not open the cockpit feed") ||
                error.Contains("Could not prepare the cockpit snapshot"))
                ShowSharingError("The local game reader stopped. Check that Game Telemetry is still enabled, then retry sharing.");
            else if (error.Contains("Unexpected cockpit receipt"))
                ShowSharingError("Wyvern returned an unexpected sharing receipt. Check My Telemetry before trying again.");
            else ShowSharingError("Sender stopped. Check My Telemetry to confirm withdrawal. Unrefreshed readings expire after 30 seconds.");
        } catch { ShowSharingError("Could not run the sender. Check My Telemetry for any active reading."); }
        finally {
            running = stopping = false;
            localTarget.Visible=false; localTarget.Text="";
            ClearReading();
            Buttons();
            if (closing) Close();
        }
        if (!closing) await Preview();
    }

    [STAThread]
    static void Main() {
        TaskbarIdentity.RegisterProcess();
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
#if WYVERN_RELEASE
        try { ReleaseIntegrity.VerifyInstalledRelease(); }
        catch {
            MessageBox.Show("Wyvern Telemetry could not verify its installed files. Reinstall using the signed Wyvern setup wizard.",
                "Wyvern Telemetry", MessageBoxButtons.OK, MessageBoxIcon.Error);
            return;
        }
#endif
        using (var single = new Mutex(false, @"Local\WyvernTelemetryPilotUI")) {
            bool acquired;
            try { acquired = single.WaitOne(0); } catch (AbandonedMutexException) { acquired = true; }
            if (!acquired) { MessageBox.Show("Wyvern Telemetry is already open."); return; }
            try { Application.Run(new PilotApp()); } finally { single.ReleaseMutex(); }
        }
    }
}

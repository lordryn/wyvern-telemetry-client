using System;
using System.Collections.Generic;
using System.Drawing;
using System.Globalization;
using System.Windows.Forms;

internal static class CockpitDisplay
{
    internal static readonly Color Canvas = Color.FromArgb(18,22,29), Card = Color.FromArgb(28,34,44),
        Bright = Color.FromArgb(243,245,249), Muted = Color.FromArgb(182,194,212),
        Line = Color.FromArgb(64,77,96), Mint = Color.FromArgb(134,223,176);

    internal static object Get(Dictionary<string,object> data, string key) {
        object value;
        return data != null && data.TryGetValue(key,out value) ? value : null;
    }
    static readonly string[] ShieldDirections = {"Front","Rear","Left","Right"};
    internal static string ShieldFaceName(int count, int index) {
        if (count==1) return "Bubble";
        if (count==2 || count==4) return ShieldDirections[index];
        return "Face "+(index+1);
    }
    internal static string Format(string key, object value) {
        if (value == null) return "Unavailable";
        if (key=="shard_name" || key=="shard_id") return value.ToString();
        if (value is string) return value.ToString().Replace('_',' ');
        if (value is bool) return (bool)value ? "Yes" : "No";
        var faces=value as System.Collections.IList;
        if (key=="shield_faces_pct" && faces!=null) {
            var values=new List<string>();
            for (int i=0;i<faces.Count;i++) values.Add(ShieldFaceName(faces.Count,i)+" "+Format("shield_pct",faces[i]));
            return String.Join("  ·  ",values.ToArray());
        }
        double number=Convert.ToDouble(value,CultureInfo.InvariantCulture);
        if (key=="vehicle_health_raw" && number>=0 && number<=1) return (number*100).ToString("#,0.##")+"%";
        return number.ToString("#,0.##") +
            (key.EndsWith("_pct",StringComparison.Ordinal) ? "%" : "");
    }
    static string Group(string key) {
        if (key.StartsWith("warning_") || key == "target_class" || key == "vehicle_credits" || key == "ship_loss" || key == "kill_credits") return "Alerts";
        switch(key) {
            case "schema_version": case "sequence": case "source_state": return "Transmission";
            case "quantum_state": case "quantum_origin": case "quantum_destination":
            case "quantum_eta_seconds": case "quantum_remaining_m": return "Quantum travel";
            case "shard_name": case "shard_id": return "Transmission";
            case "server_fps": return "Performance";
            case "player_health_pct": case "movement_state": case "actor_status":
            case "crew_role": case "location_label": case "location_path":
            case "location_jurisdiction": case "location_armistice": return "Player";
        }
        if (key.Contains("shield") || key.Contains("fuel") || key.Contains("boost") || key.Contains("vehicle_health"))
            return "Ship systems";
        return "Flight";
    }
    static string Name(string key) {
        switch(key) {
            case "location_label": return "Location";
            case "location_path": return "Location hierarchy";
            case "location_jurisdiction": return "Jurisdiction";
            case "location_armistice": return "Armistice zone";
            case "actor_status": return "Last actor signal";
            case "ship_shield_pct": return "Shield charge";
            case "vehicle_health_raw": return "Ship health";
            case "shield_faces_pct": return "Shield faces";
            case "ship_speed_raw": return "Speed (raw)";
            case "warning_shields": return "Shield warning light";
            case "shard_name": return "Shard name";
            case "shard_id": return "Shard ID";
            case "target_class": return "Destroyed ship class";
            case "vehicle_credits": return "Player-owned ships destroyed";
            case "server_fps": return "Server FPS";
            case "kill_credits": return "Credited kills";
            case "ship_loss": return "Ship loss";
            case "quantum_state": return "Status";
            case "quantum_origin": return "Departure";
            case "quantum_destination": return "Destination";
            case "quantum_eta_seconds": return "ETA (s)";
            case "quantum_remaining_m": return "Remaining distance (m)";
            case "vtol": return "VTOL";
        }
        string name = key.Replace("_pct","").Replace("_raw"," (raw)").Replace('_',' ');
        return char.ToUpperInvariant(name[0])+name.Substring(1);
    }

    internal sealed class Fields : DataGridView
    {
        readonly Dictionary<string,DataGridViewRow> values = new Dictionary<string,DataGridViewRow>();
        static readonly string[] groups = {"Player","Flight","Quantum travel","Ship systems","Alerts","Performance","Transmission"};
        public Fields() {
            Dock = DockStyle.Fill; ReadOnly = true; MultiSelect = false;
            AllowUserToAddRows = AllowUserToDeleteRows = AllowUserToResizeRows = AllowUserToResizeColumns = false;
            RowHeadersVisible = ColumnHeadersVisible = false;
            BorderStyle = BorderStyle.None; BackgroundColor = Canvas; GridColor = Line;
            CellBorderStyle = DataGridViewCellBorderStyle.SingleHorizontal;
            SelectionMode = DataGridViewSelectionMode.FullRowSelect;
            AutoSizeColumnsMode = DataGridViewAutoSizeColumnsMode.Fill;
            DefaultCellStyle = new DataGridViewCellStyle { BackColor=Card, ForeColor=Bright,
                SelectionBackColor=Line, SelectionForeColor=Bright, Padding=new Padding(8,2,6,2),
                WrapMode=DataGridViewTriState.True };
            AutoSizeRowsMode = DataGridViewAutoSizeRowsMode.AllCells;
            Columns.Add("field","Field"); Columns.Add("value","Reading");
            Columns[0].FillWeight=52; Columns[1].FillWeight=48;
            AccessibleName="Telemetry fields"; DoubleBuffered=true;
        }
        public void UpdateFrame(Dictionary<string,object> reading) {
            var frame = new Dictionary<string,object>();
            if (reading!=null) foreach (var field in reading) {
                if (field.Value!=null && field.Key!="schema_version" && field.Key!="sequence" && field.Key!="source_state")
                    frame.Add(field.Key,field.Value);
            }
            if (frame.Count==0) {
                Rows.Clear(); values.Clear();
                Rows.Add("No readings", "");
                ClearSelection();
                return;
            }
            bool rebuild = values.Count != frame.Count;
            foreach (string key in frame.Keys) if (!values.ContainsKey(key)) rebuild=true;
            if (rebuild) {
                int scroll=FirstDisplayedScrollingRowIndex;
                Rows.Clear(); values.Clear();
                foreach(string group in groups) {
                    bool first=true;
                    foreach(string key in frame.Keys) {
                        if (Group(key)!=group) continue;
                        if (first) {
                            var header=Rows[Rows.Add(group.ToUpperInvariant(),"")];
                            header.DefaultCellStyle.BackColor=Canvas; header.DefaultCellStyle.ForeColor=Mint;
                            first=false;
                        }
                        values.Add(key,Rows[Rows.Add(Name(key),"")]);
                    }
                }
                ClearSelection();
                if (scroll>0 && Visible && Rows.Count>0) FirstDisplayedScrollingRowIndex=Math.Min(scroll,Rows.Count-1);
            }
            foreach(var field in frame) {
                var cell=values[field.Key].Cells[1];
                string value=Format(field.Key,field.Value);
                if (!Equals(cell.Value,value)) cell.Value=value;
                cell.Style.ForeColor=field.Value==null ? Muted : Bright;
            }
        }
    }
    internal sealed class HealthBar : Control
    {
        double? level;
        readonly Color healthy;
        public HealthBar() : this("Player health",Mint) {}
        public HealthBar(string label, Color color) {
            Height=10; Dock=DockStyle.Top; DoubleBuffered=true; AccessibleName=label; healthy=color;
        }
        public void SetLevel(object value) {
            level=value==null ? (double?)null : Convert.ToDouble(value,CultureInfo.InvariantCulture);
            AccessibleDescription=Format("player_health_pct",value); Invalidate();
        }
        protected override void OnPaint(PaintEventArgs e) {
            using(var empty=new SolidBrush(Line))
            using(var fill=new SolidBrush(level <= 25 ? Color.LightCoral : healthy)) {
                for(int i=0;i<10;i++) {
                    int x=i*Width/10, width=Math.Max(0,(i+1)*Width/10-x-2);
                    e.Graphics.FillRectangle(empty,x,0,width,Height);
                    if(level.HasValue) e.Graphics.FillRectangle(fill,x,0,(float)(width*Math.Max(0,Math.Min(1,level.Value/10-i))),Height);
                }
            }
        }
    }
}

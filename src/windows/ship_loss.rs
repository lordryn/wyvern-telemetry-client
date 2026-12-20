use chrono::{DateTime, Duration as ChronoDuration, NaiveDateTime, Utc};
use regex::Regex;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

#[derive(Debug, Clone)]
pub struct LossRecord {
    pub time: DateTime<Utc>,
    pub vehicle: String,
    pub kind: String,
}

#[derive(Debug, Clone)]
pub struct ShipLossCursor {
    pub path: Option<PathBuf>,
    pub offset: u64,
    pub created: Option<SystemTime>,
    pub records: Vec<LossRecord>,
    pub kill_enabled: bool,
    pub kill_credits: u32,
    pub vehicle_credits: u32,
    pub target_class: Option<String>,
    pub kill_seen: HashMap<String, DateTime<Utc>>,
    pub kill_local_id: String,
    pub kill_local_handle: String,
    pub local_death_at: Option<DateTime<Utc>>,
    pub local_death_pending: bool,
    pub local_down_at: Option<DateTime<Utc>>,
    pub actor_initialized_at: Option<DateTime<Utc>>,
}

impl ShipLossCursor {
    pub fn new(path: Option<PathBuf>) -> Self {
        let (offset, created) = path
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok())
            .map(|m| (m.len(), m.created().ok()))
            .unwrap_or((0, None));
        Self {
            path,
            offset,
            created,
            records: Vec::new(),
            kill_enabled: false,
            kill_credits: 0,
            vehicle_credits: 0,
            target_class: None,
            kill_seen: HashMap::new(),
            kill_local_id: String::new(),
            kill_local_handle: String::new(),
            local_death_at: None,
            local_death_pending: false,
            local_down_at: None,
            actor_initialized_at: None,
        }
    }
}

fn open_shared_log(path: &Path) -> std::io::Result<File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1 | 2 | 4) // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE
            .open(path)
    }
    #[cfg(not(windows))]
    {
        File::open(path)
    }
}

fn parse_flexible_utc(stamp: &str) -> Option<DateTime<Utc>> {
    // Matches 'yyyy-MM-ddTHH:mm:ss.FFFFFFFZ' or 'yyyy-MM-ddTHH:mm:ssZ'
    let core = stamp.strip_suffix('Z')?;
    if let Some((dt_part, frac_part)) = core.split_once('.') {
        if frac_part.is_empty() || frac_part.len() > 7 || !frac_part.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let naive = NaiveDateTime::parse_from_str(dt_part, "%Y-%m-%dT%H:%M:%S").ok()?;
        let nanos_padded = format!("{frac_part:0<9}");
        let nanos = nanos_padded.parse::<u32>().ok()?;
        let with_nanos = naive.and_utc() + ChronoDuration::nanoseconds(i64::from(nanos));
        Some(with_nanos)
    } else {
        let naive = NaiveDateTime::parse_from_str(core, "%Y-%m-%dT%H:%M:%S").ok()?;
        Some(naive.and_utc())
    }
}

fn parse_exact_millis_utc(stamp: &str) -> Option<DateTime<Utc>> {
    // Matches 'yyyy-MM-ddTHH:mm:ss.fffZ' (exact 3 millisecond digits)
    let core = stamp.strip_suffix('Z')?;
    let (dt_part, frac_part) = core.split_once('.')?;
    if frac_part.len() != 3 || !frac_part.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let naive = NaiveDateTime::parse_from_str(dt_part, "%Y-%m-%dT%H:%M:%S").ok()?;
    let millis = frac_part.parse::<i64>().ok()?;
    Some(naive.and_utc() + ChronoDuration::milliseconds(millis))
}

fn dotnet_ticks(dt: DateTime<Utc>) -> i64 {
    // .NET DateTime.Ticks: 100-ns intervals since 0001-01-01T00:00:00Z
    const UNIX_EPOCH_TICKS: i64 = 621_355_968_000_000_000;
    UNIX_EPOCH_TICKS
        + dt.timestamp() * 10_000_000
        + i64::from(dt.timestamp_subsec_nanos() / 100)
}

pub fn update_kill_identity(cursor: &mut ShipLossCursor, line: &str) {
    static BIND_RE: OnceLock<Regex> = OnceLock::new();
    static LOGIN_RE: OnceLock<Regex> = OnceLock::new();
    let bind_re = BIND_RE.get_or_init(|| {
        Regex::new(r"^<[^>]+> \[Notice\] <Bind Change Layout Player>[^\r\n]{0,160}\bentityId=(\d{8,})\b")
            .expect("bind regex")
    });
    let login_re = LOGIN_RE.get_or_init(|| {
        Regex::new(r"^<[^>]+> \[Notice\] [^\r\n]{0,160}User Login Success - Handle\[([^\]\r\n]{1,96})\]")
            .expect("login regex")
    });

    if let Some(caps) = bind_re.captures(line) {
        cursor.kill_local_id = caps[1].to_string();
    } else if let Some(caps) = login_re.captures(line) {
        cursor.kill_local_handle = caps[1].to_string();
    }
}

pub fn enable_kill_credit(cursor: &mut ShipLossCursor) {
    if cursor.created.is_none() {
        return;
    }
    let Some(ref path) = cursor.path else {
        return;
    };
    let Ok(mut file) = open_shared_log(path) else {
        return;
    };
    let Ok(meta) = file.metadata() else {
        return;
    };
    let to_read = usize::try_from(meta.len().min(262_144)).unwrap_or(262_144);
    if to_read == 0 {
        return;
    }
    let mut bytes = vec![0u8; to_read];
    let Ok(count) = file.read(&mut bytes) else {
        return;
    };
    if count == 0 {
        return;
    }
    let Some(last_nl) = bytes[..count].iter().rposition(|&b| b == b'\n') else {
        return;
    };
    let header = String::from_utf8_lossy(&bytes[..=last_nl]);
    for raw in header.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        update_kill_identity(cursor, line);
    }
    cursor.kill_enabled = true;
}

fn is_valid_target_class(model: &str) -> bool {
    static CLASS_RE: OnceLock<Regex> = OnceLock::new();
    static TRAILING_ID_RE: OnceLock<Regex> = OnceLock::new();
    let class_re = CLASS_RE.get_or_init(|| {
        Regex::new(r"\A[A-Za-z][A-Za-z0-9_]{0,79}\z").expect("target class regex")
    });
    let trailing_re = TRAILING_ID_RE
        .get_or_init(|| Regex::new(r"_[0-9]{8,}\z").expect("trailing instance id regex"));
    class_re.is_match(model) && !trailing_re.is_match(model)
}

pub fn read_kill_credits_from_lines<S: AsRef<str>>(
    cursor: &mut ShipLossCursor,
    lines: &[S],
    now: DateTime<Utc>,
) {
    static VEH_RE: OnceLock<Regex> = OnceLock::new();
    static ARENA_RE: OnceLock<Regex> = OnceLock::new();
    static ACTOR_RE: OnceLock<Regex> = OnceLock::new();

    let veh_re = VEH_RE.get_or_init(|| {
        Regex::new(
            r"^<(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d{1,7})?Z)> \[Notice\] <Vehicle Destroyed> Vehicle '[^'\r\n]{1,240}' \[([1-9]\d*)\] class '(?P<model>[^'\r\n]{1,128})' \(owner player \[([1-9]\d{7,19})\], driver \[(\d+)\]\) destroyed: reason \[(?:Combat|SelfDestruct)\] level \[[01]\] -> \[2\] flags \[\d+\] killer '[^'\r\n]{1,160}' \[(\d+)\] authority \[\d+\]",
        )
        .expect("vehicle credit regex")
    });
    let arena_re = ARENA_RE.get_or_init(|| {
        Regex::new(
            r"\A<(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d{1,7})?Z)> \[Notice\] <\[EASpawn\] ScheduleRespawn> \[EASpawn\]\[EASpawn::CRespawnScheduler::ScheduleRespawn\] player:([^\s]{1,128}) id:(\d+) reason:OnPlayerDeath scheduleSpawnType:[A-Za-z][A-Za-z0-9_]* \[Team_CGP5\]\[EA\]\z",
        )
        .expect("arena death regex")
    });
    let actor_re = ACTOR_RE.get_or_init(|| {
        Regex::new(
            r"^<(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d{1,7})?Z)> \[Notice\] <Actor Death>\s+CActor::Kill:\s*'([^'\r\n]{1,128})'\s*\[(\d+)\]\s*in zone\s+'[^'\r\n]{1,240}'\s+killed by\s+'([^'\r\n]{1,128})'\s*\[(\d+)\]\s+using\s*'[^'\r\n]*'",
        )
        .expect("actor death regex")
    });

    let cutoff = now - ChronoDuration::seconds(20);
    let upper = now + ChronoDuration::seconds(2);
    cursor.kill_seen.retain(|_, &mut t| t >= cutoff);

    for raw in lines {
        let line = raw.as_ref();
        update_kill_identity(cursor, line);

        if let Some(caps) = veh_re.captures(line) {
            let stamp = &caps[1];
            let ship_id = &caps[2];
            let model = &caps["model"];
            let owner_id = &caps[4];
            let driver_id = &caps[5];
            let killer_id = &caps[6];

            if cursor.kill_local_id.is_empty()
                || killer_id != cursor.kill_local_id
                || owner_id == cursor.kill_local_id
                || driver_id == cursor.kill_local_id
            {
                continue;
            }
            let event_key = format!("vehicle:{ship_id}");
            if cursor.kill_seen.contains_key(&event_key) || cursor.kill_seen.len() >= 256 {
                continue;
            }
            let Some(time) = parse_flexible_utc(stamp) else {
                continue;
            };
            if time < cutoff || time > upper {
                continue;
            }
            cursor.kill_seen.insert(event_key, time);
            cursor.target_class = Some(if is_valid_target_class(model) {
                model.to_string()
            } else {
                String::new()
            });
            cursor.vehicle_credits += 1;
            continue;
        }

        let (arena_death, stamp, victim, victim_id, killer, killer_id) =
            if let Some(caps) = arena_re.captures(line) {
                (
                    true,
                    caps.get(1).unwrap().as_str(),
                    caps.get(2).unwrap().as_str(),
                    caps.get(3).unwrap().as_str(),
                    None,
                    None,
                )
            } else if let Some(caps) = actor_re.captures(line) {
                (
                    false,
                    caps.get(1).unwrap().as_str(),
                    caps.get(2).unwrap().as_str(),
                    caps.get(3).unwrap().as_str(),
                    Some(caps.get(4).unwrap().as_str()),
                    Some(caps.get(5).unwrap().as_str()),
                )
            } else {
                continue;
            };

        let Some(time) = parse_flexible_utc(stamp) else {
            continue;
        };
        if time < cutoff || time > upper {
            continue;
        }

        let local_id = &cursor.kill_local_id;
        let local_name = &cursor.kill_local_handle;
        let mut local_victim = (!local_id.is_empty() && victim_id == local_id)
            || (!local_name.is_empty() && victim.eq_ignore_ascii_case(local_name));
        if arena_death && !local_name.is_empty() {
            local_victim = victim.eq_ignore_ascii_case(local_name);
        }
        let local_killer = !arena_death
            && ((!local_id.is_empty() && killer_id == Some(local_id.as_str()))
                || (!local_name.is_empty()
                    && killer.is_some_and(|k| k.eq_ignore_ascii_case(local_name))));

        if !local_victim && !local_killer {
            continue;
        }

        let event_key = format!("{}:{}", dotnet_ticks(time), victim_id);
        if cursor.kill_seen.contains_key(&event_key) || cursor.kill_seen.len() >= 256 {
            continue;
        }
        cursor.kill_seen.insert(event_key, time);
        if local_victim {
            cursor.local_death_at = Some(time);
            cursor.local_death_pending = true;
        } else if Some(victim_id) != killer_id {
            cursor.kill_credits += 1;
        }
    }
}

pub fn read_local_actor_initialization<S: AsRef<str>>(
    cursor: &mut ShipLossCursor,
    lines: &[S],
    now: DateTime<Utc>,
) {
    static INIT_RE: OnceLock<Regex> = OnceLock::new();
    let init_re = INIT_RE.get_or_init(|| {
        Regex::new(
            r"\A<(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z)> \[Notice\] <Initializing Game Telemetry> Initializing game telemetry component of local player \[Team_GameServices\]\[Haptic\]\z",
        )
        .expect("actor init regex")
    });

    let cutoff = now - ChronoDuration::seconds(20);
    let upper = now + ChronoDuration::seconds(2);
    for raw in lines {
        let line = raw.as_ref();
        let Some(caps) = init_re.captures(line) else {
            continue;
        };
        let Some(time) = parse_exact_millis_utc(&caps[1]) else {
            continue;
        };
        if time < cutoff || time > upper {
            continue;
        }
        if cursor.actor_initialized_at.is_none_or(|prev| time > prev) {
            cursor.actor_initialized_at = Some(time);
        }
    }
}

pub fn test_local_death(cursor: &mut ShipLossCursor, reading: &Map<String, Value>) -> bool {
    if reading.get("source_state").and_then(|v| v.as_str()) != Some("available") {
        return false;
    }
    if cursor.local_death_pending {
        return true;
    }
    if reading
        .get("player_health_pct")
        .and_then(|v| v.as_f64())
        .is_some_and(|h| h > 0.0)
    {
        cursor.local_death_at = None;
    }
    cursor.local_death_at.is_some()
}

pub fn update_local_respawn(
    cursor: &mut ShipLossCursor,
    reading: &mut Map<String, Value>,
    now: DateTime<Utc>,
) {
    if reading.get("source_state").and_then(|v| v.as_str()) != Some("available") {
        return;
    }
    let actor_status = reading
        .get("actor_status")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let health = reading.get("player_health_pct").and_then(|v| v.as_f64());

    if actor_status.as_deref() == Some("dead") {
        cursor.local_down_at = None;
    } else if health == Some(0.0) || (actor_status.as_deref() == Some("downed") && health.is_none()) {
        if cursor.local_down_at.is_none() {
            cursor.local_down_at = Some(now);
        }
    } else if health.is_some_and(|h| h > 0.0) {
        if let Some(down_at) = cursor.local_down_at {
            if let Some(init_at) = cursor.actor_initialized_at {
                if init_at > down_at && init_at >= now - ChronoDuration::seconds(20) {
                    reading.insert(
                        "actor_status".to_string(),
                        Value::String("dead".to_string()),
                    );
                }
            }
            cursor.local_down_at = None;
        }
    }
}

pub fn find_ship_loss<S: AsRef<str>>(
    cursor: &mut ShipLossCursor,
    lines: &[S],
    now: DateTime<Utc>,
) -> Option<String> {
    static HEADER_RE: OnceLock<Regex> = OnceLock::new();
    static CTRL_RE: OnceLock<Regex> = OnceLock::new();
    static DEST_RE: OnceLock<Regex> = OnceLock::new();
    static NOSE_RE: OnceLock<Regex> = OnceLock::new();

    let header_re = HEADER_RE.get_or_init(|| {
        Regex::new(r"\A<(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z)> \[Notice\] <(Vehicle Control Flow|Vehicle Destroyed|FatalCollision)> (.*)\z")
            .expect("loss header regex")
    });
    let ctrl_re = CTRL_RE.get_or_init(|| {
        Regex::new(r"^CVehicleMovementBase::ClearDriver: Local client node \[\d+\] releasing control token for '[A-Za-z0-9_]+_(\d+)'\s+\[(\d+)\]")
            .expect("control flow regex")
    });
    let dest_re = DEST_RE.get_or_init(|| {
        Regex::new(r"^Vehicle '[A-Za-z0-9_]+_(\d+)' \[(\d+)\] class '[A-Za-z0-9_]+' .*? destroyed: reason \[([A-Za-z0-9_]+)\] level \[[01]\] -> \[2\]")
            .expect("vehicle destroyed regex")
    });
    let nose_re = NOSE_RE.get_or_init(|| {
        Regex::new(r"^Fatal Collision occur+ed for vehicle [A-Za-z0-9_]+_(\d+) \[Part: geo_nose,")
            .expect("nose collision regex")
    });

    let cutoff = now - ChronoDuration::seconds(20);
    let upper = now + ChronoDuration::seconds(2);
    let mut recent: Vec<LossRecord> = cursor
        .records
        .iter()
        .filter(|r| r.time >= cutoff)
        .cloned()
        .collect();

    for raw in lines {
        let line = raw.as_ref();
        let Some(caps) = header_re.captures(line) else {
            continue;
        };
        let Some(time) = parse_exact_millis_utc(&caps[1]) else {
            continue;
        };
        if time < cutoff || time > upper {
            continue;
        }
        let tag = &caps[2];
        let body = &caps[3];

        let parsed_record = match tag {
            "Vehicle Control Flow" => ctrl_re.captures(body).and_then(|c| {
                if &c[1] == &c[2] {
                    Some((c[1].to_string(), "released".to_string()))
                } else {
                    None
                }
            }),
            "Vehicle Destroyed" => dest_re.captures(body).and_then(|c| {
                if &c[1] == &c[2] {
                    let kind = match &c[3] {
                        "Collision" => "collision",
                        "SelfDestruct" => "self-destruct",
                        _ => "destroyed",
                    };
                    Some((c[1].to_string(), kind.to_string()))
                } else {
                    None
                }
            }),
            "FatalCollision" => nose_re
                .captures(body)
                .map(|c| (c[1].to_string(), "nose".to_string())),
            _ => None,
        };

        if let Some((vehicle, kind)) = parsed_record {
            recent.push(LossRecord {
                time,
                vehicle,
                kind,
            });
        }
    }

    if recent.len() > 96 {
        let skip = recent.len() - 96;
        recent.drain(0..skip);
    }
    cursor.records = recent;

    let snapshot = cursor.records.clone();
    for loss in &snapshot {
        if !matches!(
            loss.kind.as_str(),
            "destroyed" | "collision" | "self-destruct"
        ) {
            continue;
        }
        let same_ship: Vec<&LossRecord> = snapshot
            .iter()
            .filter(|r| {
                r.vehicle == loss.vehicle
                    && (r.time - loss.time).num_milliseconds().abs() <= 1000
            })
            .collect();
        if !same_ship.iter().any(|r| r.kind == "released") {
            continue;
        }
        let matched_vehicle = loss.vehicle.clone();
        cursor.records.retain(|r| r.vehicle != matched_vehicle);
        if loss.kind == "collision" && same_ship.iter().any(|r| r.kind == "nose") {
            return Some("collision-nose".to_string());
        }
        return Some(loss.kind.clone());
    }
    None
}

pub fn read_ship_loss(cursor: &mut ShipLossCursor) -> Option<String> {
    let path = cursor.path.as_ref()?.clone();
    let meta = std::fs::metadata(&path).ok()?;
    let file_created = meta.created().ok();
    let mut file = open_shared_log(&path).ok()?;
    let end = file.metadata().ok()?.len();

    if file_created != cursor.created
        || end < cursor.offset
        || end - cursor.offset > 1_048_576
    {
        if file_created != cursor.created || end < cursor.offset {
            cursor.kill_enabled = false;
            cursor.local_death_pending = false;
            cursor.local_death_at = None;
            cursor.local_down_at = None;
            cursor.actor_initialized_at = None;
            cursor.kill_local_handle.clear();
            cursor.kill_local_id.clear();
            cursor.kill_seen.clear();
        }
        cursor.offset = end;
        cursor.created = file_created;
        cursor.records.clear();
        return None;
    }

    let count = usize::try_from(end - cursor.offset).ok()?;
    if count == 0 {
        return None;
    }
    file.seek(SeekFrom::Start(cursor.offset)).ok()?;
    let mut bytes = vec![0u8; count];
    let read_count = file.read(&mut bytes).ok()?;
    if read_count == 0 {
        return None;
    }
    let last_nl = bytes[..read_count].iter().rposition(|&b| b == b'\n')?;
    cursor.offset += (last_nl + 1) as u64;
    let chunk = String::from_utf8_lossy(&bytes[..=last_nl]);
    let lines: Vec<&str> = chunk
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();

    let now = Utc::now();
    if cursor.kill_enabled {
        read_kill_credits_from_lines(cursor, &lines, now);
    }
    read_local_actor_initialization(cursor, &lines, now);
    find_ship_loss(cursor, &lines, now)
}

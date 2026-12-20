use crate::protocol::cockpit::{is_location_name, is_quantum_waypoint_id, short_location, PlaceRef};
use chrono::DateTime;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogArrival {
    pub name: Option<String>,
    pub time: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogTravel {
    pub target: Option<String>,
    #[serde(rename = "targetId")]
    pub target_id: Option<String>,
    #[serde(rename = "targetAt")]
    pub target_at: Option<i64>,
    pub arrival: Option<LogArrival>,
}

fn stamp_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?m)^<(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z)>").expect("stamp regex")
    })
}

fn update_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r" \[Notice\] <Update Inventory Location> Player \[([^\]]+)\] is changing location\. Landing \[(\d+)\] -> \[(\d+)\]\. Location \[(\d+)\] -> \[(\d+)\]\.",
        )
        .expect("update regex")
    })
}

fn request_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r" \[Notice\] <RequestLocationInventory> Player\[([^\]]+)\] requested inventory for Location\[([A-Za-z0-9_ -]{1,128})\]",
        )
        .expect("request regex")
    })
}

fn quantum_target_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r" \[Notice\] <Player Selected Quantum Target - Local> \[ItemNavigation\]\[CL\]\[\d+\] \| [A-Z ]+ \| ([A-Za-z0-9_]+_\d+)\[\d+\]\|CSCItemNavigation::OnPlayerSelectedQuantumTarget\|Player has selected point ([A-Za-z0-9_-]{1,100}) as their destination, routing locally ",
        )
        .expect("quantum target regex")
    })
}

fn quantum_arrival_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r" \[Notice\] <Quantum Drive Arrived - Arrived at Final Destination> \[ItemNavigation\]\[CL\]\[\d+\] \| [A-Z ]+ \| ([A-Za-z0-9_]+_\d+)\[\d+\]\|CSCItemNavigation::OnQuantumDriveArrived\|Quantum Drive has arrived at final destination ",
        )
        .expect("quantum arrival regex")
    })
}

fn parse_stamp_ms(text: &str) -> Option<i64> {
    let caps = stamp_regex().captures(text)?;
    let dt = DateTime::parse_from_rfc3339(&caps[1]).ok()?;
    Some(dt.timestamp_millis())
}

fn jump_system(id: &str) -> Option<&'static str> {
    match id {
        "RR_JP_PyroNyx" => Some("Pyro"),
        "RR_JP_NyxPyro" => Some("Nyx"),
        _ => None,
    }
}

fn quantum_known_name(id_lower: &str) -> Option<&'static str> {
    match id_lower {
        "rs_ext_pyro-nyx_jp" => Some("Pyro–Nyx jump point"),
        "levski_all-001" => Some("Levski, Nyx"),
        "rr_hur_l1" => Some("HUR-L1 Green Glade Station"),
        _ => None,
    }
}

fn model_key(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn strip_trailing_instance_digits(ship_id: &str) -> &str {
    if let Some((prefix, suffix)) = ship_id.rsplit_once('_') {
        if !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit()) {
            return prefix;
        }
    }
    ship_id
}

pub fn location_from_log<S: AsRef<str>>(lines: &[S], started_ms: i64) -> Option<String> {
    let mut pending: Option<(String, i64)> = None;
    let mut label: Option<String> = None;

    for raw in lines {
        let line = raw.as_ref();
        let Some(time) = parse_stamp_ms(line) else {
            continue;
        };
        if time < started_ms - 2000 {
            continue;
        }
        if let Some(movement) = update_regex().captures(line) {
            let pilot = &movement[1];
            let old_landing = &movement[2];
            let landing = &movement[3];
            let old_location = &movement[4];
            let location = &movement[5];
            if old_landing != landing || old_location != location || landing == "0" {
                label = None;
                pending = if landing != "0" {
                    Some((pilot.to_string(), time))
                } else {
                    None
                };
            }
            continue;
        }
        let Some(inv) = request_regex().captures(line) else {
            continue;
        };
        let Some((ref p_pilot, p_time)) = pending else {
            continue;
        };
        if &inv[1] != p_pilot || time < p_time || time - p_time > 2000 {
            continue;
        }
        let id = &inv[2];
        label = jump_system(id)
            .map(|s| s.to_string())
            .or_else(|| {
                short_location(&[PlaceRef {
                    id: Some(id.to_string()),
                    display_name: None,
                }])
            });
        pending = None;
    }
    label
}

pub fn travel_from_log<S: AsRef<str>>(
    lines: &[S],
    started_ms: i64,
    model: Option<&str>,
    now_ms: i64,
) -> Option<LogTravel> {
    let key = model_key(model.unwrap_or(""));
    if key.is_empty() {
        return None;
    }
    struct Selected {
        ship: String,
        id: String,
        name: Option<String>,
        time: i64,
    }
    let mut selected: Option<Selected> = None;
    let mut arrival: Option<LogArrival> = None;
    let min_time = (started_ms - 2000).max(now_ms - 600_000);
    let max_time = now_ms + 2000;

    for raw in lines {
        let line = raw.as_ref();
        let Some(time) = parse_stamp_ms(line) else {
            continue;
        };
        if time < min_time || time > max_time {
            continue;
        }
        if let Some(target) = quantum_target_regex().captures(line) {
            let ship_instance = &target[1];
            let point_id = &target[2];
            if model_key(strip_trailing_instance_digits(ship_instance)) == key {
                selected = Some(Selected {
                    ship: ship_instance.to_string(),
                    id: point_id.to_string(),
                    name: quantum_known_name(&point_id.to_ascii_lowercase()).map(|s| s.to_string()),
                    time,
                });
            } else {
                selected = None;
            }
            continue;
        }
        if let Some(arrived) = quantum_arrival_regex().captures(line) {
            if let Some(sel) = selected.as_ref() {
                if sel.ship == &arrived[1] {
                    arrival = Some(LogArrival {
                        name: sel.name.clone(),
                        time,
                    });
                    selected = None;
                }
            }
        }
    }

    if selected.is_some() || arrival.is_some() {
        Some(LogTravel {
            target: selected.as_ref().and_then(|s| s.name.clone()),
            target_id: selected.as_ref().map(|s| s.id.clone()),
            target_at: selected.as_ref().map(|s| s.time),
            arrival,
        })
    } else {
        None
    }
}

pub fn quantum_destination_from_log(
    travel: Option<&LogTravel>,
    started_at_ms: Option<f64>,
    expected_id: Option<&str>,
) -> Option<String> {
    let started_at = started_at_ms.filter(|v| v.is_finite())?;
    let travel = travel?;
    let target_at = travel.target_at? as f64;
    if target_at < started_at - 30_000.0 || target_at > started_at + 1000.0 {
        return None;
    }
    if let Some(exp) = expected_id {
        if !exp.is_empty() && travel.target_id.as_deref() != Some(exp) {
            return None;
        }
    }
    if let Some(ref name) = travel.target {
        if is_location_name(name) {
            return Some(name.clone());
        }
    }
    let tid = travel.target_id.as_deref()?;
    if is_quantum_waypoint_id(tid) {
        Some(tid.to_string())
    } else {
        None
    }
}

fn open_shared_read(path: &Path) -> std::io::Result<File> {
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

fn read_session_log(path: &Path, started_ms: i64) -> std::io::Result<Option<Vec<String>>> {
    let mut file = open_shared_read(path)?;
    let size = file.metadata()?.len();
    let header_len = usize::try_from(size.min(8192)).unwrap_or(8192);
    let mut header = vec![0u8; header_len];
    let header_read = file.read(&mut header)?;
    let header_text = String::from_utf8_lossy(&header[..header_read]);
    let Some(first) = parse_stamp_ms(&header_text) else {
        return Ok(None);
    };
    if first < started_ms - 2000 || first > started_ms + 120_000 {
        return Ok(None);
    }

    let tail_len = usize::try_from(size.min(512 * 1024)).unwrap_or(512 * 1024);
    let start = size - (tail_len as u64);
    file.seek(SeekFrom::Start(start))?;
    let mut tail = vec![0u8; tail_len];
    let tail_read = file.read(&mut tail)?;
    let tail_text = String::from_utf8_lossy(&tail[..tail_read]);
    let mut lines: Vec<String> = tail_text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
        .collect();
    // A line still being written cannot establish a place.
    lines.pop();
    if start > 0 && !lines.is_empty() {
        lines.remove(0);
    }
    Ok(Some(lines))
}

pub fn with_log_location_env(
    frame: &Map<String, Value>,
    env_map: &HashMap<String, String>,
    include_travel: bool,
) -> Map<String, Value> {
    if frame.get("source_state").and_then(|v| v.as_str()) != Some("available") {
        return frame.clone();
    }
    let has_label = frame
        .get("location_label")
        .and_then(|v| v.as_str())
        .is_some();
    if has_label && !include_travel {
        return frame.clone();
    }

    let Some(started_raw) = env_map.get("WYVERN_GAME_STARTED_AT") else {
        return frame.clone();
    };
    let Ok(started_dt) = DateTime::parse_from_rfc3339(started_raw) else {
        return frame.clone();
    };
    let started_ms = started_dt.timestamp_millis();

    let paths: Vec<PathBuf> = if let Some(explicit) = env_map.get("WYVERN_GAME_LOG").filter(|s| !s.is_empty()) {
        vec![PathBuf::from(explicit)]
    } else if let Some(pf) = env_map
        .get("ProgramW6432")
        .or_else(|| env_map.get("ProgramFiles"))
        .filter(|s| !s.is_empty())
    {
        ["LIVE", "PTU", "HOTFIX"]
            .iter()
            .map(|branch| {
                Path::new(pf)
                    .join("Roberts Space Industries")
                    .join("StarCitizen")
                    .join(branch)
                    .join("Game.log")
            })
            .collect()
    } else {
        Vec::new()
    };

    let mut matched_lines: Option<Vec<String>> = None;
    for path in &paths {
        if let Ok(Some(lines)) = read_session_log(path, started_ms) {
            if matched_lines.is_some() {
                // Ambiguous log ownership.
                return frame.clone();
            }
            matched_lines = Some(lines);
        }
    }

    let Some(lines) = matched_lines else {
        return frame.clone();
    };

    let mut out = frame.clone();
    if !has_label {
        if let Some(loc) = location_from_log(&lines, started_ms) {
            out.insert("location_label".to_string(), Value::String(loc));
        }
    }
    if include_travel && frame.get("movement_state").and_then(|v| v.as_str()) == Some("seated") {
        let model = frame
            .get("ship_class")
            .and_then(|v| v.as_str())
            .or_else(|| frame.get("ship_model").and_then(|v| v.as_str()));
        let now_ms = chrono::Utc::now().timestamp_millis();
        if let Some(travel) = travel_from_log(&lines, started_ms, model, now_ms) {
            if let Ok(val) = serde_json::to_value(travel) {
                out.insert("local_travel".to_string(), val);
            }
        }
    }
    out
}

pub fn current_env_map() -> HashMap<String, String> {
    std::env::vars().collect()
}

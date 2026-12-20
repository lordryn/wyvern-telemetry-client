use serde_json::{json, Map, Value};
use url::Url;

pub const GROUPS: &[&str] = &[
    "Player",
    "Flight",
    "Quantum travel",
    "Ship systems",
    "Alerts",
    "Performance",
    "Transmission",
];

const SHIELD_DIRECTIONS: &[&str] = &["Front", "Rear", "Left", "Right"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldRow {
    pub is_header: bool,
    pub key: Option<String>,
    pub label: String,
    pub value: String,
}

pub fn shield_face_name(count: usize, index: usize) -> String {
    if count == 1 {
        "Bubble".to_string()
    } else if (count == 2 || count == 4) && index < SHIELD_DIRECTIONS.len() {
        SHIELD_DIRECTIONS[index].to_string()
    } else {
        format!("Face {}", index + 1)
    }
}

/// Formats numbers identically to .NET `number.ToString("#,0.##", CultureInfo.InvariantCulture)`.
pub fn format_dotnet_number(number: f64) -> String {
    if !number.is_finite() {
        return "Unavailable".to_string();
    }
    // .NET custom format "#,0.##" uses MidpointRounding.AwayFromZero to 2 decimal places.
    let sign_neg = number < 0.0;
    let abs_val = number.abs();
    let scaled = (abs_val * 100.0 + 0.5).floor() as u128;
    if scaled == 0 {
        return "0".to_string();
    }
    let int_part = scaled / 100;
    let frac_part = (scaled % 100) as u32;

    let int_str = int_part.to_string();
    let mut grouped = String::with_capacity(int_str.len() + int_str.len() / 3 + 4);
    if sign_neg {
        grouped.push('-');
    }
    for (idx, ch) in int_str.chars().enumerate() {
        if idx > 0 && (int_str.len() - idx) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }

    if frac_part == 0 {
        grouped
    } else if frac_part % 10 == 0 {
        format!("{}.{}", grouped, frac_part / 10)
    } else {
        format!("{}.{:02}", grouped, frac_part)
    }
}

pub fn format_field(key: &str, value: Option<&Value>) -> String {
    let Some(val) = value else {
        return "Unavailable".to_string();
    };
    if val.is_null() {
        return "Unavailable".to_string();
    }
    if key == "shard_name" || key == "shard_id" {
        if let Some(s) = val.as_str() {
            return s.to_string();
        }
        return val.to_string();
    }
    if let Some(s) = val.as_str() {
        return s.replace('_', " ");
    }
    if let Some(b) = val.as_bool() {
        return if b { "Yes".to_string() } else { "No".to_string() };
    }
    if key == "shield_faces_pct" {
        if let Some(faces) = val.as_array() {
            let parts: Vec<String> = faces
                .iter()
                .enumerate()
                .map(|(i, face)| {
                    format!(
                        "{} {}",
                        shield_face_name(faces.len(), i),
                        format_field("shield_pct", Some(face))
                    )
                })
                .collect();
            return parts.join("  ·  ");
        }
    }
    if let Some(number) = val.as_f64() {
        if key == "vehicle_health_raw" && (0.0..=1.0).contains(&number) {
            return format!("{}%", format_dotnet_number(number * 100.0));
        }
        let formatted = format_dotnet_number(number);
        if key.ends_with("_pct") {
            return format!("{formatted}%");
        }
        return formatted;
    }
    val.to_string()
}

pub fn field_group(key: &str) -> &'static str {
    if key.starts_with("warning_")
        || matches!(
            key,
            "target_class" | "vehicle_credits" | "ship_loss" | "kill_credits"
        )
    {
        return "Alerts";
    }
    match key {
        "schema_version" | "sequence" | "source_state" | "shard_name" | "shard_id" => {
            "Transmission"
        }
        "quantum_state"
        | "quantum_origin"
        | "quantum_destination"
        | "quantum_eta_seconds"
        | "quantum_remaining_m" => "Quantum travel",
        "server_fps" => "Performance",
        "player_health_pct"
        | "movement_state"
        | "actor_status"
        | "crew_role"
        | "location_label"
        | "location_path"
        | "location_jurisdiction"
        | "location_armistice" => "Player",
        _ => {
            if key.contains("shield")
                || key.contains("fuel")
                || key.contains("boost")
                || key.contains("vehicle_health")
            {
                "Ship systems"
            } else {
                "Flight"
            }
        }
    }
}

pub fn field_name(key: &str) -> String {
    match key {
        "location_label" => return "Location".to_string(),
        "location_path" => return "Location hierarchy".to_string(),
        "location_jurisdiction" => return "Jurisdiction".to_string(),
        "location_armistice" => return "Armistice zone".to_string(),
        "actor_status" => return "Last actor signal".to_string(),
        "ship_shield_pct" => return "Shield charge".to_string(),
        "vehicle_health_raw" => return "Ship health".to_string(),
        "shield_faces_pct" => return "Shield faces".to_string(),
        "ship_speed_raw" => return "Speed (raw)".to_string(),
        "warning_shields" => return "Shield warning light".to_string(),
        "shard_name" => return "Shard name".to_string(),
        "shard_id" => return "Shard ID".to_string(),
        "target_class" => return "Destroyed ship class".to_string(),
        "vehicle_credits" => return "Player-owned ships destroyed".to_string(),
        "server_fps" => return "Server FPS".to_string(),
        "kill_credits" => return "Credited kills".to_string(),
        "ship_loss" => return "Ship loss".to_string(),
        "quantum_state" => return "Status".to_string(),
        "quantum_origin" => return "Departure".to_string(),
        "quantum_destination" => return "Destination".to_string(),
        "quantum_eta_seconds" => return "ETA (s)".to_string(),
        "quantum_remaining_m" => return "Remaining distance (m)".to_string(),
        "vtol" => return "VTOL".to_string(),
        _ => {}
    }
    let name = key
        .replace("_pct", "")
        .replace("_raw", " (raw)")
        .replace('_', " ");
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
        None => String::new(),
    }
}

pub fn build_field_rows(reading: Option<&Map<String, Value>>) -> Vec<FieldRow> {
    let mut visible: Vec<(&str, &Value)> = Vec::new();
    if let Some(map) = reading {
        for (k, v) in map {
            if !v.is_null()
                && k != "schema_version"
                && k != "sequence"
                && k != "source_state"
            {
                visible.push((k.as_str(), v));
            }
        }
    }
    if visible.is_empty() {
        return vec![FieldRow {
            is_header: false,
            key: None,
            label: "No readings".to_string(),
            value: String::new(),
        }];
    }

    let mut rows = Vec::new();
    for &group in GROUPS {
        let mut first = true;
        for &(key, val) in &visible {
            if field_group(key) != group {
                continue;
            }
            if first {
                rows.push(FieldRow {
                    is_header: true,
                    key: None,
                    label: group.to_ascii_uppercase(),
                    value: String::new(),
                });
                first = false;
            }
            rows.push(FieldRow {
                is_header: false,
                key: Some(key.to_string()),
                label: field_name(key),
                value: format_field(key, Some(val)),
            });
        }
    }
    rows
}

/// Reconstructs the accepted baseline snapshot and produces the transient UI preview
/// (matching `Client-Token.ps1` lines 315-329).
pub fn merge_accepted_payload(
    last_reading: &mut Option<Map<String, Value>>,
    accepted_payload_json: &str,
    ship_loss: Option<&str>,
    vehicle_credits: u32,
    target_class: Option<&str>,
    kill_credits: u32,
) -> Result<Map<String, Value>, String> {
    let parsed: Value =
        serde_json::from_str(accepted_payload_json).map_err(|e| format!("Invalid JSON: {e}"))?;
    let accepted = parsed
        .as_object()
        .ok_or_else(|| "Accepted payload must be an object".to_string())?;

    match last_reading {
        None => {
            *last_reading = Some(accepted.clone());
        }
        Some(ref mut baseline) => {
            for (k, v) in accepted {
                baseline.insert(k.clone(), v.clone());
            }
        }
    }

    let mut view = last_reading.as_ref().unwrap().clone();
    if let Some(loss) = ship_loss.filter(|s| !s.is_empty()) {
        view.insert("ship_loss".to_string(), Value::String(loss.to_string()));
    }
    if vehicle_credits == 1 {
        if let Some(tc) = target_class.filter(|s| !s.is_empty()) {
            view.insert("target_class".to_string(), Value::String(tc.to_string()));
        }
    }
    if vehicle_credits > 0 {
        view.insert("vehicle_credits".to_string(), json!(vehicle_credits));
    }
    if kill_credits > 0 {
        view.insert("kill_credits".to_string(), json!(kill_credits));
    }
    Ok(view)
}

/// Matches `PilotApp.PersonalPage("Website https://...")` -> `Some("https://.../personal")`.
pub fn personal_page(line: &str) -> Option<String> {
    let raw = line.strip_prefix("Website ")?;
    personal_page_from_origin(raw)
}

pub fn personal_page_from_origin(origin_raw: &str) -> Option<String> {
    let parsed = Url::parse(origin_raw).ok()?;
    if parsed.scheme() != "https" {
        return None;
    }
    match parsed.host()? {
        url::Host::Domain(_) => {}
        _ => return None,
    }
    if parsed.port().is_some()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.path() != "/"
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || parsed.origin().ascii_serialization() != origin_raw
    {
        return None;
    }
    parsed.join("/personal").ok().map(|u| u.to_string())
}

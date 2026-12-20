use chrono::NaiveDate;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::sync::OnceLock;

pub const MAX_UPLOAD_BYTES: usize = 8192;
pub const MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;

const SNAPSHOT_FIELDS: &[&str] = &[
    "schema_version",
    "sequence",
    "source_state",
    "player_health_pct",
    "ship_shield_pct",
    "ship_state",
];

const RECEIPT_FIELDS: &[&str] = &["lease_generation", "sequence", "received_at"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameSnapshotV1 {
    pub schema_version: u64,
    pub sequence: u64,
    pub source_state: String,
    pub player_health_pct: Option<f64>,
    pub ship_shield_pct: Option<f64>,
    pub ship_state: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiptV1 {
    pub lease_generation: u64,
    pub sequence: u64,
    pub received_at: String,
}

fn key_token_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?s)"(?:[^"\\]|\\.)*"\s*:"#).expect("key token regex"))
}

fn receipt_timestamp_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\A(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2}):(\d{2})(?:\.(\d{1,3}))?Z\z")
            .expect("receipt timestamp regex")
    })
}

fn parse_flat_object(bytes: &[u8], expected_fields: &[&str]) -> Result<Map<String, Value>, String> {
    if bytes.len() > MAX_UPLOAD_BYTES {
        return Err("Invalid JSON body size".to_string());
    }
    let raw_full = std::str::from_utf8(bytes).map_err(|_| "Invalid UTF-8 in JSON body".to_string())?;
    let raw = raw_full.strip_prefix('\u{feff}').unwrap_or(raw_full);

    let value: Value = serde_json::from_str(raw).map_err(|_| "Invalid JSON body".to_string())?;
    let key_token_count = key_token_regex().find_iter(raw).count();
    let obj = value
        .as_object()
        .ok_or_else(|| "Unexpected JSON fields".to_string())?;

    if key_token_count != expected_fields.len()
        || obj.len() != expected_fields.len()
        || expected_fields.iter().any(|field| !obj.contains_key(*field))
    {
        return Err("Unexpected JSON fields".to_string());
    }
    Ok(obj.clone())
}

pub fn as_safe_counter(value: &Value, minimum: i64) -> Option<u64> {
    let n = if let Some(i) = value.as_i64() {
        i
    } else if let Some(u) = value.as_u64() {
        i64::try_from(u).ok()?
    } else if let Some(f) = value.as_f64() {
        if f.is_finite() && f.fract() == 0.0 && f >= (minimum as f64) && f <= (MAX_SAFE_INTEGER as f64) {
            f as i64
        } else {
            return None;
        }
    } else {
        return None;
    };
    if n >= minimum && n <= MAX_SAFE_INTEGER {
        u64::try_from(n).ok()
    } else {
        None
    }
}

fn parse_nullable_percentage(value: &Value) -> Result<Option<f64>, ()> {
    if value.is_null() {
        return Ok(None);
    }
    let n = value.as_f64().ok_or(())?;
    if n.is_finite() && (0.0..=100.0).contains(&n) {
        Ok(Some(n))
    } else {
        Err(())
    }
}

pub fn parse_snapshot(bytes: &[u8]) -> Result<GameSnapshotV1, String> {
    let obj = parse_flat_object(bytes, SNAPSHOT_FIELDS)?;

    let schema_version = as_safe_counter(&obj["schema_version"], 1)
        .filter(|&v| v == 1)
        .ok_or_else(|| "Invalid snapshot values".to_string())?;
    let sequence = as_safe_counter(&obj["sequence"], 1)
        .ok_or_else(|| "Invalid snapshot values".to_string())?;
    let source_state = obj["source_state"]
        .as_str()
        .filter(|&s| s == "available" || s == "unavailable")
        .ok_or_else(|| "Invalid snapshot values".to_string())?
        .to_string();
    let player_health_pct = parse_nullable_percentage(&obj["player_health_pct"])
        .map_err(|_| "Invalid snapshot values".to_string())?;
    let ship_shield_pct = parse_nullable_percentage(&obj["ship_shield_pct"])
        .map_err(|_| "Invalid snapshot values".to_string())?;
    let ship_state = if obj["ship_state"].is_null() {
        None
    } else {
        let s = obj["ship_state"]
            .as_str()
            .filter(|&s| matches!(s, "on_foot" | "landed" | "in_flight"))
            .ok_or_else(|| "Invalid snapshot values".to_string())?;
        Some(s.to_string())
    };

    if source_state == "unavailable"
        && (player_health_pct.is_some() || ship_shield_pct.is_some() || ship_state.is_some())
    {
        return Err("Invalid snapshot values".to_string());
    }

    Ok(GameSnapshotV1 {
        schema_version,
        sequence,
        source_state,
        player_health_pct,
        ship_shield_pct,
        ship_state,
    })
}

pub fn is_valid_utc_timestamp(timestamp: &str) -> bool {
    let Some(caps) = receipt_timestamp_regex().captures(timestamp) else {
        return false;
    };
    let Ok(year) = caps[1].parse::<i32>() else { return false };
    let Ok(month) = caps[2].parse::<u32>() else { return false };
    let Ok(day) = caps[3].parse::<u32>() else { return false };
    let Ok(hour) = caps[4].parse::<u32>() else { return false };
    let Ok(minute) = caps[5].parse::<u32>() else { return false };
    let Ok(second) = caps[6].parse::<u32>() else { return false };
    let millis: u32 = match caps.get(7) {
        Some(m) => {
            let s = m.as_str();
            let padded = format!("{s:0<3}");
            let Ok(v) = padded.parse::<u32>() else { return false };
            v
        }
        None => 0,
    };

    NaiveDate::from_ymd_opt(year, month, day)
        .and_then(|d| d.and_hms_milli_opt(hour, minute, second, millis))
        .is_some()
}

pub fn parse_receipt(
    bytes: &[u8],
    expected_lease_generation: u64,
    expected_sequence: u64,
) -> Result<ReceiptV1, String> {
    let obj = parse_flat_object(bytes, RECEIPT_FIELDS)?;
    let lease_generation = as_safe_counter(&obj["lease_generation"], 1)
        .filter(|&v| v == expected_lease_generation)
        .ok_or_else(|| "Invalid or mismatched receipt".to_string())?;
    let sequence = as_safe_counter(&obj["sequence"], 1)
        .filter(|&v| v == expected_sequence)
        .ok_or_else(|| "Invalid or mismatched receipt".to_string())?;
    let received_at = obj["received_at"]
        .as_str()
        .filter(|s| is_valid_utc_timestamp(s))
        .ok_or_else(|| "Invalid or mismatched receipt".to_string())?
        .to_string();

    Ok(ReceiptV1 {
        lease_generation,
        sequence,
        received_at,
    })
}

use crate::protocol::snapshot::{as_safe_counter, MAX_UPLOAD_BYTES};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

pub const QUANTUM_FIELDS: &[&str] = &[
    "quantum_state",
    "quantum_origin",
    "quantum_destination",
    "quantum_eta_seconds",
    "quantum_remaining_m",
];

pub const WARNING_LIGHTS: &[&str] = &[
    "power",
    "weapons",
    "thrust",
    "shields",
    "cooling",
    "quantum",
    "radar",
    "proximity",
    "hit",
    "missile",
];

pub const COCKPIT_FIELDS: &[&str] = &[
    "shard_name",
    "shard_id",
    "quantum_state",
    "quantum_origin",
    "quantum_destination",
    "quantum_eta_seconds",
    "quantum_remaining_m",
    "location_label",
    "location_path",
    "location_jurisdiction",
    "location_armistice",
    "actor_status",
    "shield_faces_pct",
    "player_health_pct",
    "ship_shield_pct",
    "ship_state",
    "ship_speed_raw",
    "heading_raw",
    "vertical_speed_raw",
    "radar_altitude_raw",
    "altitude_raw",
    "g_load_raw",
    "hydrogen_fuel_pct",
    "quantum_fuel_raw",
    "boost_engaged",
    "boost_reserve_pct",
    "vehicle_health_raw",
    "shield_level_raw",
    "coupled_enabled",
    "coupled_active",
    "shield_generators_powered",
    "shield_emitters_powered",
    "ship_model",
    "crew_role",
    "movement_state",
    "landing_gear",
    "vtol",
    "master_mode",
    "operator_mode",
    "client_fps",
    "server_fps",
    "ping_ms",
    "warning_power",
    "warning_weapons",
    "warning_thrust",
    "warning_shields",
    "warning_cooling",
    "warning_quantum",
    "warning_radar",
    "warning_proximity",
    "warning_hit",
    "warning_missile",
];

const OPTIONAL_COCKPIT_FIELDS: &[&str] = &[
    "shard_name",
    "shard_id",
    "location_label",
    "actor_status",
    "shield_faces_pct",
    "location_path",
    "location_jurisdiction",
    "location_armistice",
    "quantum_state",
    "quantum_origin",
    "quantum_destination",
    "quantum_eta_seconds",
    "quantum_remaining_m",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceRef {
    pub id: Option<String>,
    pub display_name: Option<String>,
}

#[derive(Debug, Clone)]
struct RegisteredPlace {
    label: String,
    priority: u8,
}

struct PlaceRegistry {
    locations: HashMap<String, RegisteredPlace>,
    labels: HashSet<String>,
}

fn place_key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn registry() -> &'static PlaceRegistry {
    static REG: OnceLock<PlaceRegistry> = OnceLock::new();
    REG.get_or_init(|| {
        let mut locations = HashMap::new();
        let mut labels = HashSet::new();
        let mut register = |system: &str, name: &str, priority: u8, aliases: &[&str]| {
            let label = if name == system {
                system.to_string()
            } else {
                format!("{name}, {system}")
            };
            labels.insert(label.clone());
            for alias in std::iter::once(&name).chain(aliases.iter()) {
                locations.insert(
                    place_key(alias),
                    RegisteredPlace {
                        label: label.clone(),
                        priority,
                    },
                );
            }
        };

        for system in ["Pyro", "Stanton", "Nyx"] {
            let sys_alias = format!("{system} System");
            register(system, system, 0, &[sys_alias.as_str()]);
        }
        for body in ["Monox", "Bloom", "Terminus", "Pyro V", "Pyro I", "Pyro IV"] {
            register("Pyro", body, 1, &[]);
        }
        for body in ["Hurston", "Crusader", "ArcCorp", "microTech"] {
            register("Stanton", body, 1, &[]);
        }
        register("Nyx", "Delamar", 1, &[]);
        register("Pyro", "Checkmate", 2, &["RR P2 L4", "Checkmate (P2-L4)"]);
        for port in ["Orbituary", "Ruin Station", "Patch City", "Gaslight", "Endgame"] {
            register("Pyro", port, 2, &[]);
        }
        for port in [
            "Area18",
            "Lorville",
            "Orison",
            "New Babbage",
            "Port Tressler",
            "Everus Harbor",
            "Baijini Point",
            "Seraphim Station",
        ] {
            register("Stanton", port, 2, &[]);
        }
        register("Nyx", "Levski", 2, &["Nyx_Levski"]);
        register(
            "Nyx",
            "PSS Alpha",
            2,
            &[
                "People's Service Station Alpha",
                "AsteroidClusterBase_Nyx_Social_Keeger_001",
            ],
        );

        PlaceRegistry { locations, labels }
    })
}

pub fn short_location(hierarchy: &[PlaceRef]) -> Option<String> {
    let reg = registry();
    let mut best: Option<&RegisteredPlace> = None;
    for place in hierarchy {
        for candidate in [&place.display_name, &place.id] {
            let Some(name) = candidate.as_deref() else {
                continue;
            };
            if let Some(found) = reg.locations.get(&place_key(name)) {
                if best.is_none_or(|b| found.priority > b.priority) {
                    best = Some(found);
                }
            }
        }
    }
    best.map(|b| b.label.clone())
}

pub fn is_recognized_label(value: &str) -> bool {
    registry().labels.contains(value)
}

pub fn is_location_name(value: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"\A[\p{L}\p{N}][\p{L}\p{M}\p{N} .,'’()&#–-]{0,63}\z")
            .expect("location name regex")
    });
    value == value.trim() && re.is_match(value)
}

pub fn is_quantum_waypoint_id(value: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"\A[A-Za-z0-9][A-Za-z0-9_-]{0,63}\z").expect("quantum waypoint id regex")
    });
    re.is_match(value)
}

pub fn is_shard_label(value: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"\A[A-Za-z0-9][A-Za-z0-9._ -]{0,95}\z").expect("shard label regex")
    });
    value == value.trim() && re.is_match(value)
}

pub fn is_ship_model(value: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"\A[A-Za-z0-9][A-Za-z0-9 _.-]{0,127}\z").expect("ship model regex")
    });
    re.is_match(value)
}

fn is_finite_num(v: &Value) -> bool {
    v.as_f64().is_some_and(|n| n.is_finite())
}

fn is_percent(v: &Value) -> bool {
    v.as_f64()
        .is_some_and(|n| n.is_finite() && (0.0..=100.0).contains(&n))
}

fn is_warning(v: &Value) -> bool {
    v.as_str().is_some_and(|s| {
        matches!(
            s,
            "nominal" | "off" | "minor_flashing" | "minor_on" | "major_flashing" | "major_on"
        )
    })
}

fn is_deployment(v: &Value) -> bool {
    v.as_str().is_some_and(|s| {
        matches!(
            s,
            "retracted" | "deploying" | "deployed" | "retracting"
        )
    })
}

pub fn validate_reading(key: &str, value: &Value) -> bool {
    if let Some(light) = key.strip_prefix("warning_") {
        if WARNING_LIGHTS.contains(&light) {
            return is_warning(value);
        }
        return false;
    }
    match key {
        "shard_name" | "shard_id" => value.as_str().is_some_and(is_shard_label),
        "quantum_state" => value.as_str() == Some("traveling"),
        "quantum_origin" => value.as_str().is_some_and(is_location_name),
        "quantum_destination" => value
            .as_str()
            .is_some_and(|s| is_location_name(s) || is_quantum_waypoint_id(s)),
        "quantum_eta_seconds" => value
            .as_f64()
            .is_some_and(|n| n.is_finite() && (0.0..=86400.0).contains(&n)),
        "quantum_remaining_m" => value
            .as_f64()
            .is_some_and(|n| n.is_finite() && (0.0..=1e15).contains(&n)),
        "location_label" => value.as_str().is_some_and(is_recognized_label),
        "location_path" => value.as_str().is_some_and(|s| {
            let places: Vec<&str> = s.split(" › ").collect();
            places.len() <= 6 && places.iter().all(|p| is_location_name(p))
        }),
        "location_jurisdiction" => value.as_str().is_some_and(is_location_name),
        "location_armistice" => value.is_boolean(),
        "actor_status" => value
            .as_str()
            .is_some_and(|s| matches!(s, "downed" | "dead")),
        "shield_faces_pct" => value.as_array().is_some_and(|arr| {
            (1..=8).contains(&arr.len())
                && arr.iter().any(is_percent)
                && arr.iter().all(|face| face.is_null() || is_percent(face))
        }),
        "player_health_pct" | "ship_shield_pct" | "hydrogen_fuel_pct" | "boost_reserve_pct" => {
            is_percent(value)
        }
        "ship_state" => value
            .as_str()
            .is_some_and(|s| matches!(s, "on_foot" | "landed" | "in_flight")),
        "ship_speed_raw"
        | "heading_raw"
        | "vertical_speed_raw"
        | "radar_altitude_raw"
        | "altitude_raw"
        | "g_load_raw"
        | "quantum_fuel_raw"
        | "vehicle_health_raw"
        | "shield_level_raw"
        | "client_fps"
        | "server_fps"
        | "ping_ms" => is_finite_num(value),
        "boost_engaged"
        | "coupled_enabled"
        | "coupled_active"
        | "shield_generators_powered"
        | "shield_emitters_powered" => value.is_boolean(),
        "ship_model" => value.as_str().is_some_and(is_ship_model),
        "crew_role" => value
            .as_str()
            .is_some_and(|s| matches!(s, "pilot" | "gunner" | "crew")),
        "movement_state" => value
            .as_str()
            .is_some_and(|s| matches!(s, "on_foot" | "seated" | "eva")),
        "landing_gear" | "vtol" => is_deployment(value),
        "master_mode" => value
            .as_str()
            .is_some_and(|s| matches!(s, "navigation" | "scm" | "stealth")),
        "operator_mode" => value.as_str().is_some_and(|s| {
            matches!(
                s,
                "inactive"
                    | "flight"
                    | "combat"
                    | "turret"
                    | "missile"
                    | "scanning"
                    | "mining"
                    | "quantum_navigation"
                    | "refuel"
                    | "salvage"
            )
        }),
        _ => false,
    }
}

fn colon_token_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#""\s*:"#).expect("colon token regex"))
}

pub fn parse_cockpit(bytes: &[u8]) -> Result<Map<String, Value>, String> {
    if bytes.len() > MAX_UPLOAD_BYTES {
        return Err("Invalid cockpit payload size".to_string());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "Invalid UTF-8 in cockpit payload".to_string())?;
    let val: Value = serde_json::from_str(text).map_err(|_| "Invalid cockpit JSON".to_string())?;
    let data = val
        .as_object()
        .ok_or_else(|| "Invalid cockpit envelope".to_string())?;

    let missing_optional = OPTIONAL_COCKPIT_FIELDS
        .iter()
        .filter(|&&k| !data.contains_key(k))
        .count();
    let expected_count = COCKPIT_FIELDS.len() + 3 - missing_optional;

    let schema_ok = data.get("schema_version").and_then(|v| as_safe_counter(v, 2)) == Some(2);
    let seq_ok = data.get("sequence").and_then(|v| as_safe_counter(v, 1)).is_some();
    let source_state = data
        .get("source_state")
        .and_then(|v| v.as_str())
        .filter(|&s| s == "available" || s == "unavailable")
        .ok_or_else(|| "Invalid cockpit envelope".to_string())?;

    let colon_matches = colon_token_regex().find_iter(text).count();
    if !schema_ok || !seq_ok || data.len() != expected_count || colon_matches != expected_count {
        return Err("Invalid cockpit envelope".to_string());
    }

    for &key in COCKPIT_FIELDS {
        if OPTIONAL_COCKPIT_FIELDS.contains(&key) && !data.contains_key(key) {
            continue;
        }
        let Some(field_val) = data.get(key) else {
            return Err("Missing cockpit field".to_string());
        };
        if !field_val.is_null() && (source_state != "available" || !validate_reading(key, field_val)) {
            return Err(format!("Invalid cockpit reading: {key}"));
        }
    }

    Ok(data.clone())
}

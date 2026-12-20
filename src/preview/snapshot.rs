use crate::protocol::cockpit::{
    is_location_name, is_quantum_waypoint_id, is_ship_model, parse_cockpit, COCKPIT_FIELDS,
};
use crate::protocol::snapshot::parse_snapshot;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

/// Windows PowerShell and .NET Framework can decode redirected stdout with different code pages.
pub fn escape_pipe_json(json_text: &str) -> String {
    let mut out = String::with_capacity(json_text.len());
    let mut utf16_buf = [0u16; 2];
    for ch in json_text.chars() {
        if (ch as u32) <= 0x7F {
            out.push(ch);
        } else {
            for unit in ch.encode_utf16(&mut utf16_buf) {
                out.push_str(&format!("\\u{:04x}", unit));
            }
        }
    }
    out
}

pub fn ratio_to_percent(ratio: Option<f64>) -> Option<f64> {
    let r = ratio?;
    if r.is_finite() && (0.0..=1.0).contains(&r) {
        Some(r * 100.0)
    } else {
        None
    }
}

fn shield_face_percentages(frame: &Map<String, Value>) -> Option<Vec<Option<f64>>> {
    let movement = frame.get("movement_state").and_then(|v| v.as_str());
    if matches!(movement, Some("on_foot" | "eva")) {
        return None;
    }
    let faces = frame.get("shield_faces_raw").and_then(|v| v.as_array())?;
    if faces.is_empty() || faces.len() > 8 {
        return None;
    }
    let percentages: Vec<Option<f64>> = faces
        .iter()
        .map(|v| ratio_to_percent(v.as_f64()))
        .collect();
    if percentages.iter().any(|p| p.is_some()) {
        Some(percentages)
    } else {
        None
    }
}

pub fn encode_game_snapshot(frame: &Map<String, Value>, sequence: u64) -> Result<Vec<u8>, String> {
    let source_state = frame
        .get("source_state")
        .and_then(|v| v.as_str())
        .unwrap_or("unavailable");
    let available = source_state == "available";
    let movement = frame.get("movement_state").and_then(|v| v.as_str());
    let flight_state_present = frame
        .get("flight_state_present")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let landed_flag = frame.get("landed_flag").and_then(|v| v.as_bool());

    let mut ship_state: Option<&str> = None;
    if available && movement == Some("on_foot") {
        ship_state = Some("on_foot");
    } else if available && movement == Some("seated") && flight_state_present {
        if landed_flag == Some(true) {
            ship_state = Some("landed");
        } else if landed_flag == Some(false) {
            ship_state = Some("in_flight");
        }
    }

    let player_health_pct = if available {
        frame.get("player_health_pct").and_then(|v| v.as_f64())
    } else {
        None
    };

    let ship_shield_pct = if available && !matches!(movement, Some("on_foot" | "eva")) {
        ratio_to_percent(frame.get("shield_level_raw").and_then(|v| v.as_f64()))
    } else {
        None
    };

    let obj = json!({
        "schema_version": 1,
        "sequence": sequence,
        "source_state": source_state,
        "player_health_pct": player_health_pct,
        "ship_shield_pct": ship_shield_pct,
        "ship_state": ship_state,
    });
    let payload = serde_json::to_vec(&obj).map_err(|e| e.to_string())?;
    parse_snapshot(&payload)?;
    Ok(payload)
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActorSignal {
    pub state: String, // "downed" | "dead"
    pub at: f64,
}

/// Keep the incident until recovery, even after the displayed signal expires.
pub fn actor_signal<F>(
    previous: Option<&ActorSignal>,
    frame: &Map<String, Value>,
    now: f64,
    mut on_transition: F,
    mut unresolved_zero: bool,
) -> Option<ActorSignal>
where
    F: FnMut(Option<&str>),
{
    let mut signal = previous.cloned();
    if let Some(events) = frame.get("actor_events").and_then(|v| v.as_array()) {
        for ev_val in events {
            let Some(event) = ev_val.as_str() else {
                continue;
            };
            if event == "downed" && signal.as_ref().is_some_and(|s| s.state == "dead") {
                continue;
            }
            if event == "dead" || event == "downed" {
                if signal.as_ref().map(|s| s.state.as_str()) != Some(event) {
                    on_transition(Some(event));
                }
                signal = Some(ActorSignal {
                    state: event.to_string(),
                    at: now,
                });
            } else if matches!(event, "spawn" | "respawn" | "enter_seat") {
                if event == "respawn"
                    && (signal.as_ref().is_some_and(|s| s.state == "downed")
                        || (signal.is_none() && unresolved_zero))
                {
                    on_transition(Some("dead"));
                }
                if signal.is_some() || unresolved_zero {
                    on_transition(None);
                }
                signal = None;
                unresolved_zero = false;
            }
        }
    }
    signal
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CasualtyState {
    pub signal: Option<ActorSignal>,
    pub health: Option<f64>,
    pub unresolved_zero: bool,
    pub downed_mode: Option<String>,
    pub actor_missing_at: Option<f64>,
}

pub trait FrameEnqueuer {
    fn enqueue(&mut self, frame: Map<String, Value>);
}

impl<F: FnMut(Map<String, Value>)> FrameEnqueuer for F {
    fn enqueue(&mut self, frame: Map<String, Value>) {
        self(frame);
    }
}

impl FrameEnqueuer for Vec<Map<String, Value>> {
    fn enqueue(&mut self, frame: Map<String, Value>) {
        self.push(frame);
    }
}

pub fn queue_casualty_frame<E: FrameEnqueuer>(
    previous: &CasualtyState,
    frame: &Map<String, Value>,
    now: f64,
    cadence: &mut E,
) -> CasualtyState {
    let mut transitioned = false;
    let frame_health = frame
        .get("player_health_pct")
        .and_then(|v| v.as_f64())
        .filter(|n| n.is_finite());
    let health = frame_health.or(previous.health);
    let mut unresolved_zero = previous.unresolved_zero;

    let initial_unresolved = unresolved_zero;
    let mut signal = actor_signal(
        previous.signal.as_ref(),
        frame,
        now,
        |state| {
            transitioned = true;
            if state.is_none() {
                unresolved_zero = false;
            }
            let mut urgent = frame.clone();
            urgent.insert(
                "actor_status".to_string(),
                match state {
                    Some(s) => Value::String(s.to_string()),
                    None => Value::Null,
                },
            );
            cadence.enqueue(urgent);
        },
        initial_unresolved,
    );

    if !transitioned
        && ((signal.is_none() && health == Some(0.0) && previous.health != Some(0.0))
            || (health.is_some_and(|h| h > 0.0) && previous.health == Some(0.0)))
    {
        unresolved_zero = health == Some(0.0);
        signal = None;
        let mut urgent = frame.clone();
        urgent.insert("actor_status".to_string(), Value::Null);
        cadence.enqueue(urgent);
    }

    let downed = signal.as_ref().is_some_and(|s| s.state == "downed")
        || (signal.is_none() && unresolved_zero);
    let frame_mode = frame.get("game_mode").and_then(|v| v.as_str());
    let frame_state = frame.get("game_state").and_then(|v| v.as_str());
    let source_available = frame.get("source_state").and_then(|v| v.as_str()) == Some("available");
    let actor_present = frame.get("actor_present").and_then(|v| v.as_bool());

    let mode_changed = match (previous.downed_mode.as_deref(), frame_mode) {
        (Some(prev_m), Some(curr_m)) => prev_m != curr_m,
        _ => false,
    };

    let downed_mode = if downed && source_available && frame_state != Some("front_end") && !mode_changed {
        previous.downed_mode.clone().or_else(|| {
            if frame_state == Some("in_game") && actor_present == Some(true) {
                frame_mode.map(|s| s.to_string())
            } else {
                None
            }
        })
    } else {
        None
    };

    let actor_missing_at = if downed_mode.is_some()
        && matches!(frame_state, Some("in_game" | "loading"))
        && frame_mode == downed_mode.as_deref()
        && actor_present == Some(false)
    {
        Some(previous.actor_missing_at.unwrap_or(now))
    } else {
        None
    };

    if let Some(missing_since) = actor_missing_at {
        if now - missing_since >= 600.0 {
            let dead_sig = ActorSignal {
                state: "dead".to_string(),
                at: now,
            };
            let mut urgent = frame.clone();
            urgent.insert("actor_status".to_string(), Value::String("dead".to_string()));
            cadence.enqueue(urgent);
            return CasualtyState {
                signal: Some(dead_sig),
                health,
                unresolved_zero: false,
                downed_mode: None,
                actor_missing_at: None,
            };
        }
    }

    CasualtyState {
        signal,
        health,
        unresolved_zero,
        downed_mode,
        actor_missing_at,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuantumReading {
    pub quantum_state: String,
    pub quantum_origin: Option<String>,
    pub quantum_destination: Option<String>,
    pub quantum_eta_seconds: Option<f64>,
    pub quantum_remaining_m: Option<f64>,
}

impl QuantumReading {
    pub fn apply_to(&self, target: &mut Map<String, Value>) {
        target.insert(
            "quantum_state".to_string(),
            Value::String(self.quantum_state.clone()),
        );
        target.insert(
            "quantum_origin".to_string(),
            self.quantum_origin
                .as_ref()
                .map(|s| Value::String(s.clone()))
                .unwrap_or(Value::Null),
        );
        target.insert(
            "quantum_destination".to_string(),
            self.quantum_destination
                .as_ref()
                .map(|s| Value::String(s.clone()))
                .unwrap_or(Value::Null),
        );
        target.insert(
            "quantum_eta_seconds".to_string(),
            self.quantum_eta_seconds
                .map(|n| json!(n))
                .unwrap_or(Value::Null),
        );
        target.insert(
            "quantum_remaining_m".to_string(),
            self.quantum_remaining_m
                .map(|n| json!(n))
                .unwrap_or(Value::Null),
        );
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct QuantumTrackerState {
    pub updated_at: Option<f64>,
    pub started_at: Option<f64>,
    pub destination_id: Option<String>,
    pub reading: Option<QuantumReading>,
    pub location: Option<String>,
    pub location_at: Option<f64>,
    pub observed_at: Option<f64>,
    pub target: Option<String>,
    pub target_at: Option<f64>,
}

pub fn track_quantum(
    previous: &QuantumTrackerState,
    frame: &Map<String, Value>,
    now: f64,
) -> QuantumTrackerState {
    let source_available = frame.get("source_state").and_then(|v| v.as_str()) == Some("available");
    let movement = frame.get("movement_state").and_then(|v| v.as_str());
    if !source_available || matches!(movement, Some("on_foot" | "eva")) {
        return QuantumTrackerState::default();
    }

    let travel = frame.get("quantum_travel").and_then(|v| v.as_object());
    let destination_id = frame
        .get("local_quantum_destination_id")
        .and_then(|v| v.as_str())
        .filter(|s| is_quantum_waypoint_id(s))
        .map(|s| s.to_string());
    let destination = frame
        .get("local_quantum_destination")
        .and_then(|v| v.as_str())
        .filter(|s| is_location_name(s))
        .map(|s| s.to_string());

    let same_target = destination_id.is_none()
        || previous.destination_id.is_none()
        || destination_id == previous.destination_id;

    let travel_state = travel.and_then(|t| t.get("state")).and_then(|v| v.as_str());
    if travel_state == Some("traveling") {
        let t = travel.unwrap();
        let active = previous
            .reading
            .as_ref()
            .is_some_and(|r| r.quantum_state == "traveling");
        let departure = if active {
            previous.reading.as_ref().and_then(|r| r.quantum_origin.clone())
        } else if previous.location_at.is_some_and(|lat| now - lat <= 15_000.0) {
            previous.location.clone()
        } else {
            None
        };
        let remembered = if same_target {
            if active {
                previous
                    .reading
                    .as_ref()
                    .and_then(|r| r.quantum_destination.clone())
            } else if previous.target_at.is_some_and(|tat| now - tat <= 15_000.0) {
                previous.target.clone()
            } else {
                None
            }
        } else {
            None
        };

        let bounded = |val: Option<&Value>, max: f64| -> Option<f64> {
            let n = val?.as_f64()?;
            if n.is_finite() && n >= 0.0 && n <= max {
                Some(n)
            } else {
                None
            }
        };

        let started_at = if active {
            previous.started_at
        } else if previous.observed_at.is_some_and(|obs| now - obs <= 6000.0) {
            Some(now)
        } else {
            None
        };
        let observed_id = if active || previous.target_at.is_some_and(|tat| now - tat <= 15_000.0) {
            previous.destination_id.clone()
        } else {
            None
        };

        return QuantumTrackerState {
            updated_at: Some(now),
            started_at,
            destination_id: destination_id.or(observed_id),
            reading: Some(QuantumReading {
                quantum_state: "traveling".to_string(),
                quantum_origin: departure,
                quantum_destination: destination.or(remembered),
                quantum_eta_seconds: bounded(t.get("eta_seconds"), 86_400.0),
                quantum_remaining_m: bounded(t.get("remaining_distance_m"), 1e15),
            }),
            ..Default::default()
        };
    }

    if travel.is_none()
        && previous.reading.is_some()
        && previous.updated_at.is_some_and(|u| now - u < 750.0)
    {
        return previous.clone();
    }

    let location_candidate = frame
        .get("location_path")
        .and_then(|v| v.as_str())
        .and_then(|path| {
            path.split(" › ")
                .filter(|p| is_location_name(p))
                .last()
                .map(|s| s.to_string())
        })
        .or_else(|| {
            frame
                .get("location_label")
                .and_then(|v| v.as_str())
                .and_then(|lbl| lbl.split(", ").next().map(|s| s.to_string()))
        });

    let mut next = if let Some(loc) = location_candidate.filter(|l| is_location_name(l)) {
        QuantumTrackerState {
            location: Some(loc),
            location_at: Some(now),
            observed_at: Some(now),
            ..Default::default()
        }
    } else if previous.reading.is_none() {
        QuantumTrackerState {
            location: previous.location.clone(),
            location_at: previous.location_at,
            observed_at: Some(now),
            ..Default::default()
        }
    } else {
        QuantumTrackerState {
            observed_at: Some(now),
            ..Default::default()
        }
    };

    if travel_state == Some("aligning") {
        let retained = same_target && previous.target_at.is_some_and(|tat| now - tat <= 15_000.0);
        if destination.is_some() || destination_id.is_some() || retained {
            next.target = destination
                .clone()
                .or_else(|| if retained { previous.target.clone() } else { None });
            next.target_at = if destination.is_some() || destination_id.is_some() {
                Some(now)
            } else {
                previous.target_at
            };
            next.destination_id = destination_id
                .or_else(|| if retained { previous.destination_id.clone() } else { None });
        }
    }

    next
}

#[derive(Clone)]
pub struct CockpitCadence {
    interval: Duration,
    inner: Arc<Mutex<CadenceInner>>,
    notify: Arc<Notify>,
}

struct CadenceInner {
    pending: VecDeque<Map<String, Value>>,
    next_at: Option<Instant>,
}

impl CockpitCadence {
    pub fn new(interval_ms: u64) -> Self {
        Self {
            interval: Duration::from_millis(interval_ms),
            inner: Arc::new(Mutex::new(CadenceInner {
                pending: VecDeque::with_capacity(8),
                next_at: None,
            })),
            notify: Arc::new(Notify::new()),
        }
    }

    pub fn enqueue_frame(&self, frame: Map<String, Value>) {
        let mut guard = self.inner.lock().unwrap();
        if guard.pending.len() == 8 {
            guard.pending.pop_front();
        }
        guard.pending.push_back(frame);
        drop(guard);
        self.notify.notify_one();
    }

    pub async fn next(&self) -> Option<Map<String, Value>> {
        loop {
            let sleep_dur = {
                let mut guard = self.inner.lock().unwrap();
                if let Some(urgent) = guard.pending.pop_front() {
                    guard.next_at = Some(Instant::now() + self.interval);
                    return Some(urgent);
                }
                match guard.next_at {
                    None => {
                        guard.next_at = Some(Instant::now() + self.interval);
                        return None;
                    }
                    Some(deadline) => {
                        let now = Instant::now();
                        if now >= deadline {
                            guard.next_at = Some(now + self.interval);
                            return None;
                        }
                        deadline - now
                    }
                }
            };

            let notified = self.notify.notified();
            tokio::select! {
                _ = tokio::time::sleep(sleep_dur) => {
                    let mut guard = self.inner.lock().unwrap();
                    guard.next_at = Some(Instant::now() + self.interval);
                    return guard.pending.pop_front();
                }
                _ = notified => {
                    // Loop back to pop any newly enqueued urgent frame immediately.
                }
            }
        }
    }
}

impl FrameEnqueuer for CockpitCadence {
    fn enqueue(&mut self, frame: Map<String, Value>) {
        self.enqueue_frame(frame);
    }
}

pub fn encode_cockpit_snapshot(
    frame: &Map<String, Value>,
    sequence: u64,
) -> Result<Vec<u8>, String> {
    let base_bytes = encode_game_snapshot(frame, sequence)?;
    let base_val: Value = serde_json::from_slice(&base_bytes).map_err(|e| e.to_string())?;
    let base = base_val.as_object().unwrap();
    let source_state = base
        .get("source_state")
        .and_then(|v| v.as_str())
        .unwrap_or("unavailable");
    let available = source_state == "available";

    let mut data = Map::with_capacity(COCKPIT_FIELDS.len() + 3);
    data.insert("schema_version".to_string(), json!(2));
    data.insert("sequence".to_string(), json!(sequence));
    data.insert(
        "source_state".to_string(),
        Value::String(source_state.to_string()),
    );

    for &key in COCKPIT_FIELDS {
        let mut value: Value = if let Some(b_val) = base.get(key) {
            b_val.clone()
        } else {
            frame.get(key).cloned().unwrap_or(Value::Null)
        };

        if key == "actor_status" && !frame.contains_key(key) {
            value = actor_signal(None, frame, 0.0, |_| {}, false)
                .map(|s| Value::String(s.state))
                .unwrap_or(Value::Null);
        }
        if let Some(light) = key.strip_prefix("warning_") {
            value = frame
                .get("annunciators")
                .and_then(|v| v.as_object())
                .and_then(|a| a.get(light))
                .cloned()
                .unwrap_or(Value::Null);
        }
        if key == "shield_faces_pct" {
            value = shield_face_percentages(frame)
                .map(|faces| {
                    Value::Array(
                        faces
                            .into_iter()
                            .map(|f| f.map(|n| json!(n)).unwrap_or(Value::Null))
                            .collect(),
                    )
                })
                .unwrap_or(Value::Null);
        }
        if key == "ship_model" {
            let primary = value.as_str().filter(|s| is_ship_model(s)).map(|s| s.to_string());
            let fallback = frame
                .get("ship_class")
                .and_then(|v| v.as_str())
                .filter(|s| is_ship_model(s))
                .map(|s| s.to_string());
            value = primary
                .or(fallback)
                .map(Value::String)
                .unwrap_or(Value::Null);
        }

        data.insert(
            key.to_string(),
            if available { value } else { Value::Null },
        );
    }

    let bytes = serde_json::to_vec(&Value::Object(data)).map_err(|e| e.to_string())?;
    parse_cockpit(&bytes)?;
    Ok(bytes)
}

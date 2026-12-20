use crate::preview::frame::preview_frame;
use crate::preview::location_log::{
    current_env_map, quantum_destination_from_log, with_log_location_env, LogTravel,
};
use crate::preview::snapshot::{
    encode_cockpit_snapshot, encode_game_snapshot, escape_pipe_json, queue_casualty_frame,
    track_quantum, CasualtyState, CockpitCadence, QuantumTrackerState,
};
use bytes::{Buf, BufMut, Bytes};
use futures_util::StreamExt;
use http::uri::PathAndQuery;
use serde_json::{json, Map, Value};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tonic::client::Grpc;
use tonic::codec::{Codec, DecodeBuf, Decoder, EncodeBuf, Encoder};
use tonic::metadata::MetadataValue;
use tonic::transport::{Channel, Endpoint};
use tonic::{Code, Request, Status, Streaming};

pub const DEFAULT_GRPC_ENDPOINT: &str = "http://127.0.0.1:2942";
pub const TELEMETRY_STREAM_PATH: &str = "/sc.game.telemetry.v1.GameTelemetryService/TelemetryStream";
pub const MAX_GRPC_FRAME_BYTES: usize = 256 * 1024;

/// Raw bytes codec matching `() => Buffer.alloc(0)` request and raw protobuf frame response.
#[derive(Debug, Clone, Default)]
pub struct RawBytesCodec;

#[derive(Debug, Clone, Default)]
pub struct RawBytesEncoder;

#[derive(Debug, Clone, Default)]
pub struct RawBytesDecoder;

impl Codec for RawBytesCodec {
    type Encode = Vec<u8>;
    type Decode = Bytes;
    type Encoder = RawBytesEncoder;
    type Decoder = RawBytesDecoder;

    fn encoder(&mut self) -> Self::Encoder {
        RawBytesEncoder
    }

    fn decoder(&mut self) -> Self::Decoder {
        RawBytesDecoder
    }
}

impl Encoder for RawBytesEncoder {
    type Item = Vec<u8>;
    type Error = Status;

    fn encode(&mut self, item: Self::Item, dst: &mut EncodeBuf<'_>) -> Result<(), Self::Error> {
        dst.put_slice(&item);
        Ok(())
    }
}

impl Decoder for RawBytesDecoder {
    type Item = Bytes;
    type Error = Status;

    fn decode(&mut self, src: &mut DecodeBuf<'_>) -> Result<Option<Self::Item>, Self::Error> {
        let len = src.remaining();
        if len == 0 {
            // An empty 0-byte protobuf message is valid in proto2/proto3!
            return Ok(Some(Bytes::new()));
        }
        Ok(Some(src.copy_to_bytes(len)))
    }
}

pub fn is_valid_game_passphrase(passphrase: &str) -> bool {
    !passphrase.is_empty()
        && passphrase.len() <= 128
        && passphrase == passphrase.trim()
        && passphrase.bytes().all(|b| (0x20..=0x7E).contains(&b))
}

pub fn is_auth_error(code: Code) -> bool {
    matches!(code, Code::Unauthenticated | Code::PermissionDenied)
}

pub async fn open_telemetry_stream(
    endpoint_url: &str,
    passphrase: &str,
    timeout: Option<Duration>,
) -> Result<Streaming<Bytes>, Status> {
    let mut ep = Endpoint::from_shared(endpoint_url.to_string())
        .map_err(|e| Status::invalid_argument(format!("Invalid endpoint: {e}")))?;
    if let Some(t) = timeout {
        ep = ep.connect_timeout(t);
    }
    let channel: Channel = ep
        .connect()
        .await
        .map_err(|e| Status::unavailable(format!("Feed unavailable: {e}")))?;

    let mut grpc = Grpc::new(channel).max_decoding_message_size(MAX_GRPC_FRAME_BYTES);
    grpc.ready()
        .await
        .map_err(|e| Status::unavailable(format!("Service not ready: {e}")))?;

    let mut req = Request::new(Vec::new());
    if let Some(t) = timeout {
        req.set_timeout(t);
    }
    let auth_header = format!("Bearer {passphrase}");
    let auth_val = MetadataValue::try_from(auth_header)
        .map_err(|_| Status::invalid_argument("Invalid passphrase header"))?;
    req.metadata_mut().insert("authorization", auth_val);

    let path = PathAndQuery::from_static(TELEMETRY_STREAM_PATH);
    let resp = grpc
        .server_streaming(req, path, RawBytesCodec)
        .await?;
    Ok(resp.into_inner())
}

pub fn unavailable_frame(reason: &str) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert(
        "source_state".to_string(),
        Value::String("unavailable".to_string()),
    );
    m.insert("reason".to_string(), Value::String(reason.to_string()));
    m
}

fn map_grpc_reason(status: &Status) -> &'static str {
    match status.code() {
        Code::Unavailable => "feed_unavailable",
        Code::DeadlineExceeded => "no_frame_within_5_seconds",
        c if is_auth_error(c) => "game_passphrase_required_or_rejected",
        _ => "could_not_read_frame",
    }
}

pub async fn read_single_frame(endpoint_url: &str, passphrase: &str) -> Map<String, Value> {
    let deadline = Duration::from_secs(5);
    let fut = async {
        let mut stream = open_telemetry_stream(endpoint_url, passphrase, Some(deadline)).await?;
        match stream.next().await {
            Some(Ok(bytes)) => preview_frame(&bytes, false)
                .map_err(|e| Status::internal(format!("Decode failed: {e}"))),
            Some(Err(status)) => Err(status),
            None => Ok(unavailable_frame("stream_ended")),
        }
    };

    match tokio::time::timeout(deadline, fut).await {
        Ok(Ok(frame)) => frame,
        Ok(Err(status)) => unavailable_frame(map_grpc_reason(&status)),
        Err(_) => unavailable_frame("no_frame_within_5_seconds"),
    }
}

/// Sample desktop preview directly in-process (replaces spawning `node.exe preview/game.mjs --desktop-preview-faces`).
pub async fn desktop_preview_sample(
    endpoint_url: &str,
    passphrase: &str,
    include_faces: bool,
    env_override: Option<std::collections::HashMap<String, String>>,
) -> Result<(Map<String, Value>, Option<String>), String> {
    let raw_frame = read_single_frame(endpoint_url, passphrase).await;
    let reason = raw_frame
        .get("reason")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let env_map = env_override.unwrap_or_else(current_env_map);
    let located = with_log_location_env(&raw_frame, &env_map, false);
    let trip = track_quantum(&QuantumTrackerState::default(), &located, 0.0);
    let mut merged = located;
    if let Some(ref q_reading) = trip.reading {
        q_reading.apply_to(&mut merged);
    }
    let cockpit_bytes = encode_cockpit_snapshot(&merged, 1)?;
    let cockpit_val: Value = serde_json::from_slice(&cockpit_bytes).map_err(|e| e.to_string())?;
    let mut reading = cockpit_val.as_object().unwrap().clone();
    if !include_faces {
        reading.remove("shield_faces_pct");
    }
    Ok((reading, reason))
}

/// Persistent background gRPC cockpit subscriber used both by in-process sharing and `--stream-cockpit`.
pub struct CockpitStreamSession {
    state: Arc<Mutex<StreamSessionState>>,
    cadence: CockpitCadence,
    first_frame: Arc<tokio::sync::Notify>,
    stop_tx: tokio::sync::watch::Sender<bool>,
    epoch_instant: Instant,
    epoch_unix_ms: f64,
}

#[derive(Default)]
struct StreamSessionState {
    latest: Option<Map<String, Value>>,
    received_ms: Option<f64>,
    casualty: CasualtyState,
    quantum: QuantumTrackerState,
    auth_rejected: bool,
    first_signaled: bool,
}

impl CockpitStreamSession {
    pub fn start(endpoint_url: String, passphrase: String) -> Self {
        let epoch_instant = Instant::now();
        let epoch_unix_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64()
            * 1000.0;
        let state = Arc::new(Mutex::new(StreamSessionState::default()));
        let cadence = CockpitCadence::new(3000);
        let first_frame = Arc::new(tokio::sync::Notify::new());
        let (stop_tx, mut stop_rx) = tokio::sync::watch::channel(false);

        let state_bg = Arc::clone(&state);
        let mut cadence_bg = cadence.clone();
        let first_bg = Arc::clone(&first_frame);

        tokio::spawn(async move {
            loop {
                if *stop_rx.borrow() {
                    break;
                }
                let connect_res = open_telemetry_stream(&endpoint_url, &passphrase, None).await;
                match connect_res {
                    Ok(mut stream) => loop {
                        let next_item = tokio::select! {
                            _ = stop_rx.changed() => None,
                            item = stream.next() => item,
                        };
                        if *stop_rx.borrow() {
                            return;
                        }
                        match next_item {
                            Some(Ok(bytes)) => {
                                let Ok(frame) = preview_frame(&bytes, false) else {
                                    continue;
                                };
                                let now = epoch_instant.elapsed().as_secs_f64() * 1000.0;
                                let mut guard = state_bg.lock().unwrap();
                                if guard.received_ms.is_some_and(|prev| now - prev > 6000.0) {
                                    guard.latest = None;
                                    guard.casualty = CasualtyState::default();
                                    guard.quantum = QuantumTrackerState::default();
                                }
                                guard.received_ms = Some(now);
                                let was_traveling = guard.quantum.reading.is_some();
                                guard.quantum = track_quantum(&guard.quantum, &frame, now);
                                let mut merged = frame;
                                if let Some(ref qr) = guard.quantum.reading {
                                    qr.apply_to(&mut merged);
                                }
                                if let Some(sa) = guard.quantum.started_at {
                                    merged.insert("local_quantum_started_at".to_string(), json!(sa));
                                }
                                if let Some(ref did) = guard.quantum.destination_id {
                                    merged.insert(
                                        "local_quantum_target_id".to_string(),
                                        Value::String(did.clone()),
                                    );
                                }
                                guard.casualty = queue_casualty_frame(
                                    &guard.casualty,
                                    &merged,
                                    now,
                                    &mut cadence_bg,
                                );
                                let now_traveling = guard.quantum.reading.is_some();
                                if was_traveling != now_traveling {
                                    let mut urgent = merged.clone();
                                    urgent.insert(
                                        "actor_status".to_string(),
                                        guard
                                            .casualty
                                            .signal
                                            .as_ref()
                                            .map(|s| Value::String(s.state.clone()))
                                            .unwrap_or(Value::Null),
                                    );
                                    cadence_bg.enqueue_frame(urgent);
                                }
                                guard.latest = Some(merged);
                                if !guard.first_signaled {
                                    guard.first_signaled = true;
                                    first_bg.notify_one();
                                }
                            }
                            Some(Err(status)) => {
                                let mut guard = state_bg.lock().unwrap();
                                guard.latest = None;
                                guard.casualty = CasualtyState::default();
                                guard.quantum = QuantumTrackerState::default();
                                if is_auth_error(status.code()) {
                                    guard.auth_rejected = true;
                                    if !guard.first_signaled {
                                        guard.first_signaled = true;
                                        first_bg.notify_one();
                                    }
                                    return;
                                }
                                break;
                            }
                            None => {
                                let mut guard = state_bg.lock().unwrap();
                                guard.latest = None;
                                guard.casualty = CasualtyState::default();
                                guard.quantum = QuantumTrackerState::default();
                                break;
                            }
                        }
                    },
                    Err(status) => {
                        let mut guard = state_bg.lock().unwrap();
                        guard.latest = None;
                        guard.casualty = CasualtyState::default();
                        guard.quantum = QuantumTrackerState::default();
                        if is_auth_error(status.code()) {
                            guard.auth_rejected = true;
                            if !guard.first_signaled {
                                guard.first_signaled = true;
                                first_bg.notify_one();
                            }
                            return;
                        }
                    }
                }

                tokio::select! {
                    _ = stop_rx.changed() => break,
                    _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                }
            }
        });

        Self {
            state,
            cadence,
            first_frame,
            stop_tx,
            epoch_instant,
            epoch_unix_ms,
        }
    }

    pub async fn next_snapshot(
        &self,
        sequence: u64,
        include_local_preview: bool,
        env_map: &std::collections::HashMap<String, String>,
    ) -> Result<Map<String, Value>, StreamError> {
        let need_wait = {
            let guard = self.state.lock().unwrap();
            sequence == 1 && guard.latest.is_none() && !guard.auth_rejected
        };
        if need_wait {
            let _ = tokio::time::timeout(
                Duration::from_millis(750),
                self.first_frame.notified(),
            )
            .await;
        }

        let urgent = self.cadence.next().await;
        let now = self.epoch_instant.elapsed().as_secs_f64() * 1000.0;

        let frame = {
            let guard = self.state.lock().unwrap();
            if guard.auth_rejected {
                return Err(StreamError::GamePassphraseRejected);
            }
            if let Some(u) = urgent {
                u
            } else {
                let fresh = guard
                    .latest
                    .as_ref()
                    .filter(|_| guard.received_ms.is_some_and(|r| now - r < 6000.0));
                if let Some(latest) = fresh {
                    let mut copy = latest.clone();
                    let active_status = guard
                        .casualty
                        .signal
                        .as_ref()
                        .filter(|sig| now - sig.at < 60_000.0)
                        .map(|sig| Value::String(sig.state.clone()))
                        .unwrap_or(Value::Null);
                    copy.insert("actor_status".to_string(), active_status);
                    copy
                } else {
                    let mut unavail = Map::new();
                    unavail.insert(
                        "source_state".to_string(),
                        Value::String("unavailable".to_string()),
                    );
                    unavail
                }
            }
        };

        let missing_destination = frame.get("quantum_state").and_then(|v| v.as_str())
            == Some("traveling")
            && frame
                .get("quantum_destination")
                .and_then(|v| v.as_str())
                .is_none();
        let local_started = frame
            .get("local_quantum_started_at")
            .and_then(|v| v.as_f64())
            .filter(|n| n.is_finite());
        let read_travel_log = missing_destination && local_started.is_some();

        let mut located =
            with_log_location_env(&frame, env_map, include_local_preview || read_travel_log);
        if missing_destination {
            let expected_id = frame
                .get("local_quantum_target_id")
                .and_then(|v| v.as_str());
            let from_log = if read_travel_log {
                let travel_obj: Option<LogTravel> = located
                    .get("local_travel")
                    .and_then(|v| serde_json::from_value(v.clone()).ok());
                quantum_destination_from_log(
                    travel_obj.as_ref(),
                    local_started.map(|s| self.epoch_unix_ms + s),
                    expected_id,
                )
            } else {
                None
            };
            let resolved = from_log.or_else(|| expected_id.map(|s| s.to_string()));
            located.insert(
                "quantum_destination".to_string(),
                resolved.map(Value::String).unwrap_or(Value::Null),
            );
        }

        let bytes = encode_cockpit_snapshot(&located, sequence)
            .map_err(StreamError::Encoding)?;
        let val: Value = serde_json::from_slice(&bytes)
            .map_err(|e| StreamError::Encoding(e.to_string()))?;
        Ok(val.as_object().unwrap().clone())
    }

    pub fn stop(&self) {
        let _ = self.stop_tx.send(true);
    }
}

impl Drop for CockpitStreamSession {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamError {
    GamePassphraseRejected,
    Encoding(String),
}

pub fn format_instrument_line(frame: &Map<String, Value>) -> String {
    if frame.get("source_state").and_then(|v| v.as_str()) != Some("available") {
        let reason = frame
            .get("reason")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown");
        return format!("Game feed unavailable ({reason})");
    }
    let fmt_reading = |key: &str, unit: &str| -> String {
        match frame.get(key).and_then(|v| v.as_f64()).filter(|n| n.is_finite()) {
            Some(v) => format!("{v:.1}{unit}"),
            None => "--".to_string(),
        }
    };
    let movement = frame
        .get("movement_state")
        .and_then(|v| v.as_str())
        .unwrap_or("--");
    [
        movement.to_string(),
        format!("Speed {}", fmt_reading("ship_speed_raw", " m/s")),
        format!("Heading {}", fmt_reading("heading_raw", " deg")),
        format!("H2 {}", fmt_reading("hydrogen_fuel_pct", "%")),
        format!("Boost {}", fmt_reading("boost_reserve_pct", "%")),
        format!("Health {}", fmt_reading("player_health_pct", "%")),
    ]
    .join(" | ")
}

/// CLI implementation of `node preview/game.mjs --passphrase-stdin [...]`
pub async fn run_game_cli(args: &[String], endpoint_url: &str) -> i32 {
    use tokio::io::{AsyncBufReadExt, BufReader};

    let mut args_vec: Vec<String> = args.to_vec();
    let stdin_passphrase = args_vec.first().map(|s| s.as_str()) == Some("--passphrase-stdin");
    if stdin_passphrase {
        args_vec.remove(0);
    }

    let mut stdin_lines = if stdin_passphrase {
        Some(BufReader::new(tokio::io::stdin()).lines())
    } else {
        None
    };

    let passphrase = if let Some(ref mut lines) = stdin_lines {
        match lines.next_line().await {
            Ok(Some(line)) => line,
            _ => String::new(),
        }
    } else {
        String::new()
    };

    if !is_valid_game_passphrase(&passphrase) {
        eprintln!("Star Citizen 5.0 requires a valid game passphrase via --passphrase-stdin.");
        return 24;
    }

    if args_vec.is_empty() {
        let frame = read_single_frame(endpoint_url, &passphrase).await;
        println!(
            "{}",
            serde_json::to_string_pretty(&Value::Object(frame)).unwrap()
        );
        return 0;
    }

    match args_vec[0].as_str() {
        "--snapshot" if args_vec.len() == 1 => {
            let frame = read_single_frame(endpoint_url, &passphrase).await;
            match encode_game_snapshot(&frame, 1) {
                Ok(bytes) => {
                    println!("{}", String::from_utf8_lossy(&bytes));
                    0
                }
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            }
        }
        "--desktop-preview" | "--desktop-preview-faces" if args_vec.len() == 1 => {
            let include_faces = args_vec[0] == "--desktop-preview-faces";
            match desktop_preview_sample(endpoint_url, &passphrase, include_faces, None).await {
                Ok((reading, reason)) => {
                    let msg = serde_json::to_string(&json!({
                        "reading": reading,
                        "reason": reason,
                    }))
                    .unwrap();
                    println!("{}", escape_pipe_json(&msg));
                    0
                }
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            }
        }
        "--cockpit" if args_vec.len() <= 2 => {
            let seq: u64 = match args_vec.get(1) {
                Some(s) => match s.parse::<u64>() {
                    Ok(n) if n >= 1 => n,
                    _ => {
                        eprintln!("Invalid sequence number");
                        return 1;
                    }
                },
                None => 1,
            };
            let frame = read_single_frame(endpoint_url, &passphrase).await;
            if stdin_passphrase
                && frame.get("reason").and_then(|v| v.as_str())
                    == Some("game_passphrase_required_or_rejected")
            {
                println!("!game-passphrase");
                return 0;
            }
            let located = with_log_location_env(&frame, &current_env_map(), false);
            match encode_cockpit_snapshot(&located, seq) {
                Ok(bytes) => {
                    println!("{}", escape_pipe_json(&String::from_utf8_lossy(&bytes)));
                    0
                }
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            }
        }
        "--stream-cockpit" => {
            let include_desktop = args_vec.get(1).map(|s| s.as_str()) == Some("--desktop");
            let session =
                CockpitStreamSession::start(endpoint_url.to_string(), passphrase.clone());
            let env_map = current_env_map();
            if let Some(ref mut lines) = stdin_lines {
                while let Ok(Some(line)) = lines.next_line().await {
                    let trimmed = line.trim_end();
                    if trimmed.is_empty()
                        || trimmed.len() > 16
                        || trimmed.starts_with('0')
                        || !trimmed.chars().all(|c| c.is_ascii_digit())
                    {
                        break;
                    }
                    let Ok(seq) = trimmed.parse::<u64>() else {
                        break;
                    };
                    match session.next_snapshot(seq, include_desktop, &env_map).await {
                        Ok(reading) => {
                            let message = if include_desktop {
                                serde_json::to_string(&json!({ "reading": reading })).unwrap()
                            } else {
                                serde_json::to_string(&Value::Object(reading)).unwrap()
                            };
                            println!("{}", escape_pipe_json(&message));
                        }
                        Err(StreamError::GamePassphraseRejected) => {
                            println!("!game-passphrase");
                            break;
                        }
                        Err(StreamError::Encoding(e)) => {
                            eprintln!("{e}");
                            return 1;
                        }
                    }
                }
            }
            session.stop();
            0
        }
        "--check-location" if args_vec.len() <= 2 => {
            let seconds: u64 = match args_vec.get(1) {
                Some(s) => match s.parse::<u64>() {
                    Ok(n) if (1..=60).contains(&n) => n,
                    _ => {
                        eprintln!("Choose a duration from 1 to 60 seconds.");
                        return 1;
                    }
                },
                None => 15,
            };
            run_check_location(endpoint_url, &passphrase, seconds).await
        }
        "--watch-damage" if args_vec.len() <= 2 => {
            let seconds: u64 = match args_vec.get(1) {
                Some(s) => match s.parse::<u64>() {
                    Ok(n) if (1..=3600).contains(&n) => n,
                    _ => {
                        eprintln!("Choose a duration from 1 to 3600 seconds.");
                        return 1;
                    }
                },
                None => 60,
            };
            run_watch_damage(endpoint_url, &passphrase, seconds).await
        }
        "--watch" if args_vec.len() == 1 => {
            println!("Live local instruments (Ctrl+C to stop)");
            loop {
                let frame = read_single_frame(endpoint_url, &passphrase).await;
                println!("{}", format_instrument_line(&frame));
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => break,
                    _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                }
            }
            0
        }
        _ => {
            eprintln!("Usage: wyvern-cli game --passphrase-stdin [--check-location [seconds] | --watch | --watch-damage [seconds] | --snapshot | --cockpit]");
            2
        }
    }
}

async fn run_check_location(endpoint_url: &str, passphrase: &str, seconds: u64) -> i32 {
    let mut frames = 0u64;
    let mut no_actor_state = 0u64;
    let mut no_location = 0u64;
    let mut empty_hierarchy = 0u64;
    let mut unrecognized = 0u64;
    let mut resolved = 0u64;
    let mut observations: Vec<Value> = Vec::new();
    let mut seen_keys = std::collections::HashSet::new();
    let mut ended = "sample_complete".to_string();

    let deadline = Duration::from_secs(seconds);
    let res = tokio::time::timeout(deadline, async {
        let mut stream = open_telemetry_stream(endpoint_url, passphrase, Some(deadline)).await?;
        while let Some(item) = stream.next().await {
            let bytes = item?;
            let Ok(frame) = preview_frame(&bytes, true) else {
                continue;
            };
            frames += 1;
            let details = frame.get("location_details").and_then(|v| v.as_object());
            let actor_present = details
                .and_then(|d| d.get("actor_state_present"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let loc_present = details
                .and_then(|d| d.get("location_present"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let places = details
                .and_then(|d| d.get("places"))
                .and_then(|v| v.as_array());
            if !actor_present {
                no_actor_state += 1;
            } else if !loc_present {
                no_location += 1;
            } else if places.is_none_or(|p| p.is_empty()) {
                empty_hierarchy += 1;
            } else {
                let label = frame.get("location_label").cloned().unwrap_or(Value::Null);
                if label.is_null() {
                    unrecognized += 1;
                } else {
                    resolved += 1;
                }
                let obs = json!({
                    "label": label,
                    "places": places.unwrap(),
                });
                let key = serde_json::to_string(&obs).unwrap();
                if observations.len() < 12 && seen_keys.insert(key) {
                    observations.push(obs);
                }
            }
        }
        Ok::<(), Status>(())
    })
    .await;

    if let Ok(Err(status)) = res {
        if status.code() != Code::DeadlineExceeded {
            ended = format!("{:?}", status.code()).to_uppercase();
        }
    }

    let report = json!({
        "counts": {
            "frames": frames,
            "no_actor_state": no_actor_state,
            "no_location": no_location,
            "empty_hierarchy": empty_hierarchy,
            "unrecognized": unrecognized,
            "resolved": resolved,
        },
        "ended": ended,
        "observations": observations,
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
    0
}

async fn run_watch_damage(endpoint_url: &str, passphrase: &str, seconds: u64) -> i32 {
    let mut previous: Option<Map<String, Value>> = None;
    let mut frames = 0u64;
    let mut hull_frames = 0u64;
    let mut exit_code = 0;

    let deadline = Duration::from_secs(seconds);
    let res = tokio::time::timeout(deadline, async {
        let mut stream = open_telemetry_stream(endpoint_url, passphrase, Some(deadline)).await?;
        while let Some(item) = stream.next().await {
            let bytes = item?;
            let Ok(frame) = preview_frame(&bytes, false) else {
                continue;
            };
            frames += 1;
            if frame
                .get("vehicle_health_raw")
                .is_some_and(|v| !v.is_null())
            {
                hull_frames += 1;
            }
            let mut current = Map::new();
            current.insert(
                "ship".to_string(),
                frame.get("ship_model").cloned().unwrap_or(Value::Null),
            );
            current.insert(
                "hull_raw".to_string(),
                frame
                    .get("vehicle_health_raw")
                    .cloned()
                    .unwrap_or(Value::Null),
            );
            current.insert(
                "shield_raw".to_string(),
                frame
                    .get("shield_level_raw")
                    .cloned()
                    .unwrap_or(Value::Null),
            );
            current.insert(
                "shield_faces_raw".to_string(),
                frame
                    .get("shield_faces_raw")
                    .cloned()
                    .unwrap_or(Value::Null),
            );
            let ann = frame.get("annunciators").and_then(|v| v.as_object());
            for key in [
                "hit", "thrust", "power", "weapons", "shields", "cooling", "quantum", "radar",
                "missile",
            ] {
                let val = ann.and_then(|a| a.get(key)).cloned().unwrap_or(Value::Null);
                current.insert(format!("warning_{key}"), val);
            }
            let changes: Map<String, Value> = match previous {
                Some(ref prev) => current
                    .iter()
                    .filter(|(k, v)| prev.get(*k) != Some(*v))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
                None => current.clone(),
            };
            let events: Vec<Value> = frame
                .get("actor_events")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            if !changes.is_empty() || !events.is_empty() {
                let mut line_obj = Map::new();
                line_obj.insert(
                    "time".to_string(),
                    Value::String(
                        chrono::Utc::now()
                            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                    ),
                );
                line_obj.insert(
                    "type".to_string(),
                    Value::String(
                        if previous.is_some() {
                            "update"
                        } else {
                            "baseline"
                        }
                        .to_string(),
                    ),
                );
                for (k, v) in changes {
                    line_obj.insert(k, v);
                }
                if !events.is_empty() {
                    line_obj.insert("actor_events".to_string(), Value::Array(events));
                }
                println!("{}", serde_json::to_string(&Value::Object(line_obj)).unwrap());
            }
            previous = Some(current);
        }
        Ok::<(), Status>(())
    })
    .await;

    if let Ok(Err(status)) = res {
        if status.code() != Code::DeadlineExceeded {
            eprintln!("Damage watch ended: {:?}", status.code());
            exit_code = 1;
        }
    }

    println!(
        "{}",
        serde_json::to_string(&json!({
            "type": "summary",
            "frames": frames,
            "hull_frames": hull_frames,
        }))
        .unwrap()
    );
    if frames == 0 {
        eprintln!("No game telemetry frames received.");
        exit_code = 1;
    }
    exit_code
}

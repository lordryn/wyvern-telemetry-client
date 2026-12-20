use crate::preview::grpc::{is_valid_game_passphrase, CockpitStreamSession, StreamError, DEFAULT_GRPC_ENDPOINT};
use crate::preview::snapshot::escape_pipe_json;
use crate::protocol::client_token::{verified_legacy_routes, verified_routes, VerifiedRoutes};
use crate::protocol::cockpit::QUANTUM_FIELDS;
use crate::windows::cockpit_display::merge_accepted_payload;
use crate::windows::credentials::{forget_client_token, read_client_token, write_client_token};
use crate::windows::game_feed::{build_game_log_env, find_star_citizen_processes, get_ship_loss_log_path};
use crate::windows::ship_loss::{
    enable_kill_credit, read_ship_loss, test_local_death, update_local_respawn, ShipLossCursor,
};
use chrono::Utc;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tokio::sync::watch;
use uuid::Uuid;

pub const EXIT_TOKEN_REJECTED: i32 = 23;
pub const EXIT_GAME_PASSPHRASE_REJECTED: i32 = 24;
pub const EXIT_INVALID_TOKEN: i32 = 25;
pub const EXIT_LEGACY_UNROUTED: i32 = 26;

pub const SYNTHETIC_SAMPLE_PAYLOAD: &str = r#"{"schema_version":1,"sequence":42,"source_state":"available","player_health_pct":74,"ship_shield_pct":62,"ship_state":"in_flight"}"#;

#[derive(Debug, Clone)]
pub enum SenderError {
    TokenRejected(String),
    GamePassphraseRejected(String),
    InvalidToken(String),
    LegacyTokenUnsupported(String),
    HttpStatus { status: u16, operation: String },
    CockpitFeed(String),
    UnexpectedReceipt(String),
    Transport(String),
    Other(String),
}

impl SenderError {
    pub fn desktop_exit_code(&self) -> i32 {
        match self {
            Self::TokenRejected(_) => EXIT_TOKEN_REJECTED,
            Self::GamePassphraseRejected(_) => EXIT_GAME_PASSPHRASE_REJECTED,
            Self::InvalidToken(_) => EXIT_INVALID_TOKEN,
            Self::LegacyTokenUnsupported(_) => EXIT_LEGACY_UNROUTED,
            _ => 1,
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::TokenRejected(m)
            | Self::GamePassphraseRejected(m)
            | Self::InvalidToken(m)
            | Self::LegacyTokenUnsupported(m)
            | Self::CockpitFeed(m)
            | Self::UnexpectedReceipt(m)
            | Self::Transport(m)
            | Self::Other(m) => m.clone(),
            Self::HttpStatus { status, operation } => {
                format!("Server returned HTTP {status} for {operation}")
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct VerifiedClientCredential {
    pub raw_token: String,
    pub bearer: String,
    pub routes: VerifiedRoutes,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyntheticRun {
    pub id: String,
    pub base: i64,
}

#[derive(Debug, Clone)]
pub struct ServerCapabilities {
    pub generation: i64,
    pub shard_supported: bool,
    pub quantum_supported: bool,
    pub location_detail_supported: bool,
    pub shield_faces_supported: bool,
    pub target_class_supported: bool,
    pub vehicle_credit_supported: bool,
    pub kill_credit_supported: bool,
}

#[derive(Debug, Clone)]
pub enum StreamUiEvent {
    LocalTarget(String),
    Accepted {
        view: Map<String, Value>,
        sequence: u64,
        received_at: String,
    },
}

fn legacy_token_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\Awvn_client_[A-Za-z0-9_-]{43}\z").unwrap())
}

fn signed_token_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"\A(?:wvn2|wvn3\.[A-Za-z0-9_-]{1,348})\.[A-Za-z0-9_-]{1,348}\.[A-Za-z0-9_-]{43}\.[A-Za-z0-9_-]{86}\z",
        )
        .unwrap()
    })
}

fn bounded_flat_json_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\s*\{[^{}\[\]]{1,512}\}\s*$").unwrap())
}

fn strict_millis_receipt_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z$").unwrap())
}

/// Verifies the complete signed connection token offline before creating an HTTP client.
pub fn verify_token_offline(
    token: &str,
    legacy_profile_path: Option<&Path>,
    require_bundled_runtime: bool,
) -> Result<VerifiedClientCredential, SenderError> {
    if legacy_token_regex().is_match(token) {
        if require_bundled_runtime {
            return Err(SenderError::LegacyTokenUnsupported(
                "The site issued a token without routing information. Use a compatible client until the site is updated.".to_string(),
            ));
        }
        let Some(profile_path) = legacy_profile_path.filter(|p| p.is_file()) else {
            return Err(SenderError::LegacyTokenUnsupported(
                "The site issued a token without routing information. Use a compatible client until the site is updated.".to_string(),
            ));
        };
        let profile_text = std::fs::read_to_string(profile_path).map_err(|_| {
            SenderError::InvalidToken(
                "Invalid token or untrusted server. Copy the complete token from My Telemetry."
                    .to_string(),
            )
        })?;
        let trimmed = profile_text
            .strip_suffix("\r\n")
            .or_else(|| profile_text.strip_suffix('\n'))
            .unwrap_or(&profile_text);
        let routes = verified_legacy_routes(trimmed, None).ok_or_else(|| {
            SenderError::InvalidToken(
                "Invalid token or untrusted server. Copy the complete token from My Telemetry."
                    .to_string(),
            )
        })?;
        return Ok(VerifiedClientCredential {
            raw_token: token.to_string(),
            bearer: token.to_string(),
            routes,
        });
    }

    if token.is_empty() || token.len() > 1024 || !signed_token_regex().is_match(token) {
        return Err(SenderError::InvalidToken(
            "Invalid token or untrusted server. Copy the complete token from My Telemetry."
                .to_string(),
        ));
    }

    let routes = verified_routes(token, None).ok_or_else(|| {
        SenderError::InvalidToken(
            "Invalid token or untrusted server. Copy the complete token from My Telemetry."
                .to_string(),
        )
    })?;
    let parts: Vec<&str> = token.split('.').collect();
    let secret = parts[parts.len() - 2];
    let bearer = format!("wvn_client_{secret}");
    Ok(VerifiedClientCredential {
        raw_token: token.to_string(),
        bearer,
        routes,
    })
}

fn build_http_client() -> Result<reqwest::Client, SenderError> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| SenderError::Transport(e.to_string()))
}

async fn read_bounded_body(mut resp: reqwest::Response) -> Result<String, SenderError> {
    let mut buf = Vec::new();
    while let Some(b) = resp
        .chunk()
        .await
        .map_err(|e| SenderError::Transport(e.to_string()))?
    {
        if buf.len() + b.len() > 8192 {
            return Err(SenderError::Other("Unexpected server response.".to_string()));
        }
        buf.extend_from_slice(&b);
    }
    String::from_utf8(buf).map_err(|_| SenderError::Other("Unexpected server response.".to_string()))
}

pub async fn verify_account_access(
    token_override: Option<&str>,
    save_on_success: bool,
    legacy_profile_path: Option<&Path>,
    require_bundled_runtime: bool,
) -> Result<VerifiedRoutes, SenderError> {
    let token = match token_override {
        Some(t) => t.to_string(),
        None => read_client_token()
            .map_err(|e| SenderError::Other(e.to_string()))?
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                SenderError::Other("No client token saved. Run Connect first.".to_string())
            })?,
    };

    let cred = verify_token_offline(&token, legacy_profile_path, require_bundled_runtime)?;
    let client = build_http_client()?;
    let url = format!("{}/api/telemetry/client/access", cred.routes.upload);
    let resp = client
        .get(&url)
        .header("authorization", format!("Bearer {}", cred.bearer))
        .send()
        .await
        .map_err(|e| SenderError::Transport(e.to_string()))?;

    let code = resp.status().as_u16();
    if code == 401 {
        return Err(SenderError::TokenRejected(
            "Token rejected. Check your token and account access.".to_string(),
        ));
    }
    if code != 204 {
        return Err(SenderError::Other(
            "Could not verify the token. Try again later.".to_string(),
        ));
    }
    if save_on_success {
        write_client_token(&cred.raw_token).map_err(|e| SenderError::Other(e.to_string()))?;
    }
    Ok(cred.routes)
}

#[derive(Default)]
struct RequestExtra<'a> {
    loss: Option<&'a str>,
    kill_credits: u32,
    vehicle_credits: u32,
    target_class: Option<&'a str>,
}

async fn invoke_synthetic_request(
    client: &reqwest::Client,
    origin: &str,
    bearer: &str,
    operation: &str,
    run: Option<&SyntheticRun>,
    payload: Option<&str>,
    extra: RequestExtra<'_>,
) -> Result<(Map<String, Value>, reqwest::header::HeaderMap), SenderError> {
    let url = match operation {
        "cockpit" => format!("{origin}/api/telemetry/client/cockpit/snapshot"),
        "stream" | "changes" => format!("{origin}/api/telemetry/client/cockpit/stream"),
        _ => format!("{origin}/api/telemetry/client/synthetic/{operation}"),
    };

    let mut req = if operation == "status" {
        client.get(&url)
    } else {
        client.post(&url)
    };
    req = req.header("authorization", format!("Bearer {bearer}"));

    if matches!(operation, "stream" | "changes") {
        req = req.header("x-sharing-consent", "cockpit-v2-continuous-command-owners");
    }
    if operation == "changes" {
        if let Some(loss) = extra.loss.filter(|s| !s.is_empty()) {
            req = req.header("x-ship-loss", loss);
        }
        if extra.vehicle_credits > 0 {
            if extra.vehicle_credits == 1 {
                if let Some(tc) = extra.target_class.filter(|s| !s.is_empty()) {
                    req = req.header("x-target-class", tc);
                }
            }
            req = req.header("x-vehicle-credits", extra.vehicle_credits.to_string());
        }
        if extra.kill_credits > 0 {
            req = req.header("x-kill-credits", extra.kill_credits.to_string());
        }
        req = req.header("x-cockpit-format", "changes");
    }
    if operation == "cockpit" {
        req = req.header("x-sharing-consent", "cockpit-v2-command-owners");
    }
    if let Some(r) = run {
        req = req
            .header("x-synthetic-run", &r.id)
            .header("x-base-generation", r.base.to_string());
    }
    if let Some(body) = payload {
        req = req
            .header("content-type", "application/json; charset=utf-8")
            .body(body.to_string());
    }

    let resp = req
        .send()
        .await
        .map_err(|e| SenderError::Transport(e.to_string()))?;
    let status = resp.status().as_u16();
    if status == 401 {
        return Err(SenderError::TokenRejected(
            "Wyvern rejected this PC's saved token. Open Account and paste the current token from My Telemetry.".to_string(),
        ));
    }
    if status != 200 {
        return Err(SenderError::HttpStatus {
            status,
            operation: operation.to_string(),
        });
    }
    let headers = resp.headers().clone();
    let json_text = read_bounded_body(resp).await?;
    if !bounded_flat_json_regex().is_match(&json_text) {
        return Err(SenderError::Other("Unexpected server response.".to_string()));
    }
    let val: Value = serde_json::from_str(&json_text)
        .map_err(|_| SenderError::Other("Unexpected server response.".to_string()))?;
    let obj = val
        .as_object()
        .cloned()
        .ok_or_else(|| SenderError::Other("Unexpected server response.".to_string()))?;
    Ok((obj, headers))
}

fn parse_status_capabilities(
    body: &Map<String, Value>,
    headers: &reqwest::header::HeaderMap,
    include_shield_faces: bool,
    include_kill_credit: bool,
) -> Result<ServerCapabilities, SenderError> {
    let generation = body
        .get("generation")
        .and_then(|v| v.as_i64())
        .ok_or_else(|| SenderError::Other("Unexpected generation.".to_string()))?;
    Ok(ServerCapabilities {
        generation,
        shard_supported: headers.contains_key("x-wyvern-shard"),
        quantum_supported: headers.contains_key("x-wyvern-quantum"),
        location_detail_supported: headers.contains_key("x-wyvern-location-detail"),
        shield_faces_supported: include_shield_faces
            && headers.contains_key("x-wyvern-shield-faces"),
        target_class_supported: include_kill_credit
            && headers.contains_key("x-wyvern-target-class"),
        vehicle_credit_supported: include_kill_credit
            && headers.contains_key("x-wyvern-vehicle-credit"),
        kill_credit_supported: include_kill_credit
            && headers.contains_key("x-wyvern-kill-credit"),
    })
}

fn bearer_sha256_tag(bearer: &str) -> String {
    hex::encode_upper(Sha256::digest(bearer.as_bytes()))
}

fn telemetry_data_dir() -> Result<PathBuf, SenderError> {
    let local_app_data = std::env::var("LOCALAPPDATA")
        .map_err(|_| SenderError::Other("LOCALAPPDATA is not set.".to_string()))?;
    Ok(PathBuf::from(local_app_data).join("Wyvern").join("Telemetry"))
}

#[cfg(windows)]
pub struct NamedWinMutex {
    handle: *mut std::ffi::c_void,
    held: bool,
}

#[cfg(windows)]
unsafe impl Send for NamedWinMutex {}

#[cfg(windows)]
impl NamedWinMutex {
    pub fn acquire(name: &str, timeout_ms: u32) -> Result<Self, SenderError> {
        use std::ptr;
        use windows_sys::Win32::Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0};
        use windows_sys::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};

        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let handle = unsafe { CreateMutexW(ptr::null(), 0, wide.as_ptr()) };
        if handle.is_null() {
            return Err(SenderError::Other("Could not open sharing mutex.".to_string()));
        }
        let wait = unsafe { WaitForSingleObject(handle, timeout_ms) };
        if wait != WAIT_OBJECT_0 && wait != WAIT_ABANDONED {
            unsafe { CloseHandle(handle) };
            return Err(SenderError::Other(
                "Another sharing command is running.".to_string(),
            ));
        }
        Ok(Self { handle, held: true })
    }

    pub fn release(&mut self) {
        if self.held && !self.handle.is_null() {
            unsafe {
                windows_sys::Win32::System::Threading::ReleaseMutex(self.handle);
            }
            self.held = false;
        }
    }
}

#[cfg(windows)]
impl Drop for NamedWinMutex {
    fn drop(&mut self) {
        self.release();
        if !self.handle.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.handle);
            }
        }
    }
}

async fn cleanup_existing_run_file(
    client: &reqwest::Client,
    origin: &str,
    bearer: &str,
    file: &Path,
) -> Result<(), SenderError> {
    if !file.exists() {
        return Ok(());
    }
    let raw = std::fs::read_to_string(file).map_err(|e| SenderError::Other(e.to_string()))?;
    let previous: SyntheticRun =
        serde_json::from_str(&raw).map_err(|e| SenderError::Other(e.to_string()))?;
    let (receipt, _) = invoke_synthetic_request(
        client,
        origin,
        bearer,
        "stop",
        Some(&previous),
        None,
        RequestExtra::default(),
    )
    .await
    .map_err(|e| {
        SenderError::Other(format!(
            "Stopped on this PC. Service confirmation pending. Retry Stop with this token. {}",
            e.message()
        ))
    })?;

    if receipt.get("stopped").and_then(|v| v.as_bool()) != Some(true)
        || receipt.get("run").and_then(|v| v.as_str()) != Some(previous.id.as_str())
    {
        return Err(SenderError::Other(
            "Stopped on this PC. Service confirmation pending. Retry Stop with this token. Unexpected Stop receipt."
                .to_string(),
        ));
    }
    let _ = std::fs::remove_file(file);
    Ok(())
}

fn write_run_file_atomic(dir: &Path, file: &Path, run: &SyntheticRun) -> Result<(), SenderError> {
    std::fs::create_dir_all(dir).map_err(|e| SenderError::Other(e.to_string()))?;
    let temp = dir.join(format!("{}.tmp", Uuid::new_v4()));
    let content = serde_json::to_string(run).map_err(|e| SenderError::Other(e.to_string()))?;
    let res = (|| -> std::io::Result<()> {
        std::fs::write(&temp, content)?;
        if file.exists() {
            let _ = std::fs::remove_file(file);
        }
        std::fs::rename(&temp, file)?;
        Ok(())
    })();
    if temp.exists() {
        let _ = std::fs::remove_file(&temp);
    }
    res.map_err(|e| SenderError::Other(e.to_string()))
}

fn strip_unsupported_fields(reading: &mut Map<String, Value>, caps: &ServerCapabilities) {
    if !caps.shield_faces_supported {
        reading.remove("shield_faces_pct");
    }
    if !caps.location_detail_supported {
        for key in ["location_path", "location_jurisdiction", "location_armistice"] {
            reading.remove(key);
        }
    }
    if !caps.shard_supported {
        for key in ["shard_name", "shard_id"] {
            reading.remove(key);
        }
    }
    if !caps.quantum_supported {
        for &key in QUANTUM_FIELDS {
            reading.remove(key);
        }
    }
}

fn round_one_decimal_even(v: f64) -> f64 {
    (v * 10.0).round_ties_even() / 10.0
}

fn compute_cockpit_delta(
    last_reading: &Map<String, Value>,
    current: &Map<String, Value>,
    sequence: u64,
) -> Map<String, Value> {
    let mut changes = Map::new();
    changes.insert("sequence".to_string(), json!(sequence));

    for (name, value) in current {
        if name == "sequence" || name == "schema_version" {
            continue;
        }
        let old = last_reading.get(name).unwrap_or(&Value::Null);
        if old.is_null() && value.is_null() {
            continue;
        }
        if !old.is_null() && !value.is_null() {
            if matches!(
                name.as_str(),
                "ship_speed_raw"
                    | "vertical_speed_raw"
                    | "radar_altitude_raw"
                    | "altitude_raw"
                    | "heading_raw"
            ) {
                if let (Some(o_num), Some(v_num)) = (old.as_f64(), value.as_f64()) {
                    if round_one_decimal_even(o_num) == round_one_decimal_even(v_num) {
                        continue;
                    }
                }
            } else if old == value {
                continue;
            }
        }
        changes.insert(name.clone(), value.clone());
    }
    changes
}

fn validate_cockpit_receipt(
    ack: &Map<String, Value>,
    expected_sequence: u64,
    expected_generation: i64,
) -> Result<String, SenderError> {
    let seq_ok = ack.get("sequence").and_then(|v| v.as_u64()) == Some(expected_sequence);
    let gen_ok = ack.get("lease_generation").and_then(|v| v.as_i64()) == Some(expected_generation);
    let received_at = ack
        .get("received_at")
        .and_then(|v| v.as_str())
        .filter(|s| strict_millis_receipt_regex().is_match(s))
        .map(|s| s.to_string());
    if !seq_ok || !gen_ok || received_at.is_none() {
        return Err(SenderError::UnexpectedReceipt(
            "Unexpected cockpit receipt.".to_string(),
        ));
    }
    Ok(received_at.unwrap())
}

/// Runs the continuous cockpit telemetry sharing stream in-process (exact 1:1 port of `Client-Token.ps1 -Action StreamCockpit`).
pub async fn stream_cockpit_in_process<F>(
    game_passphrase: &str,
    grpc_endpoint: &str,
    include_shield_faces: bool,
    include_kill_credit: bool,
    legacy_profile_path: Option<&Path>,
    require_bundled_runtime: bool,
    mut stop_rx: watch::Receiver<bool>,
    mut on_event: F,
) -> Result<(), SenderError>
where
    F: FnMut(StreamUiEvent),
{
    if !is_valid_game_passphrase(game_passphrase) {
        return Err(SenderError::GamePassphraseRejected(
            "A game telemetry passphrase is required.".to_string(),
        ));
    }

    let saved_token = read_client_token()
        .map_err(|e| SenderError::Other(e.to_string()))?
        .filter(|s| !s.is_empty())
        .ok_or_else(|| SenderError::Other("No client token saved. Run Connect first.".to_string()))?;
    let cred = verify_token_offline(&saved_token, legacy_profile_path, require_bundled_runtime)?;

    // Preflight single cockpit read (mirrors Client-Token.ps1 line 151)
    {
        let preflight = crate::preview::grpc::read_single_frame(grpc_endpoint, game_passphrase).await;
        if preflight.get("reason").and_then(|v| v.as_str())
            == Some("game_passphrase_required_or_rejected")
        {
            return Err(SenderError::GamePassphraseRejected(
                "Game telemetry passphrase declined.".to_string(),
            ));
        }
    }

    if *stop_rx.borrow() {
        return Ok(());
    }

    let client = build_http_client()?;
    let tag = bearer_sha256_tag(&cred.bearer);
    let data_dir = telemetry_data_dir()?;
    let run_file = data_dir.join(format!("synthetic-{tag}.json"));
    let mutex_name = format!(r"Local\WyvernSynthetic{tag}");

    let (run, caps, expected_generation) = {
        let mut guard = NamedWinMutex::acquire(&mutex_name, 15_000)?;
        cleanup_existing_run_file(&client, &cred.routes.upload, &cred.bearer, &run_file).await?;
        let (status_body, status_headers) = invoke_synthetic_request(
            &client,
            &cred.routes.upload,
            &cred.bearer,
            "status",
            None,
            None,
            RequestExtra::default(),
        )
        .await?;
        let caps = parse_status_capabilities(
            &status_body,
            &status_headers,
            include_shield_faces,
            include_kill_credit,
        )?;
        let run = SyntheticRun {
            id: Uuid::new_v4().to_string(),
            base: caps.generation,
        };
        write_run_file_atomic(&data_dir, &run_file, &run)?;
        let expected_generation = run.base + 1;
        guard.release();
        (run, caps, expected_generation)
    };

    let mut cursor = ShipLossCursor::new(get_ship_loss_log_path());
    if find_star_citizen_processes().len() == 1 && cursor.path.is_some() {
        enable_kill_credit(&mut cursor);
    }
    let env_map = build_game_log_env();

    let stream_session =
        CockpitStreamSession::start(grpc_endpoint.to_string(), game_passphrase.to_string());
    let mut sequence: u64 = 1;
    let mut last_reading: Option<Map<String, Value>> = None;
    let mut since_upload = Instant::now();

    let loop_result: Result<(), SenderError> = async {
        while !*stop_rx.borrow() {
            if sequence > 1 {
                let elapsed_ms = since_upload.elapsed().as_millis() as i64;
                let delay_ms = 550 - elapsed_ms;
                if delay_ms > 0 {
                    tokio::select! {
                        _ = stop_rx.changed() => break,
                        _ = tokio::time::sleep(Duration::from_millis(delay_ms as u64)) => {}
                    }
                }
            }
            if *stop_rx.borrow() {
                break;
            }

            let next_res = tokio::select! {
                _ = stop_rx.changed() => break,
                res = tokio::time::timeout(
                    Duration::from_secs(5),
                    stream_session.next_snapshot(sequence, true, &env_map)
                ) => res,
            };

            let mut current = match next_res {
                Ok(Ok(reading)) => reading,
                Ok(Err(StreamError::GamePassphraseRejected)) => {
                    return Err(SenderError::GamePassphraseRejected(
                        "Game telemetry passphrase declined.".to_string(),
                    ));
                }
                Ok(Err(StreamError::Encoding(_))) | Err(_) => {
                    return Err(SenderError::CockpitFeed(
                        "Cockpit feed stopped responding.".to_string(),
                    ));
                }
            };

            if *stop_rx.borrow() {
                break;
            }

            if !caps.shield_faces_supported {
                current.remove("shield_faces_pct");
            }
            if !caps.location_detail_supported {
                for key in ["location_path", "location_jurisdiction", "location_armistice"] {
                    current.remove(key);
                }
            }

            let log_loss = if last_reading.is_some() {
                read_ship_loss(&mut cursor)
            } else {
                None
            };

            let mut target_class: Option<String> = None;
            if let Some(tc) = cursor.target_class.take() {
                if caps.target_class_supported && cursor.vehicle_credits == 1 {
                    target_class = Some(tc.clone());
                }
                on_event(StreamUiEvent::LocalTarget(tc));
            }

            let log_death = test_local_death(&mut cursor, &current);
            if log_death {
                current.insert("actor_status".to_string(), Value::String("dead".to_string()));
            }
            update_local_respawn(&mut cursor, &mut current, Utc::now());

            strip_unsupported_fields(&mut current, &caps);

            let (operation, payload, loss, vehicle_credits, kill_credits) = match last_reading {
                None => {
                    let body = serde_json::to_string(&Value::Object(current))
                        .map_err(|e| SenderError::Other(e.to_string()))?;
                    ("stream", body, None, 0u32, 0u32)
                }
                Some(ref prev) => {
                    let changes = compute_cockpit_delta(prev, &current, sequence);
                    let vc = if caps.vehicle_credit_supported {
                        cursor.vehicle_credits.min(32)
                    } else {
                        0
                    };
                    let kc = if caps.kill_credit_supported {
                        cursor.kill_credits.min(32)
                    } else {
                        0
                    };
                    if log_loss.is_none()
                        && kc == 0
                        && vc == 0
                        && changes.len() == 1
                        && since_upload.elapsed() < Duration::from_millis(9000)
                    {
                        continue;
                    }
                    let body = serde_json::to_string(&Value::Object(changes))
                        .map_err(|e| SenderError::Other(e.to_string()))?;
                    ("changes", body, log_loss, vc, kc)
                }
            };

            let send_once = || {
                invoke_synthetic_request(
                    &client,
                    &cred.routes.upload,
                    &cred.bearer,
                    operation,
                    Some(&run),
                    Some(&payload),
                    RequestExtra {
                        loss: loss.as_deref(),
                        kill_credits,
                        vehicle_credits,
                        target_class: target_class.as_deref(),
                    },
                )
            };

            let (ack, _) = match send_once().await {
                Ok(ok) => ok,
                Err(SenderError::Transport(_)) => send_once().await?,
                Err(e) => return Err(e),
            };

            let received_at =
                validate_cockpit_receipt(&ack, sequence, expected_generation)?;

            let view = merge_accepted_payload(
                &mut last_reading,
                &payload,
                loss.as_deref(),
                vehicle_credits,
                target_class.as_deref(),
                kill_credits,
            )
            .map_err(SenderError::Other)?;

            on_event(StreamUiEvent::Accepted {
                view,
                sequence,
                received_at,
            });

            if log_death {
                cursor.local_death_pending = false;
            }
            if caps.vehicle_credit_supported {
                cursor.vehicle_credits = cursor.vehicle_credits.saturating_sub(vehicle_credits);
            } else {
                cursor.vehicle_credits = 0;
            }
            if caps.kill_credit_supported {
                cursor.kill_credits = cursor.kill_credits.saturating_sub(kill_credits);
            } else {
                cursor.kill_credits = 0;
            }

            since_upload = Instant::now();
            sequence += 1;
        }
        Ok(())
    }
    .await;

    stream_session.stop();

    // Cleanup versioned run under mutex (matches Client-Token.ps1 finally block lines 349-356)
    if let Ok(_guard) = NamedWinMutex::acquire(&mutex_name, 15_000) {
        if run_file.exists() {
            if let Ok(raw) = std::fs::read_to_string(&run_file) {
                if let Ok(pending) = serde_json::from_str::<SyntheticRun>(&raw) {
                    if pending.id == run.id {
                        if let Ok((receipt, _)) = invoke_synthetic_request(
                            &client,
                            &cred.routes.upload,
                            &cred.bearer,
                            "stop",
                            Some(&run),
                            None,
                            RequestExtra::default(),
                        )
                        .await
                        {
                            if receipt.get("stopped").and_then(|v| v.as_bool()) == Some(true)
                                && receipt.get("run").and_then(|v| v.as_str())
                                    == Some(run.id.as_str())
                            {
                                let _ = std::fs::remove_file(&run_file);
                            }
                        }
                    }
                }
            }
        }
    }

    loop_result
}

pub async fn stop_pending_sharing(
    legacy_profile_path: Option<&Path>,
    require_bundled_runtime: bool,
) -> Result<String, SenderError> {
    let saved_token = read_client_token()
        .map_err(|e| SenderError::Other(e.to_string()))?
        .filter(|s| !s.is_empty())
        .ok_or_else(|| SenderError::Other("No client token saved. Run Connect first.".to_string()))?;
    let cred = verify_token_offline(&saved_token, legacy_profile_path, require_bundled_runtime)?;
    let client = build_http_client()?;
    let tag = bearer_sha256_tag(&cred.bearer);
    let data_dir = telemetry_data_dir()?;
    let run_file = data_dir.join(format!("synthetic-{tag}.json"));
    let mutex_name = format!(r"Local\WyvernSynthetic{tag}");

    let _guard = NamedWinMutex::acquire(&mutex_name, 15_000)?;
    cleanup_existing_run_file(&client, &cred.routes.upload, &cred.bearer, &run_file).await?;
    Ok("Sharing is off on this PC. No pending synthetic run remains for this token.".to_string())
}

/// CLI handler matching `Client-Token.ps1 -Action <Connect|Check|Forget|Preview|Start|ShareCockpit|StreamCockpit|Stop>`
pub async fn run_token_cli(
    action: &str,
    desktop_mode: bool,
    include_shield_faces: bool,
    include_kill_credit: bool,
    require_bundled_runtime: bool,
    legacy_profile_path: Option<&Path>,
) -> i32 {
    use tokio::io::{AsyncBufReadExt, BufReader};

    if action.eq_ignore_ascii_case("Preview") {
        println!("Wyvern synthetic test | authorized dashboard viewers");
        println!("One simulated reading, visible in My Telemetry for 30 seconds. Stop clears the stored sample. No game is read.");
        println!("{SYNTHETIC_SAMPLE_PAYLOAD}");
        println!("Offline preview only. Nothing was sent.");
        return 0;
    }

    if action.eq_ignore_ascii_case("Forget") {
        match forget_client_token() {
            Ok(()) => {
                println!("Removed the saved token from this Windows account.");
                return 0;
            }
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        }
    }

    let mut stdin_lines = BufReader::new(tokio::io::stdin()).lines();

    if action.eq_ignore_ascii_case("Connect") || action.eq_ignore_ascii_case("Check") {
        let save = action.eq_ignore_ascii_case("Connect");
        let input_token = if save {
            match stdin_lines.next_line().await {
                Ok(Some(l)) => Some(l.trim().to_string()),
                _ => Some(String::new()),
            }
        } else {
            None
        };
        match verify_account_access(
            input_token.as_deref(),
            save,
            legacy_profile_path,
            require_bundled_runtime,
        )
        .await
        {
            Ok(routes) => {
                if desktop_mode {
                    if let Some(site) = routes.website {
                        println!("Website {site}");
                    }
                }
                println!("Client token verified.");
                return 0;
            }
            Err(e) => {
                if desktop_mode {
                    let code = e.desktop_exit_code();
                    if code != 1 {
                        return code;
                    }
                }
                eprintln!("{}", e.message());
                return if desktop_mode { e.desktop_exit_code() } else { 1 };
            }
        }
    }

    if action.eq_ignore_ascii_case("Stop") {
        match stop_pending_sharing(legacy_profile_path, require_bundled_runtime).await {
            Ok(msg) => {
                println!("{msg}");
                return 0;
            }
            Err(e) => {
                if desktop_mode && e.desktop_exit_code() != 1 {
                    return e.desktop_exit_code();
                }
                eprintln!("{}", e.message());
                return 1;
            }
        }
    }

    if action.eq_ignore_ascii_case("StreamCockpit") {
        let passphrase = match stdin_lines.next_line().await {
            Ok(Some(l)) => l,
            _ => String::new(),
        };
        let confirmation = match stdin_lines.next_line().await {
            Ok(Some(l)) => l,
            _ => String::new(),
        };
        if confirmation.trim_end() != "STREAM COCKPIT" {
            println!("Canceled.");
            return 0;
        }
        let (stop_tx, stop_rx) = watch::channel(false);
        tokio::spawn(async move {
            let _ = tokio::signal::ctrl_c().await;
            let _ = stop_tx.send(true);
        });
        let res = stream_cockpit_in_process(
            &passphrase,
            DEFAULT_GRPC_ENDPOINT,
            include_shield_faces,
            include_kill_credit,
            legacy_profile_path,
            require_bundled_runtime,
            stop_rx,
            |ev| match ev {
                StreamUiEvent::LocalTarget(tc) => {
                    if desktop_mode {
                        println!("LocalTarget {tc}");
                    }
                }
                StreamUiEvent::Accepted {
                    view,
                    sequence,
                    received_at,
                } => {
                    if desktop_mode {
                        let json_str = serde_json::to_string(&Value::Object(view)).unwrap();
                        println!("Accepted {}", escape_pipe_json(&json_str));
                    }
                    println!("Reading {sequence} acknowledged at {received_at}");
                }
            },
        )
        .await;
        return match res {
            Ok(()) => 0,
            Err(e) => {
                if desktop_mode && e.desktop_exit_code() != 1 {
                    return e.desktop_exit_code();
                }
                eprintln!("{}", e.message());
                1
            }
        };
    }

    eprintln!("Unsupported action: {action}");
    2
}

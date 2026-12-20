//! Native Win32 dark-mode desktop client (`Wyvern Telemetry.exe`)
//! 1:1 port of `windows/PilotApp.cs` + `windows/CockpitDisplay.cs`.

use crate::preview::grpc::{
    desktop_preview_sample, is_valid_game_passphrase, DEFAULT_GRPC_ENDPOINT,
};
use crate::preview::snapshot::ratio_to_percent;
use crate::windows::cockpit_display::{
    build_field_rows, format_field, personal_page_from_origin, shield_face_name, FieldRow,
};
use crate::windows::credentials::{read_game_passphrase, save_game_passphrase};
use crate::windows::game_feed::{build_game_log_env, read_game_feed_state, GameFeedState};
use crate::windows::sender::{
    stream_cockpit_in_process, verify_account_access, SenderError, StreamUiEvent,
};
use crate::windows::taskbar::register_process;
use crate::windows::updates::{check_github_updates, download_url, ReleaseSemver};
use chrono::{DateTime, Local, Utc};
use serde_json::{Map, Value};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;

const WYVERN_MARK_PNG: &[u8] = include_bytes!("../../windows/wyvern-mark.png");

const GAME_SETUP_TEXT: &str = "Options > COMMS, FOIP, VR & HEAD TRACKING\n\
Scroll to the bottom and set the following options.\n\n\
1. Local Services Access  -  Local Only\n\
2. Game Telemetry  -  Yes\n\
3. Game Telemetry Debug Info  -  Yes\n\
4. Game Telemetry Actions  -  No\n\n\
Select Game Telemetry Passphrase to copy it.";

const SHARE_REVIEW_NOTE: &str = "Share these readings with authorized viewers on the Wyvern dashboard? Includes game-reported location, shard name and ID, active quantum jumps, shield faces when available, and ship losses, actor kills and destroyed ship classes from your game log. You can stop here or in My Telemetry.";

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

const COL_CANVAS: u32 = rgb(18, 22, 29);
const COL_SURFACE: u32 = rgb(28, 34, 44);
const COL_INK: u32 = rgb(243, 245, 249);
const COL_MUTED: u32 = rgb(189, 199, 214);
const COL_LINE: u32 = rgb(64, 77, 96);
const COL_MINT: u32 = rgb(134, 223, 176);
const COL_CRIMSON: u32 = rgb(185, 28, 39);
const COL_CRIMSON_BORDER: u32 = rgb(218, 62, 75);
const COL_BTN_SEC: u32 = rgb(48, 58, 73);
const COL_BTN_SEC_BORDER: u32 = rgb(80, 94, 113);
const COL_STOP_GREEN: u32 = rgb(16, 95, 67);
const COL_CORAL: u32 = rgb(240, 128, 128);
const COL_HULL_GOLD: u32 = rgb(241, 197, 123);
const COL_SHIELD_BLUE: u32 = rgb(126, 199, 241);
const COL_WARN_AMBER: u32 = rgb(245, 207, 131);
const COL_DWM_BORDER: u32 = rgb(53, 64, 82);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BadgeTone {
    Neutral,
    Good,
    Waiting,
    Error,
}

impl BadgeTone {
    fn colors(self) -> (u32, u32) {
        match self {
            Self::Good => (COL_MINT, rgb(23, 58, 47)),
            Self::Waiting => (rgb(255, 220, 153), rgb(63, 49, 30)),
            Self::Error => (rgb(255, 182, 182), rgb(66, 34, 38)),
            Self::Neutral => (COL_MUTED, COL_CANVAS),
        }
    }
}

#[derive(Debug, Clone)]
struct Badge {
    icon: &'static str,
    text: String,
    tone: BadgeTone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActionId {
    Tab(usize),
    ToggleShare,
    OpenFeedPassphrase,
    SaveToken,
    OpenPersonalPage,
    ApplyPassphrase,
    ClearPassphrase,
    ToggleRememberPassphrase,
    CheckUpdates,
    DownloadUpdate,
}

#[derive(Debug, Clone)]
struct HitRegion {
    rect: (i32, i32, i32, i32), // left, top, right, bottom
    action: ActionId,
    enabled: bool,
}

impl HitRegion {
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.rect.0 && x < self.rect.2 && y >= self.rect.1 && y < self.rect.3
    }
}

#[derive(Debug, Clone)]
struct TooltipRegion {
    rect: (i32, i32, i32, i32),
    text: String,
}

enum AppAsyncMsg {
    VerifyFinished {
        revision: u32,
        save: bool,
        idle_check: bool,
        result: Result<Option<String>, SenderError>,
    },
    PreviewFinished {
        revision: u32,
        result: Result<(Map<String, Value>, Option<String>, GameFeedState), ()>,
    },
    StreamEvent(StreamUiEvent),
    StreamEnded(Result<(), SenderError>),
    UpdateCheckFinished(Result<ReleaseSemver, String>),
}

struct CrestImage {
    src_w: u32,
    src_h: u32,
    rgba: Vec<u8>,
}

impl CrestImage {
    fn load() -> Option<Self> {
        let decoder = png::Decoder::new(std::io::Cursor::new(WYVERN_MARK_PNG));
        let mut reader = decoder.read_info().ok()?;
        let mut buf = vec![0u8; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).ok()?;
        let bytes = &buf[..info.buffer_size()];
        let rgba = match info.color_type {
            png::ColorType::Rgba => bytes.to_vec(),
            png::ColorType::Rgb => {
                let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
                for px in bytes.chunks_exact(3) {
                    out.extend_from_slice(&[px[0], px[1], px[2], 255]);
                }
                out
            }
            _ => return None,
        };
        Some(Self {
            src_w: info.width,
            src_h: info.height,
            rgba,
        })
    }

    /// High-quality box+bilinear downsample to target `dst_w x dst_h` premultiplied BGRA32 for Win32 `AlphaBlend`.
    fn scale_premultiplied_bgra(&self, dst_w: u32, dst_h: u32) -> Vec<u8> {
        let mut out = vec![0u8; (dst_w * dst_h * 4) as usize];
        if dst_w == 0 || dst_h == 0 || self.src_w == 0 || self.src_h == 0 {
            return out;
        }
        let scale_x = self.src_w as f32 / dst_w as f32;
        let scale_y = self.src_h as f32 / dst_h as f32;

        for dy in 0..dst_h {
            let sy0 = (dy as f32 * scale_y).floor() as u32;
            let sy1 = (((dy + 1) as f32 * scale_y).ceil() as u32)
                .max(sy0 + 1)
                .min(self.src_h);
            for dx in 0..dst_w {
                let sx0 = (dx as f32 * scale_x).floor() as u32;
                let sx1 = (((dx + 1) as f32 * scale_x).ceil() as u32)
                    .max(sx0 + 1)
                    .min(self.src_w);
                let mut r_sum = 0.0f32;
                let mut g_sum = 0.0f32;
                let mut b_sum = 0.0f32;
                let mut a_sum = 0.0f32;
                let mut count = 0.0f32;
                for sy in sy0..sy1 {
                    for sx in sx0..sx1 {
                        let idx = ((sy * self.src_w + sx) * 4) as usize;
                        let a = self.rgba[idx + 3] as f32 / 255.0;
                        r_sum += self.rgba[idx] as f32 * a;
                        g_sum += self.rgba[idx + 1] as f32 * a;
                        b_sum += self.rgba[idx + 2] as f32 * a;
                        a_sum += a * 255.0;
                        count += 1.0;
                    }
                }
                let out_idx = ((dy * dst_w + dx) * 4) as usize;
                if count > 0.0 {
                    out[out_idx] = (b_sum / count).round().clamp(0.0, 255.0) as u8;
                    out[out_idx + 1] = (g_sum / count).round().clamp(0.0, 255.0) as u8;
                    out[out_idx + 2] = (r_sum / count).round().clamp(0.0, 255.0) as u8;
                    out[out_idx + 3] = (a_sum / count).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        out
    }
}

#[cfg(windows)]
pub fn apply_dark_window_frame(hwnd: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETHIGHCONTRAST,
    };
    #[repr(C)]
    struct HighContrastW {
        cb_size: u32,
        dw_flags: u32,
        lpsz_default_scheme: *mut u16,
    }
    const HCF_HIGHCONTRASTON: u32 = 0x0000_0001;
    unsafe {
        let mut hc = HighContrastW {
            cb_size: std::mem::size_of::<HighContrastW>() as u32,
            dw_flags: 0,
            lpsz_default_scheme: ptr::null_mut(),
        };
        if SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cb_size,
            &mut hc as *mut _ as *mut c_void,
            0,
        ) != 0
            && (hc.dw_flags & HCF_HIGHCONTRASTON) != 0
        {
            return;
        }
        let dark: i32 = 1;
        let _ = DwmSetWindowAttribute(hwnd, 20, &dark as *const _ as *const c_void, 4);
        let _ = DwmSetWindowAttribute(
            hwnd,
            34,
            &COL_DWM_BORDER as *const _ as *const c_void,
            4,
        );
        let _ = DwmSetWindowAttribute(hwnd, 35, &COL_CANVAS as *const _ as *const c_void, 4);
        let _ = DwmSetWindowAttribute(hwnd, 36, &COL_INK as *const _ as *const c_void, 4);
    }
}

#[cfg(windows)]
pub fn run_desktop_gui() -> i32 {
    use windows_sys::Win32::Foundation::{
        CloseHandle, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WAIT_ABANDONED, WAIT_OBJECT_0,
        WPARAM,
    };
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{
        CreateMutexW, ReleaseMutex, WaitForSingleObject,
    };
    use windows_sys::Win32::UI::HiDpi::{
        GetDpiForWindow, SetProcessDpiAwarenessContext,
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        EnableWindow, ReleaseCapture, SetCapture, SetFocus,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let _ = register_process();

    #[cfg(feature = "wyvern_release")]
    {
        if crate::windows::integrity::verify_installed_release().is_err() {
            let msg = wide("Wyvern Telemetry could not verify its installed files. Reinstall using the signed Wyvern setup wizard.");
            let cap = wide("Wyvern Telemetry");
            unsafe {
                MessageBoxW(ptr::null_mut(), msg.as_ptr(), cap.as_ptr(), MB_OK | MB_ICONERROR);
            }
            return 1;
        }
    }

    let single_name = wide(r"Local\WyvernTelemetryPilotUI");
    let single_mutex = unsafe { CreateMutexW(ptr::null(), 0, single_name.as_ptr()) };
    if single_mutex.is_null() {
        return 1;
    }
    let wait = unsafe { WaitForSingleObject(single_mutex, 0) };
    if wait != WAIT_OBJECT_0 && wait != WAIT_ABANDONED {
        let msg = wide("Wyvern Telemetry is already open.");
        let cap = wide("Wyvern Telemetry");
        unsafe {
            MessageBoxW(ptr::null_mut(), msg.as_ptr(), cap.as_ptr(), MB_OK);
            CloseHandle(single_mutex);
        }
        return 0;
    }

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(r) => Arc::new(r),
        Err(_) => {
            unsafe {
                ReleaseMutex(single_mutex);
                CloseHandle(single_mutex);
            }
            return 1;
        }
    };

    const WM_ASYNC_EVENT: u32 = WM_APP + 1;
    const TIMER_PREVIEW: usize = 1;
    const TIMER_ACCOUNT: usize = 2;
    const ID_EDIT_TOKEN: usize = 201;
    const ID_EDIT_PASSPHRASE: usize = 202;
    const EM_SETLIMITTEXT: u32 = 0x00C5;
    const EM_SETREADONLY: u32 = 0x00CF;

    struct Fonts {
        dpi: u32,
        body: HFONT,
        heading: HFONT,
        ship: HFONT,
        small: HFONT,
    }

    impl Fonts {
        unsafe fn create(dpi: u32) -> Self {
            let scale = |pt: i32| -> i32 { -((pt * (dpi as i32) + 36) / 72) };
            let bahn = wide("Bahnschrift");
            let bahn_semi = wide("Bahnschrift SemiCondensed");
            let segoe = wide("Segoe UI");

            let body = CreateFontW(
                scale(11),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                bahn.as_ptr(),
            );
            let heading = CreateFontW(
                scale(13),
                0,
                0,
                0,
                700,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                segoe.as_ptr(),
            );
            let ship = CreateFontW(
                scale(21),
                0,
                0,
                0,
                700,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                bahn_semi.as_ptr(),
            );
            let small = CreateFontW(
                scale(10),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                segoe.as_ptr(),
            );
            Self {
                dpi,
                body,
                heading,
                ship,
                small,
            }
        }

        unsafe fn destroy(&mut self) {
            for f in [self.body, self.heading, self.ship, self.small] {
                if !f.is_null() {
                    DeleteObject(f as *mut _);
                }
            }
        }
    }

    struct PilotUiState {
        hwnd: HWND,
        rt: Arc<tokio::runtime::Runtime>,
        inbox: Arc<Mutex<VecDeque<AppAsyncMsg>>>,
        fonts: Fonts,
        edit_bg_brush: HBRUSH,
        edit_token: HWND,
        edit_passphrase: HWND,
        crest: Option<CrestImage>,
        crest_scaled: (u32, Vec<u8>),
        legacy_profile_path: Option<PathBuf>,

        selected_tab: usize,
        scroll_overview: i32,
        scroll_fields: i32,
        scroll_account: i32,
        max_scroll_overview: i32,
        max_scroll_fields: i32,
        max_scroll_account: i32,

        account_revision: u32,
        checking_saved_token: bool,
        show_feed_setup: bool,
        game_auth_rejected: bool,
        game_passphrase: String,
        game_passphrase_revision: u32,
        passphrase_remembered: bool,
        passphrase_storage_error: bool,
        remember_checked: bool,

        account_text: String,
        account_color: u32,
        feed_badge: Badge,
        passphrase_badge: Badge,

        local_target_text: String,
        local_target_expires: Option<Instant>,
        sharing_error: String,
        last_receipt: Option<DateTime<Utc>>,

        polling: bool,
        connected: bool,
        verifying: bool,
        running: bool,
        stopping: bool,
        closing: bool,
        has_feed: bool,

        personal_page: Option<String>,
        latest: Option<Map<String, Value>>,
        field_rows: Vec<FieldRow>,
        stream_stop_tx: Option<watch::Sender<bool>>,

        checking_updates: bool,
        available_update: Option<ReleaseSemver>,
        update_note: String,
        update_note_color: u32,

        token_input_len: usize,
        passphrase_input_len: usize,

        hit_regions: Vec<HitRegion>,
        tooltip_regions: Vec<TooltipRegion>,
        hovered_action: Option<ActionId>,
        pressed_action: Option<ActionId>,
        active_tooltip: Option<String>,
        mouse_pos: (i32, i32),
    }

    impl PilotUiState {
        fn dpi_px(&self, px: i32) -> i32 {
            (px * (self.fonts.dpi as i32) + 48) / 96
        }

        fn require_bundled() -> bool {
            cfg!(feature = "wyvern_release")
        }

        fn token_status_badge(&self) -> Badge {
            if self.verifying {
                Badge {
                    icon: "⋯",
                    text: "Checking account".to_string(),
                    tone: BadgeTone::Waiting,
                }
            } else if self.connected {
                Badge {
                    icon: "✓",
                    text: "Account connected".to_string(),
                    tone: BadgeTone::Good,
                }
            } else {
                Badge {
                    icon: "○",
                    text: "Account disconnected".to_string(),
                    tone: BadgeTone::Neutral,
                }
            }
        }

        fn is_receipt_fresh(&self) -> bool {
            self.last_receipt.is_some_and(|ts| {
                (Utc::now() - ts).num_milliseconds() < 30_000
            })
        }

        fn toggle_button_label_and_color(&self) -> (String, u32, bool) {
            let enabled = !self.closing && (if self.running { !self.stopping } else { !self.verifying });
            let fresh = self.is_receipt_fresh();
            let text = if self.running {
                if self.stopping {
                    "Stopping...".to_string()
                } else if self.last_receipt.is_none() {
                    "Starting… Cancel".to_string()
                } else if fresh {
                    "●  Stop sharing".to_string()
                } else {
                    "Stop sharing (awaiting receipt)".to_string()
                }
            } else if self.verifying {
                "Checking token...".to_string()
            } else if !self.connected {
                "Connect account".to_string()
            } else if !self.has_feed {
                if self.game_auth_rejected || self.game_passphrase.is_empty() {
                    "Set game passphrase".to_string()
                } else if self.show_feed_setup {
                    "Hide feed setup".to_string()
                } else {
                    "Set up game feed".to_string()
                }
            } else {
                "Start sharing".to_string()
            };
            let bg = if self.running && fresh && !self.stopping {
                COL_STOP_GREEN
            } else {
                COL_CRIMSON
            };
            (text, bg, enabled)
        }

        fn update_feed_badge_from_state(&mut self, state: GameFeedState) {
            self.feed_badge = match state {
                GameFeedState::Live => Badge {
                    icon: "✓",
                    text: "gRPC connected".to_string(),
                    tone: BadgeTone::Good,
                },
                GameFeedState::Waiting => Badge {
                    icon: "⋯",
                    text: "gRPC waiting for readings".to_string(),
                    tone: BadgeTone::Waiting,
                },
                GameFeedState::Error => Badge {
                    icon: "!",
                    text: "gRPC preview unavailable".to_string(),
                    tone: BadgeTone::Error,
                },
                GameFeedState::Offline => Badge {
                    icon: "○",
                    text: "gRPC offline · Game closed".to_string(),
                    tone: BadgeTone::Neutral,
                },
                GameFeedState::Checking => Badge {
                    icon: "⋯",
                    text: "Checking gRPC".to_string(),
                    tone: BadgeTone::Waiting,
                },
            };
        }

        fn update_passphrase_badge(&mut self) {
            if self.passphrase_storage_error && !self.game_auth_rejected {
                self.passphrase_badge = Badge {
                    icon: "!",
                    text: "Could not update the saved passphrase".to_string(),
                    tone: BadgeTone::Error,
                };
                return;
            }
            if self.game_auth_rejected {
                self.passphrase_badge = Badge {
                    icon: "!",
                    text: if !self.game_passphrase.is_empty() {
                        "Passphrase declined · copy the current one from Star Citizen".to_string()
                    } else {
                        "Star Citizen requires a passphrase".to_string()
                    },
                    tone: BadgeTone::Error,
                };
            } else if !self.game_passphrase.is_empty() {
                self.passphrase_badge = Badge {
                    icon: "✓",
                    text: if self.passphrase_remembered {
                        "Passphrase saved on this PC".to_string()
                    } else {
                        "Passphrase set for this session".to_string()
                    },
                    tone: BadgeTone::Good,
                };
            } else {
                self.passphrase_badge = Badge {
                    icon: "○",
                    text: "No passphrase set".to_string(),
                    tone: BadgeTone::Neutral,
                };
            }
        }

        fn clear_reading(&mut self) {
            self.latest = None;
            self.has_feed = false;
            self.field_rows = build_field_rows(None);
        }

        fn set_latest_reading(&mut self, frame: Map<String, Value>) {
            self.field_rows = build_field_rows(Some(&frame));
            self.latest = Some(frame);
        }

        fn remember_game_passphrase(&mut self) {
            let to_save = if self.remember_checked {
                self.game_passphrase.as_str()
            } else {
                ""
            };
            match save_game_passphrase(to_save) {
                Ok(()) => {
                    self.passphrase_storage_error = false;
                    self.passphrase_remembered =
                        self.remember_checked && !self.game_passphrase.is_empty();
                }
                Err(_) => {
                    self.passphrase_storage_error = true;
                }
            }
            self.update_passphrase_badge();
        }

        fn notify_token_rejected(&mut self) {
            self.personal_page = None;
            self.connected = false;
            self.account_color = COL_WARN_AMBER;
            self.account_text = "Your saved token is no longer accepted. If you revoked or rotated it, open My Telemetry and paste a new token here.".to_string();
            self.sharing_error = "Token rejected. Open Account to reconnect.".to_string();
        }

        unsafe fn sync_edit_controls(&self) {
            let token_ro = i32::from(self.running || self.verifying);
            let pass_ro = i32::from(self.running);
            SendMessageW(self.edit_token, EM_SETREADONLY, token_ro as usize, 0);
            SendMessageW(self.edit_passphrase, EM_SETREADONLY, pass_ro as usize, 0);
            if self.selected_tab != 2 {
                ShowWindow(self.edit_token, SW_HIDE);
                ShowWindow(self.edit_passphrase, SW_HIDE);
            }
        }

        unsafe fn read_edit_text(edit: HWND) -> String {
            let len = GetWindowTextLengthW(edit);
            if len <= 0 {
                return String::new();
            }
            let mut buf = vec![0u16; (len as usize) + 1];
            let actual = GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32);
            String::from_utf16_lossy(&buf[..actual.max(0) as usize])
        }

        unsafe fn clear_edit_text(edit: HWND) {
            let empty = [0u16];
            SetWindowTextW(edit, empty.as_ptr());
        }

        fn post_msg(hwnd: HWND, inbox: &Arc<Mutex<VecDeque<AppAsyncMsg>>>, msg: AppAsyncMsg) {
            inbox.lock().unwrap().push_back(msg);
            unsafe {
                PostMessageW(hwnd, WM_ASYNC_EVENT, 0, 0);
            }
        }

        fn start_verify(&mut self, save: bool) {
            if self.verifying || self.running {
                return;
            }
            self.account_revision = self.account_revision.wrapping_add(1);
            let revision = self.account_revision;
            self.verifying = true;
            let token_val = if save {
                let text = unsafe { Self::read_edit_text(self.edit_token) };
                unsafe { Self::clear_edit_text(self.edit_token) };
                self.token_input_len = 0;
                Some(text.trim().to_string())
            } else {
                None
            };
            self.account_color = COL_INK;
            self.account_text = "Verifying token...".to_string();
            unsafe { self.sync_edit_controls() };

            let hwnd_val = self.hwnd as usize;
            let inbox = Arc::clone(&self.inbox);
            let legacy_path = self.legacy_profile_path.clone();
            let req_bundled = Self::require_bundled();

            self.rt.spawn(async move {
                let res = verify_account_access(
                    token_val.as_deref(),
                    save,
                    legacy_path.as_deref(),
                    req_bundled,
                )
                .await
                .map(|routes| {
                    routes
                        .website
                        .and_then(|w| personal_page_from_origin(&w))
                });
                Self::post_msg(
                    hwnd_val as HWND,
                    &inbox,
                    AppAsyncMsg::VerifyFinished {
                        revision,
                        save,
                        idle_check: false,
                        result: res,
                    },
                );
            });
        }

        fn start_idle_token_check(&mut self) {
            if !self.connected
                || self.running
                || self.verifying
                || self.closing
                || self.checking_saved_token
            {
                return;
            }
            let revision = self.account_revision;
            self.checking_saved_token = true;
            let hwnd_val = self.hwnd as usize;
            let inbox = Arc::clone(&self.inbox);
            let legacy_path = self.legacy_profile_path.clone();
            let req_bundled = Self::require_bundled();

            self.rt.spawn(async move {
                let res =
                    verify_account_access(None, false, legacy_path.as_deref(), req_bundled)
                        .await
                        .map(|r| r.website);
                Self::post_msg(
                    hwnd_val as HWND,
                    &inbox,
                    AppAsyncMsg::VerifyFinished {
                        revision,
                        save: false,
                        idle_check: true,
                        result: res,
                    },
                );
            });
        }

        fn start_preview(&mut self) {
            if self.polling || self.closing || self.running {
                return;
            }
            if self.game_passphrase.is_empty() {
                self.clear_reading();
                self.feed_badge = Badge {
                    icon: "!",
                    text: "Game passphrase required - Account".to_string(),
                    tone: BadgeTone::Waiting,
                };
                self.show_feed_setup = true;
                return;
            }

            self.polling = true;
            let revision = self.game_passphrase_revision;
            let passphrase = self.game_passphrase.clone();
            let hwnd_val = self.hwnd as usize;
            let inbox = Arc::clone(&self.inbox);

            self.rt.spawn(async move {
                let env_map = build_game_log_env();
                let res = match desktop_preview_sample(
                    DEFAULT_GRPC_ENDPOINT,
                    &passphrase,
                    true,
                    Some(env_map),
                )
                .await
                {
                    Ok((reading, reason)) => {
                        let available =
                            reading.get("source_state").and_then(|v| v.as_str()) == Some("available");
                        let state = if available {
                            GameFeedState::Live
                        } else {
                            read_game_feed_state()
                        };
                        Ok((reading, reason, state))
                    }
                    Err(_) => Err(()),
                };
                Self::post_msg(
                    hwnd_val as HWND,
                    &inbox,
                    AppAsyncMsg::PreviewFinished {
                        revision,
                        result: res,
                    },
                );
            });
        }

        fn stop_sharing(&mut self) {
            if self.stopping {
                return;
            }
            self.stopping = true;
            if let Some(ref tx) = self.stream_stop_tx {
                let _ = tx.send(true);
            }
        }

        unsafe fn confirm_and_start_sharing(&mut self) {
            if !self.connected || !self.has_feed || self.running {
                return;
            }
            let confirmed = show_share_confirmation_dialog(
                self.hwnd,
                &self.fonts,
                &self.field_rows,
            );
            if !confirmed || self.closing {
                return;
            }
            if !self.connected || !self.has_feed {
                self.sharing_error = if !self.connected {
                    "Account disconnected during review. Reconnect before sharing.".to_string()
                } else {
                    "Game feed disconnected during review. Reconnect the feed and start again."
                        .to_string()
                };
                return;
            }

            self.account_revision = self.account_revision.wrapping_add(1);
            let (stop_tx, stop_rx) = watch::channel(false);
            self.stream_stop_tx = Some(stop_tx);
            self.running = true;
            self.stopping = false;
            self.last_receipt = None;
            self.clear_reading();
            self.sharing_error.clear();
            self.sync_edit_controls();

            let passphrase = self.game_passphrase.clone();
            let legacy_path = self.legacy_profile_path.clone();
            let req_bundled = Self::require_bundled();
            let hwnd_val = self.hwnd as usize;
            let inbox = Arc::clone(&self.inbox);

            self.rt.spawn(async move {
                let inbox_ev = Arc::clone(&inbox);
                let res = stream_cockpit_in_process(
                    &passphrase,
                    DEFAULT_GRPC_ENDPOINT,
                    true,
                    true,
                    legacy_path.as_deref(),
                    req_bundled,
                    stop_rx,
                    move |ev| {
                        Self::post_msg(hwnd_val as HWND, &inbox_ev, AppAsyncMsg::StreamEvent(ev));
                    },
                )
                .await;
                Self::post_msg(hwnd_val as HWND, &inbox, AppAsyncMsg::StreamEnded(res));
            });
        }
    }

    // Modal "Share your telemetry?" dialog (1:1 port of `PilotApp.Share()` review dialog)
    unsafe fn show_share_confirmation_dialog(
        parent: HWND,
        fonts: &Fonts,
        rows: &[FieldRow],
    ) -> bool {
        struct DialogState<'a> {
            fonts: &'a Fonts,
            rows: &'a [FieldRow],
            scroll_y: i32,
            max_scroll: i32,
            accepted: bool,
            done: bool,
            btn_cancel_rect: (i32, i32, i32, i32),
            btn_yes_rect: (i32, i32, i32, i32),
            hover_btn: u8, // 0 none, 1 cancel, 2 yes
        }

        unsafe extern "system" fn dlg_proc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            let st_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogState<'static>;
            match msg {
                WM_ERASEBKGND => 1,
                WM_MOUSEWHEEL => {
                    if !st_ptr.is_null() {
                        let st = &mut *st_ptr;
                        let delta = ((wparam >> 16) as i16) as i32;
                        let step = (40 * (st.fonts.dpi as i32)) / 96;
                        st.scroll_y = (st.scroll_y - (delta * step) / 120)
                            .clamp(0, st.max_scroll.max(0));
                        InvalidateRect(hwnd, ptr::null(), 0);
                    }
                    0
                }
                WM_MOUSEMOVE => {
                    if !st_ptr.is_null() {
                        let st = &mut *st_ptr;
                        let x = (lparam & 0xFFFF) as i16 as i32;
                        let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                        let prev = st.hover_btn;
                        st.hover_btn = if in_rect(st.btn_cancel_rect, x, y) {
                            1
                        } else if in_rect(st.btn_yes_rect, x, y) {
                            2
                        } else {
                            0
                        };
                        if st.hover_btn != prev {
                            InvalidateRect(hwnd, ptr::null(), 0);
                        }
                    }
                    0
                }
                WM_LBUTTONUP => {
                    if !st_ptr.is_null() {
                        let st = &mut *st_ptr;
                        let x = (lparam & 0xFFFF) as i16 as i32;
                        let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                        if in_rect(st.btn_cancel_rect, x, y) {
                            st.accepted = false;
                            st.done = true;
                            DestroyWindow(hwnd);
                        } else if in_rect(st.btn_yes_rect, x, y) {
                            st.accepted = true;
                            st.done = true;
                            DestroyWindow(hwnd);
                        }
                    }
                    0
                }
                WM_KEYDOWN => {
                    // PilotApp sets both AcceptButton = no and CancelButton = no
                    if wparam == 0x1B || wparam == 0x0D {
                        if !st_ptr.is_null() {
                            (*st_ptr).accepted = false;
                            (*st_ptr).done = true;
                        }
                        DestroyWindow(hwnd);
                        return 0;
                    }
                    0
                }
                WM_PAINT => {
                    let mut ps: PAINTSTRUCT = std::mem::zeroed();
                    let hdc = BeginPaint(hwnd, &mut ps);
                    if !st_ptr.is_null() {
                        let st = &mut *st_ptr;
                        let mut rc: RECT = std::mem::zeroed();
                        GetClientRect(hwnd, &mut rc);
                        let w = rc.right - rc.left;
                        let h = rc.bottom - rc.top;
                        let mem_dc = CreateCompatibleDC(hdc);
                        let mem_bmp = CreateCompatibleBitmap(hdc, w.max(1), h.max(1));
                        let old_bmp = SelectObject(mem_dc, mem_bmp as *mut _);
                        SetBkMode(mem_dc, TRANSPARENT as i32);

                        fill_rect_color(mem_dc, 0, 0, w, h, COL_CANVAS);
                        let pad = scale_dpi(st.fonts.dpi, 14);
                        let note_h = draw_wrapped_text(
                            mem_dc,
                            st.fonts.body,
                            SHARE_REVIEW_NOTE,
                            pad,
                            pad,
                            w - pad * 2,
                            COL_INK,
                            true,
                        );

                        let btn_h = scale_dpi(st.fonts.dpi, 32);
                        let bottom_y = h - pad - btn_h;
                        let c_w = measure_button_width(mem_dc, st.fonts.body, "Cancel", st.fonts.dpi);
                        let y_w =
                            measure_button_width(mem_dc, st.fonts.body, "Start sharing", st.fonts.dpi);
                        st.btn_cancel_rect = (pad, bottom_y, pad + c_w, bottom_y + btn_h);
                        st.btn_yes_rect = (
                            pad + c_w + scale_dpi(st.fonts.dpi, 8),
                            bottom_y,
                            pad + c_w + scale_dpi(st.fonts.dpi, 8) + y_w,
                            bottom_y + btn_h,
                        );

                        draw_flat_button(
                            mem_dc,
                            st.fonts.body,
                            st.btn_cancel_rect,
                            "Cancel",
                            false,
                            true,
                            st.hover_btn == 1,
                            None,
                        );
                        draw_flat_button(
                            mem_dc,
                            st.fonts.body,
                            st.btn_yes_rect,
                            "Start sharing",
                            true,
                            true,
                            st.hover_btn == 2,
                            None,
                        );

                        let grid_top = pad + note_h + scale_dpi(st.fonts.dpi, 10);
                        let grid_bottom = bottom_y - scale_dpi(st.fonts.dpi, 10);
                        if grid_bottom > grid_top {
                            let clip = CreateRectRgn(pad, grid_top, w - pad, grid_bottom);
                            SelectClipRgn(mem_dc, clip);
                            let total_h = paint_fields_table(
                                mem_dc,
                                st.fonts,
                                st.rows,
                                pad,
                                grid_top - st.scroll_y,
                                w - pad * 2,
                            );
                            st.max_scroll = (total_h - (grid_bottom - grid_top)).max(0);
                            SelectClipRgn(mem_dc, ptr::null_mut());
                            DeleteObject(clip as *mut _);
                        }

                        BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
                        SelectObject(mem_dc, old_bmp);
                        DeleteObject(mem_bmp as *mut _);
                        DeleteDC(mem_dc);
                    }
                    EndPaint(hwnd, &ps);
                    0
                }
                WM_CLOSE => {
                    if !st_ptr.is_null() {
                        (*st_ptr).accepted = false;
                        (*st_ptr).done = true;
                    }
                    DestroyWindow(hwnd);
                    0
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }

        let hinst = GetModuleHandleW(ptr::null());
        let cls = wide("WyvernShareConfirmDialog");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(dlg_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: LoadImageW(
                hinst,
                1usize as *const u16,
                IMAGE_ICON,
                GetSystemMetrics(SM_CXICON),
                GetSystemMetrics(SM_CYICON),
                0,
            ) as HICON,
            hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: LoadImageW(
                hinst,
                1usize as *const u16,
                IMAGE_ICON,
                GetSystemMetrics(SM_CXSMICON),
                GetSystemMetrics(SM_CYSMICON),
                0,
            ) as HICON,
        };
        RegisterClassExW(&wc);

        let mut parent_rc: RECT = std::mem::zeroed();
        GetWindowRect(parent, &mut parent_rc);
        let dlg_w = scale_dpi(fonts.dpi, 560);
        let dlg_h = scale_dpi(fonts.dpi, 460);
        let x = parent_rc.left + ((parent_rc.right - parent_rc.left) - dlg_w) / 2;
        let y = parent_rc.top + ((parent_rc.bottom - parent_rc.top) - dlg_h) / 2;
        let title = wide("Share your telemetry?");

        let mut dlg_state = DialogState {
            fonts,
            rows,
            scroll_y: 0,
            max_scroll: 0,
            accepted: false,
            done: false,
            btn_cancel_rect: (0, 0, 0, 0),
            btn_yes_rect: (0, 0, 0, 0),
            hover_btn: 0,
        };

        EnableWindow(parent, 0);
        let dlg_hwnd = CreateWindowExW(
            WS_EX_DLGMODALFRAME,
            cls.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_CAPTION | WS_SYSMENU,
            x,
            y,
            dlg_w,
            dlg_h,
            parent,
            ptr::null_mut(),
            hinst,
            ptr::null(),
        );
        if dlg_hwnd.is_null() {
            EnableWindow(parent, 1);
            return false;
        }
        apply_dark_window_frame(dlg_hwnd);
        SetWindowLongPtrW(
            dlg_hwnd,
            GWLP_USERDATA,
            (&mut dlg_state as *mut DialogState<'_>) as isize,
        );
        ShowWindow(dlg_hwnd, SW_SHOW);

        let mut msg: MSG = std::mem::zeroed();
        while !dlg_state.done && GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            if msg.message == WM_QUIT {
                PostQuitMessage(msg.wParam as i32);
                break;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        EnableWindow(parent, 1);
        SetForegroundWindow(parent);
        dlg_state.accepted
    }

    fn scale_dpi(dpi: u32, px: i32) -> i32 {
        (px * (dpi as i32) + 48) / 96
    }

    fn in_rect(r: (i32, i32, i32, i32), x: i32, y: i32) -> bool {
        x >= r.0 && x < r.2 && y >= r.1 && y < r.3
    }

    unsafe fn fill_rect_color(hdc: HDC, left: i32, top: i32, right: i32, bottom: i32, color: u32) {
        let rc = RECT {
            left,
            top,
            right,
            bottom,
        };
        let brush = CreateSolidBrush(color);
        FillRect(hdc, &rc, brush);
        DeleteObject(brush as *mut _);
    }

    unsafe fn stroke_rect_color(
        hdc: HDC,
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        color: u32,
    ) {
        let rc = RECT {
            left,
            top,
            right,
            bottom,
        };
        let brush = CreateSolidBrush(color);
        FrameRect(hdc, &rc, brush);
        DeleteObject(brush as *mut _);
    }

    unsafe fn measure_single_text(hdc: HDC, font: HFONT, text: &str) -> (i32, i32) {
        let old = SelectObject(hdc, font as *mut _);
        let wtext: Vec<u16> = text.encode_utf16().collect();
        let mut sz = SIZE { cx: 0, cy: 0 };
        if !wtext.is_empty() {
            GetTextExtentPoint32W(hdc, wtext.as_ptr(), wtext.len() as i32, &mut sz);
        } else {
            let sample = [b'A' as u16];
            GetTextExtentPoint32W(hdc, sample.as_ptr(), 1, &mut sz);
            sz.cx = 0;
        }
        SelectObject(hdc, old);
        (sz.cx, sz.cy)
    }

    unsafe fn draw_wrapped_text(
        hdc: HDC,
        font: HFONT,
        text: &str,
        x: i32,
        y: i32,
        max_w: i32,
        color: u32,
        paint: bool,
    ) -> i32 {
        if text.is_empty() {
            return 0;
        }
        let old = SelectObject(hdc, font as *mut _);
        SetTextColor(hdc, color);
        let wtext: Vec<u16> = text.encode_utf16().collect();
        let mut rc = RECT {
            left: x,
            top: y,
            right: x + max_w.max(40),
            bottom: y + 4000,
        };
        let h = DrawTextW(
            hdc,
            wtext.as_ptr(),
            wtext.len() as i32,
            &mut rc,
            DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX,
        );
        if paint {
            rc.right = x + max_w.max(40);
            rc.bottom = y + h;
            DrawTextW(
                hdc,
                wtext.as_ptr(),
                wtext.len() as i32,
                &mut rc,
                DT_WORDBREAK | DT_NOPREFIX,
            );
        }
        SelectObject(hdc, old);
        h
    }

    unsafe fn measure_button_width(hdc: HDC, font: HFONT, text: &str, dpi: u32) -> i32 {
        let (tw, _) = measure_single_text(hdc, font, text);
        tw + scale_dpi(dpi, 26)
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_flat_button(
        hdc: HDC,
        font: HFONT,
        rect: (i32, i32, i32, i32),
        text: &str,
        primary: bool,
        enabled: bool,
        hovered: bool,
        custom_bg: Option<u32>,
    ) {
        let (bg, border, fg) = if !enabled {
            (COL_SURFACE, COL_LINE, COL_MUTED)
        } else {
            let base_bg = custom_bg.unwrap_or(if primary { COL_CRIMSON } else { COL_BTN_SEC });
            let adj_bg = if hovered {
                lighten(base_bg, 16)
            } else {
                base_bg
            };
            let bdr = if custom_bg == Some(COL_STOP_GREEN) {
                rgb(46, 150, 110)
            } else if primary {
                COL_CRIMSON_BORDER
            } else {
                COL_BTN_SEC_BORDER
            };
            (adj_bg, bdr, COL_INK)
        };

        fill_rect_color(hdc, rect.0, rect.1, rect.2, rect.3, bg);
        stroke_rect_color(hdc, rect.0, rect.1, rect.2, rect.3, border);

        let old = SelectObject(hdc, font as *mut _);
        SetTextColor(hdc, fg);
        let wtext: Vec<u16> = text.encode_utf16().collect();
        let mut rc = RECT {
            left: rect.0,
            top: rect.1,
            right: rect.2,
            bottom: rect.3,
        };
        DrawTextW(
            hdc,
            wtext.as_ptr(),
            wtext.len() as i32,
            &mut rc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        SelectObject(hdc, old);
    }

    fn lighten(col: u32, delta: u8) -> u32 {
        let r = ((col & 0xFF) as u8).saturating_add(delta);
        let g = (((col >> 8) & 0xFF) as u8).saturating_add(delta);
        let b = (((col >> 16) & 0xFF) as u8).saturating_add(delta);
        rgb(r, g, b)
    }

    unsafe fn draw_badge(
        hdc: HDC,
        font: HFONT,
        x: i32,
        y: i32,
        badge: &Badge,
        dpi: u32,
    ) -> (i32, i32) {
        let display = format!("{}   {}", badge.icon, badge.text);
        let (tw, th) = measure_single_text(hdc, font, &display);
        let pad_x = scale_dpi(dpi, 10);
        let pad_y = scale_dpi(dpi, 5);
        let bw = tw + pad_x * 2;
        let bh = th + pad_y * 2;
        let (fg, bg) = badge.tone.colors();
        fill_rect_color(hdc, x, y, x + bw, y + bh, bg);
        let old = SelectObject(hdc, font as *mut _);
        SetTextColor(hdc, fg);
        let wtext: Vec<u16> = display.encode_utf16().collect();
        let mut rc = RECT {
            left: x + pad_x,
            top: y,
            right: x + bw - pad_x,
            bottom: y + bh,
        };
        DrawTextW(
            hdc,
            wtext.as_ptr(),
            wtext.len() as i32,
            &mut rc,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        SelectObject(hdc, old);
        (bw, bh)
    }

    unsafe fn draw_health_bar(
        hdc: HDC,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        level: Option<f64>,
        healthy_color: u32,
        dpi: u32,
    ) {
        let fill_color = match level {
            Some(v) if v <= 25.0 => COL_CORAL,
            _ => healthy_color,
        };
        let gap = scale_dpi(dpi, 2).max(1);
        for i in 0..10 {
            let seg_x = x + (i * width) / 10;
            let next_x = x + ((i + 1) * width) / 10;
            let seg_w = (next_x - seg_x - gap).max(0);
            fill_rect_color(hdc, seg_x, y, seg_x + seg_w, y + height, COL_LINE);
            if let Some(lvl) = level {
                let frac = (lvl / 10.0 - (i as f64)).clamp(0.0, 1.0);
                let fill_w = ((seg_w as f64) * frac).round() as i32;
                if fill_w > 0 {
                    fill_rect_color(hdc, seg_x, y, seg_x + fill_w, y + height, fill_color);
                }
            }
        }
    }

    unsafe fn paint_fields_table(
        hdc: HDC,
        fonts: &Fonts,
        rows: &[FieldRow],
        x: i32,
        start_y: i32,
        width: i32,
    ) -> i32 {
        let col0_w = (width * 52) / 100;
        let col1_w = width - col0_w;
        let pad_x = scale_dpi(fonts.dpi, 10);
        let pad_y = scale_dpi(fonts.dpi, 5);
        let mut cur_y = start_y;

        for row in rows {
            let bg = if row.is_header { COL_CANVAS } else { COL_SURFACE };
            let fg0 = if row.is_header { COL_MINT } else { COL_INK };
            let fg1 = if row.value == "Unavailable" {
                COL_MUTED
            } else {
                COL_INK
            };

            let h0 = draw_wrapped_text(
                hdc,
                fonts.body,
                &row.label,
                x + pad_x,
                cur_y + pad_y,
                (col0_w - pad_x * 2).max(30),
                fg0,
                false,
            );
            let h1 = if row.value.is_empty() {
                0
            } else {
                draw_wrapped_text(
                    hdc,
                    fonts.body,
                    &row.value,
                    x + col0_w + pad_x,
                    cur_y + pad_y,
                    (col1_w - pad_x * 2).max(30),
                    fg1,
                    false,
                )
            };
            let row_h = h0.max(h1).max(scale_dpi(fonts.dpi, 18)) + pad_y * 2;

            fill_rect_color(hdc, x, cur_y, x + width, cur_y + row_h, bg);
            draw_wrapped_text(
                hdc,
                fonts.body,
                &row.label,
                x + pad_x,
                cur_y + pad_y,
                (col0_w - pad_x * 2).max(30),
                fg0,
                true,
            );
            if !row.value.is_empty() {
                draw_wrapped_text(
                    hdc,
                    fonts.body,
                    &row.value,
                    x + col0_w + pad_x,
                    cur_y + pad_y,
                    (col1_w - pad_x * 2).max(30),
                    fg1,
                    true,
                );
            }
            fill_rect_color(hdc, x, cur_y + row_h - 1, x + width, cur_y + row_h, COL_LINE);
            cur_y += row_h;
        }
        cur_y - start_y
    }

    unsafe fn paint_main_window(hdc: HDC, st: &mut PilotUiState, client_w: i32, client_h: i32) {
        st.hit_regions.clear();
        st.tooltip_regions.clear();
        fill_rect_color(hdc, 0, 0, client_w, client_h, COL_CANVAS);

        let dpi = st.fonts.dpi;
        let pad_outer_x = st.dpi_px(18);
        let pad_outer_top = st.dpi_px(10);
        let pad_outer_bot = st.dpi_px(12);
        let content_w = (client_w - pad_outer_x * 2).max(120);

        // 1. Top Brand Header: 44px Crest + "WYVERN IMPERIAL ORDER" + Token Status Badge
        let crest_px = st.dpi_px(44).max(16) as u32;
        if st.crest_scaled.0 != crest_px {
            if let Some(ref crest) = st.crest {
                st.crest_scaled = (crest_px, crest.scale_premultiplied_bgra(crest_px, crest_px));
            }
        }
        let mut cur_y = pad_outer_top;
        if !st.crest_scaled.1.is_empty() {
            blit_premultiplied_bgra(
                hdc,
                pad_outer_x,
                cur_y,
                crest_px as i32,
                crest_px as i32,
                &st.crest_scaled.1,
            );
        }

        let brand_x = pad_outer_x + (crest_px as i32) + st.dpi_px(10);
        let (brand_w, brand_h) =
            measure_single_text(hdc, st.fonts.heading, "WYVERN IMPERIAL ORDER");
        let brand_y = cur_y + ((crest_px as i32) - brand_h) / 2;
        draw_wrapped_text(
            hdc,
            st.fonts.heading,
            "WYVERN IMPERIAL ORDER",
            brand_x,
            brand_y,
            content_w,
            COL_INK,
            true,
        );

        let token_badge = st.token_status_badge();
        let badge_x = brand_x + brand_w + st.dpi_px(14);
        let (_, tb_h) = measure_single_text(hdc, st.fonts.body, "A");
        let badge_h_est = tb_h + st.dpi_px(10);
        if badge_x + st.dpi_px(150) <= client_w - pad_outer_x {
            draw_badge(
                hdc,
                st.fonts.body,
                badge_x,
                cur_y + ((crest_px as i32) - badge_h_est) / 2,
                &token_badge,
                dpi,
            );
        } else {
            cur_y += (crest_px as i32) + st.dpi_px(4);
            let (_, bh) = draw_badge(hdc, st.fonts.body, pad_outer_x, cur_y, &token_badge, dpi);
            cur_y += bh - (crest_px as i32);
        }
        cur_y += (crest_px as i32) + st.dpi_px(8);

        // 2. Navigation Tabs Row ("Overview", "Local fields" / "Shared fields", "Account")
        let tab_titles = [
            "Overview",
            if st.running {
                "Shared fields"
            } else {
                "Local fields"
            },
            "Account",
        ];
        let tab_h = st.dpi_px(30);
        let mut tab_x = pad_outer_x;
        for (idx, title) in tab_titles.iter().enumerate() {
            let tw = measure_button_width(hdc, st.fonts.body, title, dpi);
            let rect = (tab_x, cur_y, tab_x + tw, cur_y + tab_h);
            let selected = st.selected_tab == idx;
            let hovered = st.hovered_action == Some(ActionId::Tab(idx));
            draw_flat_button(
                hdc,
                st.fonts.body,
                rect,
                title,
                selected,
                true,
                hovered,
                Some(if selected { COL_CRIMSON } else { COL_CANVAS }),
            );
            st.hit_regions.push(HitRegion {
                rect,
                action: ActionId::Tab(idx),
                enabled: true,
            });
            tab_x += tw + st.dpi_px(5);
        }
        cur_y += tab_h + st.dpi_px(10);

        // 3. Bottom Action Bar (Sharing error + Primary Toggle button)
        let toggle_h = st.dpi_px(32);
        let err_h = if st.sharing_error.is_empty() {
            0
        } else {
            draw_wrapped_text(
                hdc,
                st.fonts.body,
                &st.sharing_error,
                pad_outer_x,
                0,
                content_w,
                COL_CORAL,
                false,
            ) + st.dpi_px(6)
        };
        let footer_h = toggle_h + err_h + st.dpi_px(10);
        let page_top = cur_y;
        let page_bottom = (client_h - pad_outer_bot - footer_h).max(page_top + st.dpi_px(40));

        // 4. Page Content Area (Clipped to `[page_top, page_bottom]`)
        let clip_rgn = CreateRectRgn(
            pad_outer_x,
            page_top,
            pad_outer_x + content_w,
            page_bottom,
        );
        SelectClipRgn(hdc, clip_rgn);

        match st.selected_tab {
            0 => paint_overview_tab(
                hdc,
                st,
                pad_outer_x,
                page_top,
                page_bottom,
                content_w,
            ),
            1 => {
                let total_h = paint_fields_table(
                    hdc,
                    &st.fonts,
                    &st.field_rows,
                    pad_outer_x,
                    page_top - st.scroll_fields,
                    content_w,
                );
                st.max_scroll_fields = (total_h - (page_bottom - page_top)).max(0);
                st.scroll_fields = st.scroll_fields.clamp(0, st.max_scroll_fields);
            }
            2 => paint_account_tab(
                hdc,
                st,
                pad_outer_x,
                page_top,
                page_bottom,
                content_w,
            ),
            _ => {}
        }

        SelectClipRgn(hdc, ptr::null_mut());
        DeleteObject(clip_rgn as *mut _);

        // Paint Bottom Action Bar
        let mut foot_y = page_bottom + st.dpi_px(8);
        if !st.sharing_error.is_empty() {
            let h = draw_wrapped_text(
                hdc,
                st.fonts.body,
                &st.sharing_error,
                pad_outer_x,
                foot_y,
                content_w,
                COL_CORAL,
                true,
            );
            foot_y += h + st.dpi_px(6);
        }
        let (toggle_text, toggle_bg, toggle_enabled) = st.toggle_button_label_and_color();
        let toggle_w = measure_button_width(hdc, st.fonts.body, &toggle_text, dpi);
        let toggle_rect = (
            pad_outer_x,
            foot_y,
            pad_outer_x + toggle_w,
            foot_y + toggle_h,
        );
        draw_flat_button(
            hdc,
            st.fonts.body,
            toggle_rect,
            &toggle_text,
            true,
            toggle_enabled,
            st.hovered_action == Some(ActionId::ToggleShare),
            Some(toggle_bg),
        );
        st.hit_regions.push(HitRegion {
            rect: toggle_rect,
            action: ActionId::ToggleShare,
            enabled: toggle_enabled,
        });

        // Floating tooltip for HIT / MSL indicators when hovered
        if let Some(ref tip) = st.active_tooltip {
            let (tw, th) = measure_single_text(hdc, st.fonts.small, tip);
            let tp_x = (st.mouse_pos.0 + st.dpi_px(12)).min(client_w - tw - st.dpi_px(16));
            let tp_y = (st.mouse_pos.1 - th - st.dpi_px(14)).max(st.dpi_px(4));
            let box_rc = (
                tp_x,
                tp_y,
                tp_x + tw + st.dpi_px(12),
                tp_y + th + st.dpi_px(8),
            );
            fill_rect_color(hdc, box_rc.0, box_rc.1, box_rc.2, box_rc.3, COL_CANVAS);
            stroke_rect_color(hdc, box_rc.0, box_rc.1, box_rc.2, box_rc.3, COL_LINE);
            draw_wrapped_text(
                hdc,
                st.fonts.small,
                tip,
                box_rc.0 + st.dpi_px(6),
                box_rc.1 + st.dpi_px(4),
                tw + st.dpi_px(8),
                COL_INK,
                true,
            );
        }
    }

    unsafe fn paint_overview_tab(
        hdc: HDC,
        st: &mut PilotUiState,
        x: i32,
        page_top: i32,
        page_bottom: i32,
        width: i32,
    ) {
        let card_pad_x = st.dpi_px(18);
        let card_pad_y = st.dpi_px(14);
        let inner_w = (width - card_pad_x * 2).max(80);

        let y0 = page_top - st.scroll_overview;
        // Two-pass card height: measure content first, draw background card, then draw content.
        let card_title = if !st.running {
            "Upload preview"
        } else if st.is_receipt_fresh() {
            "Shared telemetry"
        } else {
            "Awaiting server"
        };

        let rendered_h = render_overview_card_contents(
            hdc,
            st,
            x + card_pad_x,
            y0 + card_pad_y,
            inner_w,
            card_title,
            false,
            page_top,
            page_bottom,
        );
        let card_h = rendered_h + card_pad_y * 2;
        fill_rect_color(hdc, x, y0, x + width, y0 + card_h, COL_SURFACE);
        render_overview_card_contents(
            hdc,
            st,
            x + card_pad_x,
            y0 + card_pad_y,
            inner_w,
            card_title,
            true,
            page_top,
            page_bottom,
        );

        let total_h = card_h + st.dpi_px(12);
        st.max_scroll_overview = (total_h - (page_bottom - page_top)).max(0);
        st.scroll_overview = st.scroll_overview.clamp(0, st.max_scroll_overview);
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn render_overview_card_contents(
        hdc: HDC,
        st: &mut PilotUiState,
        ix: i32,
        start_y: i32,
        inner_w: i32,
        card_title: &str,
        paint: bool,
        page_top: i32,
        page_bottom: i32,
    ) -> i32 {
        let dpi = st.fonts.dpi;
        let mut cy = start_y;

        let th = draw_wrapped_text(hdc, st.fonts.heading, card_title, ix, cy, inner_w, COL_INK, paint);
        cy += th + st.dpi_px(8);

        if paint {
            let (_, bh) = draw_badge(hdc, st.fonts.body, ix, cy, &st.feed_badge, dpi);
            cy += bh + st.dpi_px(8);
        } else {
            let (_, lh) = measure_single_text(hdc, st.fonts.body, "A");
            cy += lh + st.dpi_px(18);
        }

        // Last server ack caption while sharing
        if st.running {
            if let Some(ts) = st.last_receipt {
                let local_str = ts.with_timezone(&Local).format("%H:%M:%S").to_string();
                let ack_line = format!("Last server acknowledgment {local_str}");
                let ah = draw_wrapped_text(
                    hdc,
                    st.fonts.small,
                    &ack_line,
                    ix,
                    cy,
                    inner_w,
                    COL_MUTED,
                    paint,
                );
                cy += ah + st.dpi_px(6);
            }
        }

        // Target Neutralized alert banner (15s expiry)
        let target_active = st
            .local_target_expires
            .is_some_and(|exp| Instant::now() < exp)
            && !st.local_target_text.is_empty();
        if target_active {
            let lh = draw_wrapped_text(
                hdc,
                st.fonts.body,
                &st.local_target_text,
                ix,
                cy,
                inner_w,
                COL_MINT,
                paint,
            );
            cy += lh + st.dpi_px(6);
        }

        // Readings view (1:1 port of `PilotApp.RenderFrame`)
        if st.has_feed {
            if let Some(frame) = st.latest.clone() {
                let text = |key: &str| -> String { format_field(key, frame.get(key)) };
                let movement = text("movement_state");
                let model = text("ship_model");
                let ship_state = text("ship_state");
                let on_foot =
                    movement == "on foot" || movement == "eva" || ship_state == "on foot";
                let aboard = !on_foot
                    && (movement == "seated"
                        || model != "Unavailable"
                        || ship_state == "in flight"
                        || ship_state == "landed");

                let ship_heading = if aboard && model != "Unavailable" {
                    model.clone()
                } else if movement != "Unavailable" {
                    movement.clone()
                } else {
                    "Awaiting instruments".to_string()
                };
                let sh = draw_wrapped_text(
                    hdc,
                    st.fonts.ship,
                    &ship_heading,
                    ix,
                    cy,
                    inner_w,
                    COL_INK,
                    paint,
                );
                cy += sh + st.dpi_px(4);

                let loc_key = if frame.get("location_path").is_some_and(|v| !v.is_null()) {
                    "location_path"
                } else {
                    "location_label"
                };
                let mut ctx_parts: Vec<String> = Vec::new();
                for k in [
                    loc_key,
                    if aboard { "crew_role" } else { "movement_state" },
                    "ship_state",
                ] {
                    let val = text(k);
                    if val != "Unavailable" && val != ship_heading && !ctx_parts.contains(&val) {
                        ctx_parts.push(val);
                    }
                }
                if !ctx_parts.is_empty() {
                    let ctx_line = ctx_parts.join("   /   ");
                    let ch = draw_wrapped_text(
                        hdc,
                        st.fonts.body,
                        &ctx_line,
                        ix,
                        cy,
                        inner_w,
                        COL_MUTED,
                        paint,
                    );
                    cy += ch + st.dpi_px(6);
                }

                let actor = text("actor_status");
                let player_health_num = frame.get("player_health_pct").and_then(|v| v.as_f64());
                let healthy = player_health_num.is_some_and(|h| h > 0.0);
                let downed =
                    (actor == "downed" && !healthy) || player_health_num == Some(0.0);
                if !healthy && (actor == "dead" || (movement != "seated" && downed)) {
                    let sig_text = if actor == "dead" { "Dead" } else { "Downed" };
                    let sgh = draw_wrapped_text(
                        hdc,
                        st.fonts.body,
                        sig_text,
                        ix,
                        cy,
                        inner_w,
                        COL_CORAL,
                        paint,
                    );
                    cy += sgh + st.dpi_px(6);
                }

                let hull_pct =
                    ratio_to_percent(frame.get("vehicle_health_raw").and_then(|v| v.as_f64()));
                let shields_pct = frame.get("ship_shield_pct").and_then(|v| v.as_f64());

                if aboard && hull_pct.is_some() {
                    cy += draw_metric_bar(
                        hdc,
                        st,
                        ix,
                        cy,
                        inner_w,
                        "Ship health",
                        &format_field("hull_pct", hull_pct.map(|n| Value::from(n)).as_ref()),
                        hull_pct,
                        COL_HULL_GOLD,
                        paint,
                    );
                }
                if aboard && shields_pct.is_some() {
                    cy += draw_metric_bar(
                        hdc,
                        st,
                        ix,
                        cy,
                        inner_w,
                        "Shield charge",
                        &text("ship_shield_pct"),
                        shields_pct,
                        COL_SHIELD_BLUE,
                        paint,
                    );
                }
                if aboard {
                    if let Some(faces) = frame.get("shield_faces_pct").and_then(|v| v.as_array()) {
                        if !faces.is_empty() {
                            let face_line: String = faces
                                .iter()
                                .enumerate()
                                .map(|(i, f)| {
                                    format!(
                                        "{} {}",
                                        shield_face_name(faces.len(), i),
                                        format_field("shield_pct", Some(f))
                                    )
                                })
                                .collect::<Vec<_>>()
                                .join("  ·  ");
                            let fh = draw_wrapped_text(
                                hdc,
                                st.fonts.body,
                                &face_line,
                                ix,
                                cy,
                                inner_w,
                                COL_MUTED,
                                paint,
                            );
                            cy += fh + st.dpi_px(6);
                        }
                    }
                }

                let crew_role = text("crew_role");
                if player_health_num.is_some()
                    && !(aboard && (crew_role == "pilot" || crew_role == "gunner"))
                {
                    cy += draw_metric_bar(
                        hdc,
                        st,
                        ix,
                        cy,
                        inner_w,
                        "Player health",
                        &text("player_health_pct"),
                        player_health_num,
                        COL_MINT,
                        paint,
                    );
                }

                // HIT / MSL warning indicators
                let hit_present = frame.get("warning_hit").is_some_and(|v| !v.is_null());
                let msl_present = frame.get("warning_missile").is_some_and(|v| !v.is_null());
                if aboard && (hit_present || msl_present) {
                    cy += st.dpi_px(6);
                    let mut lx = ix;
                    let pill_h = st.dpi_px(26);
                    for (key, label) in [("hit", "HIT"), ("missile", "MSL")] {
                        let status = text(&format!("warning_{key}"));
                        if status == "Unavailable" {
                            continue;
                        }
                        let (tw, _) = measure_single_text(hdc, st.fonts.body, label);
                        let pw = tw + st.dpi_px(20);
                        if paint {
                            let bg = if status == "nominal" {
                                rgb(16, 59, 52)
                            } else if status.starts_with("minor") {
                                rgb(255, 223, 136)
                            } else if status.starts_with("major") {
                                rgb(166, 35, 52)
                            } else {
                                COL_CANVAS
                            };
                            let fg = if status == "nominal" {
                                COL_MINT
                            } else if status.starts_with("minor") {
                                COL_CANVAS
                            } else {
                                COL_INK
                            };
                            let rect = (lx, cy, lx + pw, cy + pill_h);
                            fill_rect_color(hdc, rect.0, rect.1, rect.2, rect.3, bg);
                            stroke_rect_color(
                                hdc,
                                rect.0,
                                rect.1,
                                rect.2,
                                rect.3,
                                if status.contains("flashing") {
                                    COL_INK
                                } else {
                                    COL_LINE
                                },
                            );
                            let old = SelectObject(hdc, st.fonts.body as *mut _);
                            SetTextColor(hdc, fg);
                            let wl: Vec<u16> = label.encode_utf16().collect();
                            let mut rc = RECT {
                                left: rect.0,
                                top: rect.1,
                                right: rect.2,
                                bottom: rect.3,
                            };
                            DrawTextW(
                                hdc,
                                wl.as_ptr(),
                                wl.len() as i32,
                                &mut rc,
                                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                            );
                            SelectObject(hdc, old);
                            st.tooltip_regions.push(TooltipRegion {
                                rect,
                                text: format!("{key} indicator: {status}"),
                            });
                        }
                        lx += pw + st.dpi_px(6);
                    }
                    cy += pill_h + st.dpi_px(6);
                }

                // Detail line: Gear / Hydrogen / Mode
                if aboard {
                    let mut details = Vec::new();
                    for (metric, label) in [
                        ("landing_gear", "Gear"),
                        ("hydrogen_fuel_pct", "Hydrogen"),
                        ("master_mode", "Mode"),
                    ] {
                        if frame.get(metric).is_some_and(|v| !v.is_null()) {
                            details.push(format!("{label}  {}", text(metric)));
                        }
                    }
                    if !details.is_empty() {
                        let line = details.join("    /    ");
                        let dh = draw_wrapped_text(
                            hdc,
                            st.fonts.body,
                            &line,
                            ix,
                            cy,
                            inner_w,
                            COL_INK,
                            paint,
                        );
                        cy += dh + st.dpi_px(6);
                    }
                }

                // Quantum travel section (`RenderTravel`)
                if frame.get("quantum_state").and_then(|v| v.as_str()) == Some("traveling") {
                    let mut items = vec!["IN QUANTUM".to_string()];
                    if let Some(eta) = frame.get("quantum_eta_seconds").and_then(|v| v.as_f64()) {
                        let secs = eta.round() as i64;
                        items.push(format!("ETA {}:{:02}", secs / 60, (secs % 60).abs()));
                    }
                    if let Some(dist) = frame.get("quantum_remaining_m").and_then(|v| v.as_f64()) {
                        if dist >= 1e9 {
                            items.push(format!(
                                "{} GM",
                                crate::windows::cockpit_display::format_dotnet_number(dist / 1e9)
                            ));
                        } else {
                            items.push(format!(
                                "{} MM",
                                crate::windows::cockpit_display::format_dotnet_number(dist / 1e6)
                            ));
                        }
                    }
                    let mut lines = vec![items.join("   ")];
                    if let Some(to) = frame
                        .get("quantum_destination")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                    {
                        lines.push(format!("To     {to}"));
                    }
                    if let Some(from) = frame
                        .get("quantum_origin")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                    {
                        lines.push(format!("From   {from}"));
                    }
                    let travel_txt = lines.join("\n");
                    let qh = draw_wrapped_text(
                        hdc,
                        st.fonts.body,
                        &travel_txt,
                        ix,
                        cy,
                        inner_w,
                        COL_SHIELD_BLUE,
                        paint,
                    );
                    cy += qh + st.dpi_px(4);
                }
            }
        }

        // Feed setup instructions subcard when feed is offline and setup help is visible
        let show_setup =
            !st.has_feed && (st.show_feed_setup || st.game_passphrase.is_empty());
        if show_setup {
            cy += st.dpi_px(8);
            let sub_pad = st.dpi_px(14);
            let sub_w = (inner_w - sub_pad * 2).max(60);
            let h_head = draw_wrapped_text(
                hdc,
                st.fonts.heading,
                "Game feed setup",
                ix + sub_pad,
                cy + sub_pad,
                sub_w,
                COL_INK,
                false,
            );
            let h_body = draw_wrapped_text(
                hdc,
                st.fonts.body,
                GAME_SETUP_TEXT,
                ix + sub_pad,
                0,
                sub_w,
                COL_INK,
                false,
            );
            let btn_h = st.dpi_px(30);
            let sub_total = sub_pad * 2 + h_head + st.dpi_px(8) + h_body + st.dpi_px(12) + btn_h;

            if paint {
                fill_rect_color(hdc, ix, cy, ix + inner_w, cy + sub_total, COL_CANVAS);
                stroke_rect_color(hdc, ix, cy, ix + inner_w, cy + sub_total, COL_LINE);
                let mut sy = cy + sub_pad;
                sy += draw_wrapped_text(
                    hdc,
                    st.fonts.heading,
                    "Game feed setup",
                    ix + sub_pad,
                    sy,
                    sub_w,
                    COL_INK,
                    true,
                ) + st.dpi_px(8);
                sy += draw_wrapped_text(
                    hdc,
                    st.fonts.body,
                    GAME_SETUP_TEXT,
                    ix + sub_pad,
                    sy,
                    sub_w,
                    COL_INK,
                    true,
                ) + st.dpi_px(12);
                let bw = measure_button_width(hdc, st.fonts.body, "Enter game passphrase", dpi);
                let btn_rc = (ix + sub_pad, sy, ix + sub_pad + bw, sy + btn_h);
                draw_flat_button(
                    hdc,
                    st.fonts.body,
                    btn_rc,
                    "Enter game passphrase",
                    true,
                    true,
                    st.hovered_action == Some(ActionId::OpenFeedPassphrase),
                    None,
                );
                if btn_rc.3 > page_top && btn_rc.1 < page_bottom {
                    st.hit_regions.push(HitRegion {
                        rect: btn_rc,
                        action: ActionId::OpenFeedPassphrase,
                        enabled: true,
                    });
                }
            }
            cy += sub_total;
        }

        cy - start_y
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_metric_bar(
        hdc: HDC,
        st: &PilotUiState,
        x: i32,
        y: i32,
        width: i32,
        label: &str,
        reading_text: &str,
        level: Option<f64>,
        color: u32,
        paint: bool,
    ) -> i32 {
        let (_, lh) = measure_single_text(hdc, st.fonts.body, label);
        let bar_h = st.dpi_px(10);
        if paint {
            draw_wrapped_text(hdc, st.fonts.body, label, x, y, width, COL_MUTED, true);
            let (rw, _) = measure_single_text(hdc, st.fonts.body, reading_text);
            draw_wrapped_text(
                hdc,
                st.fonts.body,
                reading_text,
                x + width - rw,
                y,
                rw + st.dpi_px(4),
                color,
                true,
            );
            draw_health_bar(
                hdc,
                x,
                y + lh + st.dpi_px(3),
                width,
                bar_h,
                level,
                color,
                st.fonts.dpi,
            );
        }
        lh + st.dpi_px(3) + bar_h + st.dpi_px(8)
    }

    unsafe fn paint_account_tab(
        hdc: HDC,
        st: &mut PilotUiState,
        x: i32,
        page_top: i32,
        page_bottom: i32,
        width: i32,
    ) {
        let dpi = st.fonts.dpi;
        let card_pad_x = st.dpi_px(18);
        let card_pad_y = st.dpi_px(14);
        let inner_w = (width - card_pad_x * 2).max(100);
        let edit_h = st.dpi_px(28);
        let btn_h = st.dpi_px(28);
        let gap_card = st.dpi_px(12);

        let mut cy = page_top - st.scroll_account;

        // --- Card 1: Wyvern account ---
        let c1_top = cy;
        let mut c1_h = card_pad_y;
        c1_h += measure_single_text(hdc, st.fonts.heading, "Wyvern account").1 + st.dpi_px(8);
        c1_h += draw_wrapped_text(
            hdc,
            st.fonts.body,
            &st.account_text,
            0,
            0,
            inner_w,
            st.account_color,
            false,
        ) + st.dpi_px(8);
        c1_h += edit_h + st.dpi_px(8);
        let show_first_token = !st.verifying && !st.connected;
        let show_personal = st.connected && st.personal_page.is_some();
        if show_first_token {
            c1_h += draw_wrapped_text(
                hdc,
                st.fonts.body,
                "Create your first token in My Telemetry on the website.",
                0,
                0,
                inner_w,
                COL_INK,
                false,
            ) + st.dpi_px(4);
        }
        if show_personal {
            c1_h += btn_h + st.dpi_px(4);
        }
        c1_h += card_pad_y;

        fill_rect_color(hdc, x, c1_top, x + width, c1_top + c1_h, COL_SURFACE);
        let mut iy = c1_top + card_pad_y;
        let ix = x + card_pad_x;
        iy += draw_wrapped_text(
            hdc,
            st.fonts.heading,
            "Wyvern account",
            ix,
            iy,
            inner_w,
            COL_INK,
            true,
        ) + st.dpi_px(8);
        iy += draw_wrapped_text(
            hdc,
            st.fonts.body,
            &st.account_text,
            ix,
            iy,
            inner_w,
            st.account_color,
            true,
        ) + st.dpi_px(8);

        let save_w = measure_button_width(hdc, st.fonts.body, "Save token", dpi);
        let token_edit_w = (inner_w - save_w - st.dpi_px(8)).max(80);
        position_edit_clipped(
            st.edit_token,
            ix,
            iy,
            token_edit_w,
            edit_h,
            page_top,
            page_bottom,
        );
        let save_enabled = !st.running && !st.verifying && st.token_input_len > 0;
        let save_rc = (
            ix + token_edit_w + st.dpi_px(8),
            iy,
            ix + inner_w,
            iy + btn_h,
        );
        draw_flat_button(
            hdc,
            st.fonts.body,
            save_rc,
            "Save token",
            false,
            save_enabled,
            st.hovered_action == Some(ActionId::SaveToken),
            None,
        );
        if save_rc.3 > page_top && save_rc.1 < page_bottom {
            st.hit_regions.push(HitRegion {
                rect: save_rc,
                action: ActionId::SaveToken,
                enabled: save_enabled,
            });
        }
        iy += edit_h + st.dpi_px(8);

        if show_first_token {
            draw_wrapped_text(
                hdc,
                st.fonts.body,
                "Create your first token in My Telemetry on the website.",
                ix,
                iy,
                inner_w,
                COL_INK,
                true,
            );
        }
        if show_personal {
            let pw = measure_button_width(hdc, st.fonts.body, "Open My Telemetry", dpi);
            let prc = (ix, iy, ix + pw, iy + btn_h);
            let pen = !st.verifying;
            draw_flat_button(
                hdc,
                st.fonts.body,
                prc,
                "Open My Telemetry",
                false,
                pen,
                st.hovered_action == Some(ActionId::OpenPersonalPage),
                None,
            );
            if prc.3 > page_top && prc.1 < page_bottom {
                st.hit_regions.push(HitRegion {
                    rect: prc,
                    action: ActionId::OpenPersonalPage,
                    enabled: pen,
                });
            }
        }
        cy += c1_h + gap_card;

        // --- Card 2: Star Citizen 5.0 game feed ---
        let game_note = format!("{GAME_SETUP_TEXT} Paste it below and choose Use passphrase.");
        let c2_top = cy;
        let (_, badge_th) = measure_single_text(hdc, st.fonts.body, "A");
        let c2_h = card_pad_y * 2
            + measure_single_text(hdc, st.fonts.heading, "Star Citizen 5.0 game feed").1
            + st.dpi_px(8)
            + draw_wrapped_text(hdc, st.fonts.body, &game_note, 0, 0, inner_w, COL_MUTED, false)
            + st.dpi_px(10)
            + edit_h
            + st.dpi_px(8)
            + st.dpi_px(24)
            + st.dpi_px(8)
            + (badge_th + st.dpi_px(10));

        fill_rect_color(hdc, x, c2_top, x + width, c2_top + c2_h, COL_SURFACE);
        let mut gy = c2_top + card_pad_y;
        gy += draw_wrapped_text(
            hdc,
            st.fonts.heading,
            "Star Citizen 5.0 game feed",
            ix,
            gy,
            inner_w,
            COL_INK,
            true,
        ) + st.dpi_px(8);
        gy += draw_wrapped_text(
            hdc,
            st.fonts.body,
            &game_note,
            ix,
            gy,
            inner_w,
            COL_MUTED,
            true,
        ) + st.dpi_px(10);

        let use_w = measure_button_width(hdc, st.fonts.body, "Use passphrase", dpi);
        let clr_w = measure_button_width(hdc, st.fonts.body, "Clear", dpi);
        let pass_edit_w = (inner_w - use_w - clr_w - st.dpi_px(14)).max(80);
        position_edit_clipped(
            st.edit_passphrase,
            ix,
            gy,
            pass_edit_w,
            edit_h,
            page_top,
            page_bottom,
        );

        let apply_en = !st.running && st.passphrase_input_len > 0;
        let use_rc = (
            ix + pass_edit_w + st.dpi_px(7),
            gy,
            ix + pass_edit_w + st.dpi_px(7) + use_w,
            gy + btn_h,
        );
        draw_flat_button(
            hdc,
            st.fonts.body,
            use_rc,
            "Use passphrase",
            true,
            apply_en,
            st.hovered_action == Some(ActionId::ApplyPassphrase),
            None,
        );
        if use_rc.3 > page_top && use_rc.1 < page_bottom {
            st.hit_regions.push(HitRegion {
                rect: use_rc,
                action: ActionId::ApplyPassphrase,
                enabled: apply_en,
            });
        }

        let clear_en =
            !st.running && (!st.game_passphrase.is_empty() || st.passphrase_storage_error);
        let clr_rc = (use_rc.2 + st.dpi_px(7), gy, ix + inner_w, gy + btn_h);
        draw_flat_button(
            hdc,
            st.fonts.body,
            clr_rc,
            "Clear",
            false,
            clear_en,
            st.hovered_action == Some(ActionId::ClearPassphrase),
            None,
        );
        if clr_rc.3 > page_top && clr_rc.1 < page_bottom {
            st.hit_regions.push(HitRegion {
                rect: clr_rc,
                action: ActionId::ClearPassphrase,
                enabled: clear_en,
            });
        }
        gy += edit_h + st.dpi_px(8);

        // "Remember on this PC" checkbox
        let chk_size = st.dpi_px(16);
        let chk_h = st.dpi_px(22);
        let rem_en = !st.running;
        let box_top = gy + (chk_h - chk_size) / 2;
        fill_rect_color(
            hdc,
            ix,
            box_top,
            ix + chk_size,
            box_top + chk_size,
            COL_CANVAS,
        );
        stroke_rect_color(
            hdc,
            ix,
            box_top,
            ix + chk_size,
            box_top + chk_size,
            if rem_en { COL_BTN_SEC_BORDER } else { COL_LINE },
        );
        if st.remember_checked {
            draw_wrapped_text(
                hdc,
                st.fonts.small,
                "✓",
                ix + st.dpi_px(2),
                box_top - st.dpi_px(1),
                chk_size,
                if rem_en { COL_MINT } else { COL_MUTED },
                true,
            );
        }
        let (rem_tw, _) = measure_single_text(hdc, st.fonts.body, "Remember on this PC");
        draw_wrapped_text(
            hdc,
            st.fonts.body,
            "Remember on this PC",
            ix + chk_size + st.dpi_px(8),
            gy + st.dpi_px(1),
            rem_tw + st.dpi_px(10),
            if rem_en { COL_INK } else { COL_MUTED },
            true,
        );
        let rem_rc = (
            ix,
            gy,
            ix + chk_size + st.dpi_px(8) + rem_tw,
            gy + chk_h,
        );
        if rem_rc.3 > page_top && rem_rc.1 < page_bottom {
            st.hit_regions.push(HitRegion {
                rect: rem_rc,
                action: ActionId::ToggleRememberPassphrase,
                enabled: rem_en,
            });
        }
        gy += chk_h + st.dpi_px(8);
        draw_badge(hdc, st.fonts.body, ix, gy, &st.passphrase_badge, dpi);
        cy += c2_h + gap_card;

        // --- Card 3: Client updates ---
        let ver_line = format!(
            "Installed v{}  |  Includes previews from GitHub",
            ReleaseSemver::CURRENT
        );
        let c3_top = cy;
        let mut c3_h = card_pad_y * 2
            + measure_single_text(hdc, st.fonts.heading, "Client updates").1
            + st.dpi_px(8)
            + draw_wrapped_text(hdc, st.fonts.body, &ver_line, 0, 0, inner_w, COL_MUTED, false)
            + st.dpi_px(8)
            + btn_h;
        if st.available_update.is_some() {
            c3_h += st.dpi_px(6) + btn_h;
        }
        if !st.update_note.is_empty() {
            c3_h += st.dpi_px(8)
                + draw_wrapped_text(
                    hdc,
                    st.fonts.body,
                    &st.update_note,
                    0,
                    0,
                    inner_w,
                    st.update_note_color,
                    false,
                );
        }

        fill_rect_color(hdc, x, c3_top, x + width, c3_top + c3_h, COL_SURFACE);
        let mut uy = c3_top + card_pad_y;
        uy += draw_wrapped_text(
            hdc,
            st.fonts.heading,
            "Client updates",
            ix,
            uy,
            inner_w,
            COL_INK,
            true,
        ) + st.dpi_px(8);
        uy += draw_wrapped_text(
            hdc,
            st.fonts.body,
            &ver_line,
            ix,
            uy,
            inner_w,
            COL_MUTED,
            true,
        ) + st.dpi_px(8);

        let chk_upd_w = measure_button_width(hdc, st.fonts.body, "Check for updates", dpi);
        let chk_upd_rc = (ix, uy, ix + chk_upd_w, uy + btn_h);
        let chk_upd_en = !st.checking_updates;
        draw_flat_button(
            hdc,
            st.fonts.body,
            chk_upd_rc,
            "Check for updates",
            false,
            chk_upd_en,
            st.hovered_action == Some(ActionId::CheckUpdates),
            None,
        );
        if chk_upd_rc.3 > page_top && chk_upd_rc.1 < page_bottom {
            st.hit_regions.push(HitRegion {
                rect: chk_upd_rc,
                action: ActionId::CheckUpdates,
                enabled: chk_upd_en,
            });
        }
        uy += btn_h;

        if let Some(avail) = st.available_update {
            uy += st.dpi_px(6);
            let dl_txt = format!("Download v{avail} setup");
            let dl_w = measure_button_width(hdc, st.fonts.body, &dl_txt, dpi);
            let dl_rc = (ix, uy, ix + dl_w, uy + btn_h);
            draw_flat_button(
                hdc,
                st.fonts.body,
                dl_rc,
                &dl_txt,
                true,
                true,
                st.hovered_action == Some(ActionId::DownloadUpdate),
                None,
            );
            if dl_rc.3 > page_top && dl_rc.1 < page_bottom {
                st.hit_regions.push(HitRegion {
                    rect: dl_rc,
                    action: ActionId::DownloadUpdate,
                    enabled: true,
                });
            }
            uy += btn_h;
        }

        if !st.update_note.is_empty() {
            uy += st.dpi_px(8);
            draw_wrapped_text(
                hdc,
                st.fonts.body,
                &st.update_note,
                ix,
                uy,
                inner_w,
                st.update_note_color,
                true,
            );
        }

        cy += c3_h;
        let total_h = cy - (page_top - st.scroll_account) + st.dpi_px(8);
        st.max_scroll_account = (total_h - (page_bottom - page_top)).max(0);
        st.scroll_account = st.scroll_account.clamp(0, st.max_scroll_account);
    }

    unsafe fn position_edit_clipped(
        edit: HWND,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        clip_top: i32,
        clip_bottom: i32,
    ) {
        if y >= clip_top && y + h <= clip_bottom {
            SetWindowPos(
                edit,
                ptr::null_mut(),
                x,
                y,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        } else {
            ShowWindow(edit, SW_HIDE);
        }
    }

    unsafe fn blit_premultiplied_bgra(
        hdc: HDC,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        pixels: &[u8],
    ) {
        let mem_dc = CreateCompatibleDC(hdc);
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h; // top-down
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits_ptr: *mut c_void = ptr::null_mut();
        let dib = CreateDIBSection(
            mem_dc,
            &bmi,
            DIB_RGB_COLORS,
            &mut bits_ptr,
            ptr::null_mut(),
            0,
        );
        if !dib.is_null() && !bits_ptr.is_null() {
            let byte_len = (w * h * 4) as usize;
            if pixels.len() >= byte_len {
                ptr::copy_nonoverlapping(pixels.as_ptr(), bits_ptr as *mut u8, byte_len);
                let old = SelectObject(mem_dc, dib as *mut _);
                let bf = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                GdiAlphaBlend(hdc, x, y, w, h, mem_dc, 0, 0, w, h, bf);
                SelectObject(mem_dc, old);
            }
            DeleteObject(dib as *mut _);
        }
        DeleteDC(mem_dc);
    }

    unsafe fn open_url_in_browser(url: &str) -> bool {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        let op = wide("open");
        let target = wide(url);
        let res = ShellExecuteW(
            ptr::null_mut(),
            op.as_ptr(),
            target.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        );
        (res as isize) > 32
    }

    unsafe fn handle_action(st: &mut PilotUiState, action: ActionId) {
        match action {
            ActionId::Tab(idx) => {
                st.selected_tab = idx;
                st.sync_edit_controls();
            }
            ActionId::OpenFeedPassphrase => {
                st.selected_tab = 2;
                st.sync_edit_controls();
                InvalidateRect(st.hwnd, ptr::null(), 0);
                UpdateWindow(st.hwnd);
                SetFocus(st.edit_passphrase);
            }
            ActionId::SaveToken => {
                st.start_verify(true);
            }
            ActionId::OpenPersonalPage => {
                if st.connected && !st.verifying {
                    if let Some(ref url) = st.personal_page {
                        if !open_url_in_browser(url) {
                            let m = wide("Could not open your default browser.");
                            let c = wide("Wyvern Telemetry");
                            MessageBoxW(st.hwnd, m.as_ptr(), c.as_ptr(), MB_OK);
                        }
                    }
                }
            }
            ActionId::ApplyPassphrase => {
                let value = PilotUiState::read_edit_text(st.edit_passphrase);
                if !is_valid_game_passphrase(&value) {
                    st.passphrase_badge = Badge {
                        icon: "!",
                        text: "Use printable ASCII with no leading or trailing spaces".to_string(),
                        tone: BadgeTone::Error,
                    };
                    return;
                }
                st.game_passphrase = value;
                st.remember_game_passphrase();
                PilotUiState::clear_edit_text(st.edit_passphrase);
                st.passphrase_input_len = 0;
                st.game_passphrase_revision = st.game_passphrase_revision.wrapping_add(1);
                st.game_auth_rejected = false;
                st.show_feed_setup = false;
                st.clear_reading();
                st.update_passphrase_badge();
                st.start_preview();
            }
            ActionId::ClearPassphrase => {
                st.game_passphrase.clear();
                st.remember_game_passphrase();
                PilotUiState::clear_edit_text(st.edit_passphrase);
                st.passphrase_input_len = 0;
                st.game_passphrase_revision = st.game_passphrase_revision.wrapping_add(1);
                st.game_auth_rejected = false;
                st.show_feed_setup = false;
                st.clear_reading();
                st.update_passphrase_badge();
                st.start_preview();
            }
            ActionId::ToggleRememberPassphrase => {
                st.remember_checked = !st.remember_checked;
                if !st.game_passphrase.is_empty() {
                    st.remember_game_passphrase();
                }
            }
            ActionId::CheckUpdates => {
                if st.checking_updates {
                    return;
                }
                st.checking_updates = true;
                st.available_update = None;
                st.update_note = "Checking GitHub...".to_string();
                st.update_note_color = COL_MUTED;
                let hwnd_val = st.hwnd as usize;
                let inbox = Arc::clone(&st.inbox);
                st.rt.spawn(async move {
                    let res = check_github_updates().await;
                    PilotUiState::post_msg(
                        hwnd_val as HWND,
                        &inbox,
                        AppAsyncMsg::UpdateCheckFinished(res),
                    );
                });
            }
            ActionId::DownloadUpdate => {
                if let Some(avail) = st.available_update {
                    if avail > ReleaseSemver::CURRENT {
                        let url = download_url(avail);
                        if !open_url_in_browser(&url) {
                            st.update_note = "Could not open your browser. Try downloading from GitHub Releases.".to_string();
                            st.update_note_color = COL_CORAL;
                        }
                    }
                }
            }
            ActionId::ToggleShare => {
                if st.running {
                    st.stop_sharing();
                    return;
                }
                if !st.connected {
                    st.selected_tab = 2;
                    st.account_text =
                        "Paste your My Telemetry token and choose Save token.".to_string();
                    st.account_color = COL_INK;
                    st.sync_edit_controls();
                    InvalidateRect(st.hwnd, ptr::null(), 0);
                    UpdateWindow(st.hwnd);
                    SetFocus(st.edit_token);
                    return;
                }
                if !st.has_feed {
                    if st.game_auth_rejected || st.game_passphrase.is_empty() {
                        st.selected_tab = 2;
                        st.sync_edit_controls();
                        InvalidateRect(st.hwnd, ptr::null(), 0);
                        UpdateWindow(st.hwnd);
                        SetFocus(st.edit_passphrase);
                        return;
                    }
                    st.selected_tab = 0;
                    st.show_feed_setup = !st.show_feed_setup;
                    st.sync_edit_controls();
                    return;
                }
                st.confirm_and_start_sharing();
            }
        }
    }

    unsafe fn process_inbox(st: &mut PilotUiState) {
        loop {
            let maybe_msg = st.inbox.lock().unwrap().pop_front();
            let Some(msg) = maybe_msg else {
                break;
            };
            match msg {
                AppAsyncMsg::VerifyFinished {
                    revision,
                    save,
                    idle_check,
                    result,
                } => {
                    if idle_check {
                        st.checking_saved_token = false;
                        if !st.closing
                            && revision == st.account_revision
                            && matches!(result, Err(SenderError::TokenRejected(_)))
                        {
                            st.notify_token_rejected();
                        }
                        continue;
                    }
                    st.verifying = false;
                    if st.closing || revision != st.account_revision {
                        st.sync_edit_controls();
                        continue;
                    }
                    match result {
                        Ok(page) => {
                            st.connected = true;
                            st.personal_page = page;
                            if save {
                                st.sharing_error.clear();
                            }
                            st.account_color = COL_INK;
                            st.account_text = if save {
                                "New token verified and saved.".to_string()
                            } else {
                                "Connected with your saved token.".to_string()
                            };
                        }
                        Err(SenderError::LegacyTokenUnsupported(_)) => {
                            st.connected = false;
                            st.personal_page = None;
                            st.account_color = COL_WARN_AMBER;
                            st.account_text = "This site still issues older tokens. Use a compatible build until the site is updated.".to_string();
                        }
                        Err(SenderError::InvalidToken(_)) => {
                            st.connected = false;
                            st.personal_page = None;
                            st.account_color = COL_WARN_AMBER;
                            st.account_text = "Invalid token or untrusted server. Copy the full token from My Telemetry.".to_string();
                        }
                        Err(SenderError::TokenRejected(_)) => {
                            st.connected = false;
                            st.personal_page = None;
                            if !save {
                                st.notify_token_rejected();
                            } else {
                                st.account_color = COL_WARN_AMBER;
                                st.account_text = "Wyvern declined that token. Paste the current token from My Telemetry.".to_string();
                            }
                        }
                        Err(_) => {
                            st.connected = false;
                            st.personal_page = None;
                            st.account_color = COL_INK;
                            st.account_text = "Token could not be verified. Check your connection or paste a token from My Telemetry.".to_string();
                        }
                    }
                    st.sync_edit_controls();
                }
                AppAsyncMsg::PreviewFinished { revision, result } => {
                    st.polling = false;
                    if st.closing {
                        continue;
                    }
                    if revision != st.game_passphrase_revision {
                        st.start_preview();
                        continue;
                    }
                    if st.running {
                        continue;
                    }
                    match result {
                        Ok((reading, reason, feed_state)) => {
                            st.has_feed = reading.get("source_state").and_then(|v| v.as_str())
                                == Some("available");
                            st.game_auth_rejected = reason.as_deref()
                                == Some("game_passphrase_required_or_rejected");
                            st.update_passphrase_badge();
                            if st.game_auth_rejected {
                                st.feed_badge = Badge {
                                    icon: "!",
                                    text: "Game passphrase required · Account".to_string(),
                                    tone: BadgeTone::Error,
                                };
                            } else {
                                st.update_feed_badge_from_state(feed_state);
                            }
                            st.set_latest_reading(reading);
                        }
                        Err(()) => {
                            st.clear_reading();
                            st.update_feed_badge_from_state(GameFeedState::Error);
                        }
                    }
                }
                AppAsyncMsg::StreamEvent(ev) => {
                    if st.stopping || !st.running {
                        continue;
                    }
                    match ev {
                        StreamUiEvent::LocalTarget(model_raw) => {
                            let model = model_raw.replace('_', " ");
                            st.local_target_text = if model.is_empty() {
                                "Target Neutralized".to_string()
                            } else {
                                format!("Target Neutralized - {model}")
                            };
                            st.local_target_expires =
                                Some(Instant::now() + Duration::from_secs(15));
                        }
                        StreamUiEvent::Accepted { view, .. } => {
                            st.last_receipt = Some(Utc::now());
                            st.has_feed = view.get("source_state").and_then(|v| v.as_str())
                                == Some("available");
                            st.update_feed_badge_from_state(if st.has_feed {
                                GameFeedState::Live
                            } else {
                                GameFeedState::Waiting
                            });
                            st.set_latest_reading(view);
                        }
                    }
                }
                AppAsyncMsg::StreamEnded(result) => {
                    let was_stopping = st.stopping;
                    st.running = false;
                    st.stopping = false;
                    st.stream_stop_tx = None;
                    st.local_target_text.clear();
                    st.local_target_expires = None;
                    st.clear_reading();
                    st.sync_edit_controls();

                    match result {
                        Ok(()) => {
                            if !was_stopping {
                                st.sharing_error.clear();
                            }
                        }
                        Err(SenderError::TokenRejected(_)) => {
                            st.notify_token_rejected();
                        }
                        Err(SenderError::GamePassphraseRejected(_)) => {
                            st.game_auth_rejected = true;
                            st.update_passphrase_badge();
                            st.sharing_error = "Game passphrase declined. Copy the current passphrase from Star Citizen and update it in Account.".to_string();
                        }
                        Err(SenderError::HttpStatus { status: 409, .. }) => {
                            st.sharing_error = "Sharing ended. The run was stopped, replaced, or expired.".to_string();
                        }
                        Err(SenderError::HttpStatus { status: 423, .. }) => {
                            st.sharing_error =
                                "Telemetry uploads are currently paused.".to_string();
                        }
                        Err(SenderError::HttpStatus { status: 403, .. }) => {
                            st.sharing_error =
                                "Sharing denied. Check your Wyvern role.".to_string();
                        }
                        Err(SenderError::HttpStatus { status: 400, .. }) => {
                            st.sharing_error = "Wyvern rejected a telemetry reading (HTTP 400). Reopen the latest client and retry.".to_string();
                        }
                        Err(SenderError::HttpStatus { status: 429, .. }) => {
                            st.sharing_error = "Wyvern is receiving too many updates (HTTP 429). Wait a few seconds and retry.".to_string();
                        }
                        Err(SenderError::HttpStatus { status: 503, .. }) => {
                            st.sharing_error = "Wyvern intake is temporarily unavailable (HTTP 503). Try sharing again shortly.".to_string();
                        }
                        Err(SenderError::CockpitFeed(_)) => {
                            st.sharing_error = "The local game reader stopped. Check that Game Telemetry is still enabled, then retry sharing.".to_string();
                        }
                        Err(SenderError::UnexpectedReceipt(_)) => {
                            st.sharing_error = "Wyvern returned an unexpected sharing receipt. Check My Telemetry before trying again.".to_string();
                        }
                        Err(_) => {
                            if !was_stopping {
                                st.sharing_error = "Sender stopped. Check My Telemetry to confirm withdrawal. Unrefreshed readings expire after 30 seconds.".to_string();
                            }
                        }
                    }

                    if st.closing {
                        DestroyWindow(st.hwnd);
                        return;
                    }
                    st.start_preview();
                }
                AppAsyncMsg::UpdateCheckFinished(result) => {
                    st.checking_updates = false;
                    match result {
                        Ok(latest) if latest > ReleaseSemver::CURRENT => {
                            st.available_update = Some(latest);
                            st.update_note_color = COL_MUTED;
                            st.update_note = "Download Wyvern-Telemetry-Setup.exe (unsigned). Stop sharing, close Wyvern Telemetry, run the installer and choose Update to keep your settings.".to_string();
                        }
                        Ok(_) => {
                            st.available_update = None;
                            st.update_note_color = COL_MINT;
                            st.update_note = "Up to date".to_string();
                        }
                        Err(_) => {
                            st.available_update = None;
                            st.update_note_color = COL_CORAL;
                            st.update_note =
                                "Could not check GitHub. Try again later.".to_string();
                        }
                    }
                }
            }
        }
        InvalidateRect(st.hwnd, ptr::null(), 0);
    }

    unsafe extern "system" fn main_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let st_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PilotUiState;
        match msg {
            WM_ERASEBKGND => 1,
            WM_GETMINMAXINFO => {
                let mmi = &mut *(lparam as *mut MINMAXINFO);
                let dpi = {
                    let d = GetDpiForWindow(hwnd);
                    if d == 0 { 96 } else { d }
                };
                mmi.ptMinTrackSize = POINT {
                    x: scale_dpi(dpi, 420),
                    y: scale_dpi(dpi, 480),
                };
                0
            }
            WM_DPICHANGED => {
                if !st_ptr.is_null() {
                    let st = &mut *st_ptr;
                    let new_dpi = (wparam & 0xFFFF) as u32;
                    st.fonts.destroy();
                    st.fonts = Fonts::create(new_dpi);
                    SendMessageW(st.edit_token, WM_SETFONT, st.fonts.body as usize, 1);
                    SendMessageW(st.edit_passphrase, WM_SETFONT, st.fonts.body as usize, 1);
                    let suggested = &*(lparam as *const RECT);
                    SetWindowPos(
                        hwnd,
                        ptr::null_mut(),
                        suggested.left,
                        suggested.top,
                        suggested.right - suggested.left,
                        suggested.bottom - suggested.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    InvalidateRect(hwnd, ptr::null(), 0);
                }
                0
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
                if !st_ptr.is_null() {
                    let st = &*st_ptr;
                    let hdc = wparam as HDC;
                    SetBkColor(hdc, COL_CANVAS);
                    SetTextColor(hdc, COL_INK);
                    return st.edit_bg_brush as LRESULT;
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_COMMAND => {
                if !st_ptr.is_null() {
                    let st = &mut *st_ptr;
                    let id = wparam & 0xFFFF;
                    let code = ((wparam >> 16) & 0xFFFF) as u32;
                    if code == EN_CHANGE {
                        if id == ID_EDIT_TOKEN {
                            st.token_input_len = GetWindowTextLengthW(st.edit_token).max(0) as usize;
                            InvalidateRect(hwnd, ptr::null(), 0);
                        } else if id == ID_EDIT_PASSPHRASE {
                            st.passphrase_input_len =
                                GetWindowTextLengthW(st.edit_passphrase).max(0) as usize;
                            InvalidateRect(hwnd, ptr::null(), 0);
                        }
                    }
                }
                0
            }
            WM_MOUSEWHEEL => {
                if !st_ptr.is_null() {
                    let st = &mut *st_ptr;
                    let delta = ((wparam >> 16) as i16) as i32;
                    let step = st.dpi_px(44);
                    match st.selected_tab {
                        0 => {
                            st.scroll_overview = (st.scroll_overview - (delta * step) / 120)
                                .clamp(0, st.max_scroll_overview);
                        }
                        1 => {
                            st.scroll_fields = (st.scroll_fields - (delta * step) / 120)
                                .clamp(0, st.max_scroll_fields);
                        }
                        2 => {
                            st.scroll_account = (st.scroll_account - (delta * step) / 120)
                                .clamp(0, st.max_scroll_account);
                        }
                        _ => {}
                    }
                    InvalidateRect(hwnd, ptr::null(), 0);
                }
                0
            }
            WM_MOUSEMOVE => {
                if !st_ptr.is_null() {
                    let st = &mut *st_ptr;
                    let x = (lparam & 0xFFFF) as i16 as i32;
                    let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                    st.mouse_pos = (x, y);
                    let new_hover = st
                        .hit_regions
                        .iter()
                        .find(|r| r.enabled && r.contains(x, y))
                        .map(|r| r.action);
                    let new_tip = st
                        .tooltip_regions
                        .iter()
                        .find(|t| in_rect(t.rect, x, y))
                        .map(|t| t.text.clone());
                    if new_hover != st.hovered_action || new_tip != st.active_tooltip {
                        st.hovered_action = new_hover;
                        st.active_tooltip = new_tip;
                        InvalidateRect(hwnd, ptr::null(), 0);
                    }
                }
                0
            }
            WM_LBUTTONDOWN => {
                if !st_ptr.is_null() {
                    let st = &mut *st_ptr;
                    let x = (lparam & 0xFFFF) as i16 as i32;
                    let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                    st.pressed_action = st
                        .hit_regions
                        .iter()
                        .find(|r| r.enabled && r.contains(x, y))
                        .map(|r| r.action);
                    if st.pressed_action.is_some() {
                        SetCapture(hwnd);
                    }
                }
                0
            }
            WM_LBUTTONUP => {
                if !st_ptr.is_null() {
                    ReleaseCapture();
                    let st = &mut *st_ptr;
                    let x = (lparam & 0xFFFF) as i16 as i32;
                    let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                    let released_on = st
                        .hit_regions
                        .iter()
                        .find(|r| r.enabled && r.contains(x, y))
                        .map(|r| r.action);
                    let pressed = st.pressed_action.take();
                    if let (Some(p), Some(r)) = (pressed, released_on) {
                        if p == r {
                            handle_action(st, r);
                            InvalidateRect(hwnd, ptr::null(), 0);
                        }
                    }
                }
                0
            }
            WM_TIMER => {
                if !st_ptr.is_null() {
                    let st = &mut *st_ptr;
                    if wparam == TIMER_PREVIEW {
                        if st
                            .local_target_expires
                            .is_some_and(|exp| Instant::now() >= exp)
                        {
                            st.local_target_expires = None;
                            st.local_target_text.clear();
                            InvalidateRect(hwnd, ptr::null(), 0);
                        }
                        if st.running {
                            if st.last_receipt.is_some() && !st.is_receipt_fresh() {
                                st.clear_reading();
                                InvalidateRect(hwnd, ptr::null(), 0);
                            }
                        } else {
                            st.start_preview();
                            InvalidateRect(hwnd, ptr::null(), 0);
                        }
                    } else if wparam == TIMER_ACCOUNT {
                        st.start_idle_token_check();
                    }
                }
                0
            }
            WM_ASYNC_EVENT => {
                if !st_ptr.is_null() {
                    process_inbox(&mut *st_ptr);
                }
                0
            }
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                if !st_ptr.is_null() {
                    let st = &mut *st_ptr;
                    let mut rc: RECT = std::mem::zeroed();
                    GetClientRect(hwnd, &mut rc);
                    let w = (rc.right - rc.left).max(1);
                    let h = (rc.bottom - rc.top).max(1);

                    let mem_dc = CreateCompatibleDC(hdc);
                    let mem_bmp = CreateCompatibleBitmap(hdc, w, h);
                    let old_bmp = SelectObject(mem_dc, mem_bmp as *mut _);
                    SetBkMode(mem_dc, TRANSPARENT as i32);

                    paint_main_window(mem_dc, st, w, h);
                    BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);

                    SelectObject(mem_dc, old_bmp);
                    DeleteObject(mem_bmp as *mut _);
                    DeleteDC(mem_dc);
                }
                EndPaint(hwnd, &ps);
                0
            }
            WM_CLOSE => {
                if !st_ptr.is_null() {
                    let st = &mut *st_ptr;
                    st.closing = true;
                    KillTimer(hwnd, TIMER_PREVIEW);
                    KillTimer(hwnd, TIMER_ACCOUNT);
                    if st.running {
                        st.stop_sharing();
                        InvalidateRect(hwnd, ptr::null(), 0);
                        return 0;
                    }
                }
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    unsafe {
        let hinst = GetModuleHandleW(ptr::null());
        let class_name = wide("WyvernTelemetryPilotWindow");
        let icon_big = LoadImageW(
            hinst,
            1usize as *const u16,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXICON),
            GetSystemMetrics(SM_CYICON),
            0,
        );
        let icon_small = LoadImageW(
            hinst,
            1usize as *const u16,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            0,
        );

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(main_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: icon_big as HICON,
            hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: icon_small as HICON,
        };
        RegisterClassExW(&wc);

        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let screen_h = GetSystemMetrics(SM_CYSCREEN);
        let title = wide("Wyvern Telemetry");
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            (screen_w - 720) / 2,
            (screen_h - 600) / 2,
            720,
            600,
            ptr::null_mut(),
            ptr::null_mut(),
            hinst,
            ptr::null(),
        );
        if hwnd.is_null() {
            ReleaseMutex(single_mutex);
            CloseHandle(single_mutex);
            return 1;
        }

        if !icon_big.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, icon_big as isize);
        }
        if !icon_small.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, icon_small as isize);
        }
        apply_dark_window_frame(hwnd);

        let dpi = {
            let d = GetDpiForWindow(hwnd);
            if d == 0 { 96 } else { d }
        };
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: scale_dpi(dpi, 680),
            bottom: scale_dpi(dpi, 550),
        };
        AdjustWindowRectEx(&mut rc, WS_OVERLAPPEDWINDOW, 0, 0);
        let adj_w = rc.right - rc.left;
        let adj_h = rc.bottom - rc.top;
        SetWindowPos(
            hwnd,
            ptr::null_mut(),
            (screen_w - adj_w) / 2,
            (screen_h - adj_h) / 2,
            adj_w,
            adj_h,
            SWP_NOZORDER,
        );

        let fonts = Fonts::create(dpi);
        let edit_cls = wide("EDIT");
        let edit_style = WS_CHILD
            | WS_BORDER
            | WS_TABSTOP
            | (ES_PASSWORD as u32)
            | (ES_AUTOHSCROLL as u32);
        let edit_token = CreateWindowExW(
            0,
            edit_cls.as_ptr(),
            ptr::null(),
            edit_style,
            0,
            0,
            100,
            24,
            hwnd,
            ID_EDIT_TOKEN as *mut _,
            hinst,
            ptr::null(),
        );
        SendMessageW(edit_token, WM_SETFONT, fonts.body as usize, 1);
        SendMessageW(edit_token, EM_SETLIMITTEXT, 1024, 0);

        let edit_passphrase = CreateWindowExW(
            0,
            edit_cls.as_ptr(),
            ptr::null(),
            edit_style,
            0,
            0,
            100,
            24,
            hwnd,
            ID_EDIT_PASSPHRASE as *mut _,
            hinst,
            ptr::null(),
        );
        SendMessageW(edit_passphrase, WM_SETFONT, fonts.body as usize, 1);
        SendMessageW(edit_passphrase, EM_SETLIMITTEXT, 128, 0);

        let mut loaded_passphrase = String::new();
        let mut storage_error = false;
        match read_game_passphrase() {
            Ok(p) => loaded_passphrase = p,
            Err(_) => storage_error = true,
        }
        let remembered = !loaded_passphrase.is_empty();

        let legacy_profile_path = std::env::current_exe().ok().and_then(|exe| {
            let dir = exe.parent()?;
            let cand1 = dir.join(r"windows\bin\legacy-route.signed");
            if cand1.is_file() {
                return Some(cand1);
            }
            let cand2 = dir
                .parent()?
                .parent()?
                .join(r"windows\bin\legacy-route.signed");
            Some(cand2)
        });

        let mut ui_state = Box::new(PilotUiState {
            hwnd,
            rt: Arc::clone(&rt),
            inbox: Arc::new(Mutex::new(VecDeque::new())),
            fonts,
            edit_bg_brush: CreateSolidBrush(COL_CANVAS),
            edit_token,
            edit_passphrase,
            crest: CrestImage::load(),
            crest_scaled: (0, Vec::new()),
            legacy_profile_path,

            selected_tab: 0,
            scroll_overview: 0,
            scroll_fields: 0,
            scroll_account: 0,
            max_scroll_overview: 0,
            max_scroll_fields: 0,
            max_scroll_account: 0,

            account_revision: 0,
            checking_saved_token: false,
            show_feed_setup: false,
            game_auth_rejected: false,
            game_passphrase: loaded_passphrase,
            game_passphrase_revision: 0,
            passphrase_remembered: remembered,
            passphrase_storage_error: storage_error,
            remember_checked: remembered,

            account_text: "Checking saved token...".to_string(),
            account_color: COL_INK,
            feed_badge: Badge {
                icon: "⋯",
                text: "Checking gRPC".to_string(),
                tone: BadgeTone::Waiting,
            },
            passphrase_badge: Badge {
                icon: "○",
                text: "No passphrase set".to_string(),
                tone: BadgeTone::Neutral,
            },

            local_target_text: String::new(),
            local_target_expires: None,
            sharing_error: String::new(),
            last_receipt: None,

            polling: false,
            connected: false,
            verifying: false,
            running: false,
            stopping: false,
            closing: false,
            has_feed: false,

            personal_page: None,
            latest: None,
            field_rows: build_field_rows(None),
            stream_stop_tx: None,

            checking_updates: false,
            available_update: None,
            update_note: String::new(),
            update_note_color: COL_MUTED,

            token_input_len: 0,
            passphrase_input_len: 0,

            hit_regions: Vec::new(),
            tooltip_regions: Vec::new(),
            hovered_action: None,
            pressed_action: None,
            active_tooltip: None,
            mouse_pos: (0, 0),
        });
        ui_state.update_passphrase_badge();

        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            (&mut *ui_state as *mut PilotUiState) as isize,
        );

        SetTimer(hwnd, TIMER_PREVIEW, 3000, None);
        SetTimer(hwnd, TIMER_ACCOUNT, 60_000, None);

        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);

        // Kick off initial Preview() and Verify(save=false) just like PilotApp.Shown
        ui_state.start_preview();
        ui_state.start_verify(false);
        InvalidateRect(hwnd, ptr::null(), 0);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        ui_state.fonts.destroy();
        DeleteObject(ui_state.edit_bg_brush as *mut _);
        ReleaseMutex(single_mutex);
        CloseHandle(single_mutex);
    }

    0
}

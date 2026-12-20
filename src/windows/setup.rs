use crate::windows::credentials::{forget_client_token, save_game_passphrase};
use crate::windows::integrity::is_reparse_point;
use crate::windows::taskbar::{create_shortcut, read_shortcut_target};
use crate::windows::updates::ReleaseSemver;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use uuid::Uuid;
use zip::ZipArchive;

pub const EMBEDDED_PRIVACY_POLICY: &str = include_str!("../../PRIVACY.md");
pub const EMBEDDED_PACKAGE_ZIP: &[u8] = include_bytes!(env!("WYVERN_EMBED_PACKAGE_PATH"));

const APP_EXE_NAME: &str = "Wyvern Telemetry.exe";

fn reject_link_io(path: &Path) -> Result<(), String> {
    if is_reparse_point(path)? {
        return Err("Unexpected linked path in installation.".to_string());
    }
    Ok(())
}

fn check_tree_no_links(dir: &Path) -> Result<(), String> {
    reject_link_io(dir)?;
    let entries = fs::read_dir(dir).map_err(|e| e.to_string())?;
    for entry_res in entries {
        let entry = entry_res.map_err(|e| e.to_string())?;
        let p = entry.path();
        reject_link_io(&p)?;
        if fs::symlink_metadata(&p)
            .map_err(|e| e.to_string())?
            .is_dir()
        {
            check_tree_no_links(&p)?;
        }
    }
    Ok(())
}

fn release_matches_zip(root: &Path, zip_bytes: &[u8]) -> bool {
    let Ok(mut archive) = ZipArchive::new(Cursor::new(zip_bytes)) else {
        return false;
    };
    let mut expected: HashMap<String, (u64, [u8; 32])> = HashMap::new();
    for i in 0..archive.len() {
        let Ok(mut file) = archive.by_index(i) else {
            return false;
        };
        if file.is_dir() {
            continue;
        }
        let rel_norm = file.name().replace('\\', "/");
        if rel_norm.ends_with('/') {
            continue;
        }
        let mut buf = Vec::with_capacity(file.size() as usize);
        if file.read_to_end(&mut buf).is_err() {
            return false;
        }
        let digest: [u8; 32] = Sha256::digest(&buf).into();
        let full_key = root
            .join(rel_norm.replace('/', std::path::MAIN_SEPARATOR_STR))
            .to_string_lossy()
            .to_ascii_lowercase();
        expected.insert(full_key, (buf.len() as u64, digest));
    }

    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if is_reparse_point(&dir).unwrap_or(true) {
            return false;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            return false;
        };
        for entry_res in entries {
            let Ok(entry) = entry_res else {
                return false;
            };
            let p = entry.path();
            if is_reparse_point(&p).unwrap_or(true) {
                return false;
            }
            let Ok(meta) = fs::symlink_metadata(&p) else {
                return false;
            };
            if meta.is_dir() {
                stack.push(p);
                continue;
            }
            let key = p.to_string_lossy().to_ascii_lowercase();
            let Some((exp_len, exp_hash)) = expected.remove(&key) else {
                return false;
            };
            if meta.len() != exp_len {
                return false;
            }
            let Ok(stored) = fs::read(&p) else {
                return false;
            };
            let actual_hash: [u8; 32] = Sha256::digest(&stored).into();
            if actual_hash != exp_hash {
                return false;
            }
        }
    }

    expected.is_empty()
}

pub fn install_from_zip_bytes(
    zip_bytes: &[u8],
    releases_dir: &Path,
    programs_dir: &Path,
) -> Result<PathBuf, String> {
    if zip_bytes.is_empty() {
        return Err("Embedded client package is empty. Build with Package-Rust.ps1.".to_string());
    }
    fs::create_dir_all(releases_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(programs_dir).map_err(|e| e.to_string())?;

    let id = hex::encode_upper(Sha256::digest(zip_bytes));
    let mut dest = releases_dir.join(&id);
    if dest.exists() && !release_matches_zip(&dest, zip_bytes) {
        dest = releases_dir.join(format!("{id}-repair-{}", Uuid::new_v4().simple()));
    }

    if !dest.exists() {
        let stage = releases_dir.join(format!("stage-{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
        let extract_res = (|| -> Result<(), String> {
            let mut archive =
                ZipArchive::new(Cursor::new(zip_bytes)).map_err(|e| e.to_string())?;
            for i in 0..archive.len() {
                let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
                let Some(enclosed) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
                    return Err("Unsafe path in client package.".to_string());
                };
                let out_path = stage.join(enclosed);
                if entry.is_dir() {
                    fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
                } else {
                    if let Some(parent) = out_path.parent() {
                        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                    let mut out_file = fs::File::create(&out_path).map_err(|e| e.to_string())?;
                    std::io::copy(&mut entry, &mut out_file).map_err(|e| e.to_string())?;
                }
            }

            let has_rust_layout = stage.join(APP_EXE_NAME).is_file()
                && stage.join("wyvern-cli.exe").is_file()
                && stage.join("docs/PRIVACY.md").is_file();
            let has_legacy_layout = stage.join(APP_EXE_NAME).is_file()
                && stage.join(r"windows\Client-Token.ps1").is_file();
            if !has_rust_layout && !has_legacy_layout {
                return Err("Incomplete client package.".to_string());
            }
            fs::rename(&stage, &dest).map_err(|e| e.to_string())?;
            Ok(())
        })();

        if stage.exists() {
            let _ = fs::remove_dir_all(&stage);
        }
        extract_res?;
    }

    let exe = dest.join(APP_EXE_NAME);
    let link = programs_dir.join("Wyvern Telemetry.lnk");
    let temp = programs_dir.join(format!("Wyvern-{}.lnk", Uuid::new_v4().simple()));
    let shortcut_res = (|| -> Result<(), String> {
        create_shortcut(&temp, &exe, &dest)?;
        if link.exists() {
            let _ = fs::remove_file(&link);
        }
        fs::rename(&temp, &link).map_err(|e| e.to_string())?;
        Ok(())
    })();
    if temp.exists() {
        let _ = fs::remove_file(&temp);
    }
    shortcut_res?;
    Ok(exe)
}

pub fn remove_installed_files(releases_dir: &Path, programs_dir: &Path) -> Result<(), String> {
    if releases_dir.exists() {
        if let Some(p1) = releases_dir.parent() {
            if let Some(p2) = p1.parent() {
                if p2.exists() {
                    reject_link_io(p2)?;
                }
            }
            if p1.exists() {
                reject_link_io(p1)?;
            }
        }
        reject_link_io(releases_dir)?;

        let dir_re = Regex::new(r"\A[A-F0-9]{64}(-repair-[a-f0-9]{32})?\z").unwrap();
        for entry_res in fs::read_dir(releases_dir).map_err(|e| e.to_string())? {
            let entry = entry_res.map_err(|e| e.to_string())?;
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if !dir_re.is_match(&name) {
                continue;
            }
            check_tree_no_links(&path)?;
            let is_wyvern_release = path.join(APP_EXE_NAME).is_file()
                && (path.join("wyvern-cli.exe").is_file()
                    || path.join(r"windows\Client-Token.ps1").is_file());
            if is_wyvern_release {
                fs::remove_dir_all(&path).map_err(|e| e.to_string())?;
            }
        }
    }

    let link = programs_dir.join("Wyvern Telemetry.lnk");
    if link.exists() {
        reject_link_io(&link)?;
        if let Ok(target) = read_shortcut_target(&link) {
            if !target.is_empty() {
                let norm = |p: &Path| -> String {
                    let s = fs::canonicalize(p)
                        .unwrap_or_else(|_| p.to_path_buf())
                        .to_string_lossy()
                        .replace('/', "\\")
                        .to_ascii_lowercase();
                    s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
                };
                let target_full = norm(Path::new(&target));
                let releases_full = norm(releases_dir);
                let prefix = format!("{}\\", releases_full.trim_end_matches('\\'));
                if target_full.starts_with(&prefix) {
                    fs::remove_file(&link).map_err(|e| e.to_string())?;
                }
            }
        }
    }
    Ok(())
}

pub fn default_releases_and_programs() -> Result<(PathBuf, PathBuf), String> {
    let local_app_data = std::env::var("LOCALAPPDATA")
        .map_err(|_| "LOCALAPPDATA environment variable is missing.".to_string())?;
    let app_data = std::env::var("APPDATA")
        .map_err(|_| "APPDATA environment variable is missing.".to_string())?;
    let releases = PathBuf::from(local_app_data)
        .join("Wyvern")
        .join("Telemetry")
        .join("Releases");
    let programs = PathBuf::from(app_data)
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs");
    Ok((releases, programs))
}

#[cfg(windows)]
pub fn run_setup_wizard_gui() -> i32 {
    use std::ffi::c_void;
    use std::ptr;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, HWND, LPARAM, LRESULT, RECT, WAIT_ABANDONED, WAIT_OBJECT_0,
        WPARAM,
    };
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    use windows_sys::Win32::Graphics::Gdi::{
        CreateFontW, CreateSolidBrush, DeleteObject, GetStockObject, SetBkColor, SetTextColor,
        DEFAULT_GUI_FONT, HBRUSH, HDC, HFONT,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{
        CreateMutexW, OpenMutexW, ReleaseMutex, WaitForSingleObject,
    };
    const SYNCHRONIZE: u32 = 0x0010_0000;
    use windows_sys::Win32::UI::HiDpi::{
        GetDpiForWindow, SetProcessDpiAwarenessContext,
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }
    const fn rgb(r: u8, g: u8, b: u8) -> u32 {
        (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
    }

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let mutex_name = wide(r"Local\WyvernTelemetrySetup");
    let guard = unsafe { CreateMutexW(ptr::null(), 0, mutex_name.as_ptr()) };
    if guard.is_null() {
        return 1;
    }
    let wait = unsafe { WaitForSingleObject(guard, 0) };
    if wait != WAIT_OBJECT_0 && wait != WAIT_ABANDONED {
        let msg = wide("Wyvern Telemetry Setup is already open.");
        let cap = wide("Wyvern Telemetry Setup");
        unsafe {
            MessageBoxW(ptr::null_mut(), msg.as_ptr(), cap.as_ptr(), MB_OK);
            CloseHandle(guard);
        }
        return 0;
    }

    const ID_NEXT: usize = 101;
    const ID_REMOVE: usize = 102;
    const ID_CANCEL: usize = 103;
    const ID_OPEN_AFTER: usize = 104;
    const WM_SETUP_DONE: u32 = WM_APP + 10;
    const WM_REMOVE_DONE: u32 = WM_APP + 11;

    struct SetupState {
        bg_brush: HBRUSH,
        edit_brush: HBRUSH,
        font_regular: HFONT,
        font_bold: HFONT,
        lbl_message: HWND,
        txt_privacy: HWND,
        chk_open_after: HWND,
        btn_next: HWND,
        btn_remove: HWND,
        btn_cancel: HWND,
        installing: bool,
        installed_exe: Option<PathBuf>,
        open_after_checked: bool,
        releases_dir: PathBuf,
        programs_dir: PathBuf,
        pending_result: Option<Result<PathBuf, String>>,
        pending_remove_result: Option<Result<(), String>>,
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SetupState;
        match msg {
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
                if !state_ptr.is_null() {
                    let st = &*state_ptr;
                    let hdc = wparam as HDC;
                    if lparam as HWND == st.txt_privacy {
                        SetBkColor(hdc, rgb(32, 39, 50));
                        SetTextColor(hdc, rgb(245, 245, 245));
                        return st.edit_brush as LRESULT;
                    }
                    SetBkColor(hdc, rgb(22, 27, 35));
                    SetTextColor(hdc, rgb(245, 245, 245));
                    return st.bg_brush as LRESULT;
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_CTLCOLOREDIT => {
                if !state_ptr.is_null() {
                    let st = &*state_ptr;
                    let hdc = wparam as HDC;
                    SetBkColor(hdc, rgb(32, 39, 50));
                    SetTextColor(hdc, rgb(245, 245, 245));
                    return st.edit_brush as LRESULT;
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_COMMAND => {
                if state_ptr.is_null() {
                    return 0;
                }
                let st = &mut *state_ptr;
                let id = wparam & 0xFFFF;
                match id {
                    ID_OPEN_AFTER => {
                        st.open_after_checked = !st.open_after_checked;
                        SendMessageW(
                            st.chk_open_after,
                            BM_SETCHECK,
                            usize::from(st.open_after_checked),
                            0,
                        );
                    }
                    ID_CANCEL => {
                        if !st.installing {
                            DestroyWindow(hwnd);
                        }
                    }
                    ID_NEXT => {
                        if st.installing {
                            return 0;
                        }
                        if let Some(ref exe) = st.installed_exe {
                            launch_or_warn(hwnd, st, exe);
                            return 0;
                        }
                        st.installing = true;
                        set_controls_enabled(st, false);
                        set_text(
                            st.lbl_message,
                            "Installing the client and updating the Start menu shortcut...",
                        );
                        let rel = st.releases_dir.clone();
                        let prog = st.programs_dir.clone();
                        let hwnd_val = hwnd as usize;
                        let ptr_val = state_ptr as usize;
                        std::thread::spawn(move || {
                            let res = install_from_zip_bytes(EMBEDDED_PACKAGE_ZIP, &rel, &prog);
                            unsafe {
                                (*(ptr_val as *mut SetupState)).pending_result = Some(res);
                                PostMessageW(hwnd_val as HWND, WM_SETUP_DONE, 0, 0);
                            }
                        });
                    }
                    ID_REMOVE => {
                        if st.installing {
                            return 0;
                        }
                        let q1 = wide("Remove all installed Wyvern Telemetry versions and the Start menu shortcut?");
                        let c1 = wide("Uninstall");
                        if MessageBoxW(
                            hwnd,
                            q1.as_ptr(),
                            c1.as_ptr(),
                            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
                        ) != IDYES
                        {
                            return 0;
                        }
                        let q2 = wide("Also remove your saved account token and game passphrase from this PC? This affects portable copies too.");
                        let c2 = wide("Saved credentials");
                        let clear_choice = MessageBoxW(
                            hwnd,
                            q2.as_ptr(),
                            c2.as_ptr(),
                            MB_YESNOCANCEL | MB_ICONQUESTION | MB_DEFBUTTON2,
                        );
                        if clear_choice == IDCANCEL {
                            return 0;
                        }
                        let clear_creds = clear_choice == IDYES;
                        st.installing = true;
                        set_controls_enabled(st, false);
                        let rel = st.releases_dir.clone();
                        let prog = st.programs_dir.clone();
                        let hwnd_val = hwnd as usize;
                        let ptr_val = state_ptr as usize;
                        std::thread::spawn(move || {
                            let res = perform_uninstall(&rel, &prog, clear_creds);
                            unsafe {
                                (*(ptr_val as *mut SetupState)).pending_remove_result = Some(res);
                                PostMessageW(hwnd_val as HWND, WM_REMOVE_DONE, 0, 0);
                            }
                        });
                    }
                    _ => {}
                }
                0
            }
            WM_SETUP_DONE => {
                if !state_ptr.is_null() {
                    let st = &mut *state_ptr;
                    st.installing = false;
                    set_controls_enabled(st, true);
                    if let Some(res) = st.pending_result.take() {
                        match res {
                            Ok(exe) => {
                                st.installed_exe = Some(exe.clone());
                                set_text(
                                    st.lbl_message,
                                    "Installation complete. Launch the updated client here or from Start.",
                                );
                                set_text(st.btn_next, "Launch");
                                set_text(st.btn_cancel, "Finish");
                                ShowWindow(st.btn_remove, SW_SHOW);
                                ShowWindow(st.chk_open_after, SW_HIDE);
                                if st.open_after_checked {
                                    launch_or_warn(hwnd, st, &exe);
                                }
                            }
                            Err(e) => {
                                set_text(
                                    st.lbl_message,
                                    &format!("Installation could not finish. {e}"),
                                );
                                set_text(st.btn_next, "Retry");
                            }
                        }
                    }
                }
                0
            }
            WM_REMOVE_DONE => {
                if !state_ptr.is_null() {
                    let st = &mut *state_ptr;
                    st.installing = false;
                    set_controls_enabled(st, true);
                    if let Some(res) = st.pending_remove_result.take() {
                        match res {
                            Ok(()) => {
                                set_text(st.lbl_message, "Wyvern Telemetry was removed.");
                                ShowWindow(st.btn_next, SW_HIDE);
                                ShowWindow(st.btn_remove, SW_HIDE);
                                ShowWindow(st.chk_open_after, SW_HIDE);
                                set_text(st.btn_cancel, "Finish");
                            }
                            Err(e) => {
                                st.installed_exe = None;
                                set_text(st.lbl_message, &format!("Removal incomplete. {e}"));
                                set_text(st.btn_next, "Install");
                            }
                        }
                    }
                }
                0
            }
            WM_CLOSE => {
                if !state_ptr.is_null() && (*state_ptr).installing {
                    return 0;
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

    unsafe fn set_text(hwnd: HWND, text: &str) {
        let w = wide(text);
        SetWindowTextW(hwnd, w.as_ptr());
    }

    unsafe fn set_controls_enabled(st: &SetupState, enabled: bool) {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
        let flag = i32::from(enabled);
        EnableWindow(st.btn_next, flag);
        EnableWindow(st.btn_remove, flag);
        EnableWindow(st.btn_cancel, flag);
        EnableWindow(st.chk_open_after, flag);
    }

    unsafe fn launch_or_warn(hwnd: HWND, st: &SetupState, exe: &Path) {
        let pilot_mutex_name = wide(r"Local\WyvernTelemetryPilotUI");
        let existing = OpenMutexW(SYNCHRONIZE, 0, pilot_mutex_name.as_ptr());
        if !existing.is_null() {
            CloseHandle(existing);
            set_text(
                st.lbl_message,
                "Close the running Wyvern Telemetry client, then choose Launch.",
            );
            return;
        }
        let mut cmd = std::process::Command::new(exe);
        if let Some(dir) = exe.parent() {
            cmd.current_dir(dir);
        }
        match cmd.spawn() {
            Ok(_) => {
                DestroyWindow(hwnd);
            }
            Err(e) => {
                set_text(
                    st.lbl_message,
                    &format!("Could not launch the client. {e}"),
                );
            }
        }
    }

    fn perform_uninstall(
        releases_dir: &Path,
        programs_dir: &Path,
        clear_creds: bool,
    ) -> Result<(), String> {
        let pilot_name = wide(r"Local\WyvernTelemetryPilotUI");
        let pilot_mutex = unsafe { CreateMutexW(ptr::null(), 0, pilot_name.as_ptr()) };
        if pilot_mutex.is_null() {
            return Err("Close Wyvern Telemetry first.".to_string());
        }
        let wait = unsafe { WaitForSingleObject(pilot_mutex, 0) };
        if wait != WAIT_OBJECT_0 && wait != WAIT_ABANDONED {
            unsafe { CloseHandle(pilot_mutex) };
            return Err("Close Wyvern Telemetry first.".to_string());
        }
        let res = (|| -> Result<(), String> {
            remove_installed_files(releases_dir, programs_dir)?;
            if clear_creds {
                forget_client_token()
                    .map_err(|_| "Could not remove the saved token.".to_string())?;
                let _ = save_game_passphrase("");
            }
            Ok(())
        })();
        unsafe {
            ReleaseMutex(pilot_mutex);
            CloseHandle(pilot_mutex);
        }
        res
    }

    let Ok((releases_dir, programs_dir)) = default_releases_and_programs() else {
        unsafe {
            ReleaseMutex(guard);
            CloseHandle(guard);
        }
        return 1;
    };

    unsafe {
        let hinst = GetModuleHandleW(ptr::null());
        let class_name = wide("WyvernTelemetrySetupWindow");
        let bg_brush = CreateSolidBrush(rgb(22, 27, 35));
        let edit_brush = CreateSolidBrush(rgb(32, 39, 50));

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
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: icon_big as HICON,
            hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
            hbrBackground: bg_brush,
            lpszMenuName: ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: icon_small as HICON,
        };
        RegisterClassExW(&wc);

        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let screen_h = GetSystemMetrics(SM_CYSCREEN);
        let win_w = 470;
        let win_h = 430;
        let title = wide("Wyvern Telemetry Setup");
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU,
            (screen_w - win_w) / 2,
            (screen_h - win_h) / 2,
            win_w,
            win_h,
            ptr::null_mut(),
            ptr::null_mut(),
            hinst,
            ptr::null(),
        );
        if hwnd.is_null() {
            let _ = GetLastError();
            ReleaseMutex(guard);
            CloseHandle(guard);
            return 1;
        }

        let dark: i32 = 1;
        let caption_col = rgb(22, 27, 35);
        let text_col = rgb(245, 245, 245);
        let _ = DwmSetWindowAttribute(hwnd, 20, &dark as *const _ as *const c_void, 4);
        let _ = DwmSetWindowAttribute(hwnd, 35, &caption_col as *const _ as *const c_void, 4);
        let _ = DwmSetWindowAttribute(hwnd, 36, &text_col as *const _ as *const c_void, 4);

        let dpi = {
            let d = GetDpiForWindow(hwnd);
            if d == 0 { 96 } else { d }
        };
        let scale = |px: i32| -> i32 { (px * (dpi as i32) + 48) / 96 };

        let mut rc = RECT {
            left: 0,
            top: 0,
            right: scale(454),
            bottom: scale(376),
        };
        AdjustWindowRectEx(&mut rc, WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU, 0, 0);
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

        let segoe = wide("Segoe UI");
        let font_regular = CreateFontW(
            -scale(14),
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
        let font_bold = CreateFontW(
            -scale(15),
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
        let fallback_font = GetStockObject(DEFAULT_GUI_FONT) as HFONT;
        let f_reg = if font_regular.is_null() {
            fallback_font
        } else {
            font_regular
        };
        let f_bld = if font_bold.is_null() {
            f_reg
        } else {
            font_bold
        };

        let updating = programs_dir.join("Wyvern Telemetry.lnk").is_file();
        let static_cls = wide("STATIC");
        let edit_cls = wide("EDIT");
        let btn_cls = wide("BUTTON");

        let header_text = wide(&format!("Wyvern Telemetry  v{}", ReleaseSemver::CURRENT));
        let lbl_title = CreateWindowExW(
            0,
            static_cls.as_ptr(),
            header_text.as_ptr(),
            WS_CHILD | WS_VISIBLE,
            scale(22),
            scale(18),
            scale(410),
            scale(24),
            hwnd,
            ptr::null_mut(),
            hinst,
            ptr::null(),
        );
        SendMessageW(lbl_title, WM_SETFONT, f_bld as usize, 1);

        let msg_str = if updating {
            "Update Wyvern Telemetry for this Windows account. Compatible saved tokens are retained."
        } else {
            "Install Wyvern Telemetry for this Windows account. Setup adds a Start menu shortcut. Sharing stays off until you confirm."
        };
        let msg_w = wide(msg_str);
        let lbl_message = CreateWindowExW(
            0,
            static_cls.as_ptr(),
            msg_w.as_ptr(),
            WS_CHILD | WS_VISIBLE,
            scale(22),
            scale(46),
            scale(410),
            scale(42),
            hwnd,
            ptr::null_mut(),
            hinst,
            ptr::null(),
        );
        SendMessageW(lbl_message, WM_SETFONT, f_reg as usize, 1);

        let privacy_crlf = EMBEDDED_PRIVACY_POLICY
            .replace("\r\n", "\n")
            .replace('\n', "\r\n");
        let privacy_w = wide(&privacy_crlf);
        let txt_privacy = CreateWindowExW(
            WS_EX_CLIENTEDGE,
            edit_cls.as_ptr(),
            privacy_w.as_ptr(),
            WS_CHILD
                | WS_VISIBLE
                | WS_VSCROLL
                | WS_TABSTOP
                | (ES_MULTILINE as u32)
                | (ES_READONLY as u32)
                | (ES_AUTOVSCROLL as u32),
            scale(22),
            scale(94),
            scale(410),
            scale(185),
            hwnd,
            ptr::null_mut(),
            hinst,
            ptr::null(),
        );
        SendMessageW(txt_privacy, WM_SETFONT, f_reg as usize, 1);

        let open_w = wide("Open after setup");
        let chk_open_after = CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            open_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_CHECKBOX as u32),
            scale(22),
            scale(288),
            scale(180),
            scale(24),
            hwnd,
            ID_OPEN_AFTER as *mut _,
            hinst,
            ptr::null(),
        );
        SendMessageW(chk_open_after, WM_SETFONT, f_reg as usize, 1);
        SendMessageW(chk_open_after, BM_SETCHECK, 1, 0);

        let next_w = wide(if updating { "Update" } else { "Install" });
        let btn_next = CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            next_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_DEFPUSHBUTTON as u32),
            scale(22),
            scale(326),
            scale(100),
            scale(30),
            hwnd,
            ID_NEXT as *mut _,
            hinst,
            ptr::null(),
        );
        SendMessageW(btn_next, WM_SETFONT, f_reg as usize, 1);

        let rem_w = wide("Uninstall");
        let show_remove = updating || releases_dir.is_dir();
        let btn_remove = CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            rem_w.as_ptr(),
            WS_CHILD | WS_TABSTOP | if show_remove { WS_VISIBLE } else { 0 },
            scale(130),
            scale(326),
            scale(100),
            scale(30),
            hwnd,
            ID_REMOVE as *mut _,
            hinst,
            ptr::null(),
        );
        SendMessageW(btn_remove, WM_SETFONT, f_reg as usize, 1);

        let cancel_w = wide("Cancel");
        let btn_cancel = CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            cancel_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            scale(238),
            scale(326),
            scale(100),
            scale(30),
            hwnd,
            ID_CANCEL as *mut _,
            hinst,
            ptr::null(),
        );
        SendMessageW(btn_cancel, WM_SETFONT, f_reg as usize, 1);

        let mut state = Box::new(SetupState {
            bg_brush,
            edit_brush,
            font_regular,
            font_bold,
            lbl_message,
            txt_privacy,
            chk_open_after,
            btn_next,
            btn_remove,
            btn_cancel,
            installing: false,
            installed_exe: None,
            open_after_checked: true,
            releases_dir,
            programs_dir,
            pending_result: None,
            pending_remove_result: None,
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&mut *state as *mut SetupState) as isize);

        ShowWindow(hwnd, SW_SHOW);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        if !state.font_regular.is_null() {
            DeleteObject(state.font_regular as *mut _);
        }
        if !state.font_bold.is_null() {
            DeleteObject(state.font_bold as *mut _);
        }
        DeleteObject(state.bg_brush as *mut _);
        DeleteObject(state.edit_brush as *mut _);
        ReleaseMutex(guard);
        CloseHandle(guard);
    }
    0
}

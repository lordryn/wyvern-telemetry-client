use chrono::{DateTime, SecondsFormat, TimeZone, Utc};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameFeedState {
    Checking,
    Offline,
    Waiting,
    Live,
    Error,
}

#[derive(Debug, Clone)]
pub struct StarCitizenProcessInfo {
    pub pid: u32,
    pub exe_path: Option<PathBuf>,
    pub started_utc: Option<DateTime<Utc>>,
}

#[cfg(windows)]
pub fn find_star_citizen_processes() -> Vec<StarCitizenProcessInfo> {
    use std::ptr;
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, QueryFullProcessImageNameW,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    fn filetime_to_utc(ft: FILETIME) -> Option<DateTime<Utc>> {
        let ticks = (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime);
        if ticks == 0 {
            return None;
        }
        // Windows FILETIME epoch is 1601-01-01T00:00:00Z (11644473600s before 1970-01-01)
        const EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000;
        let unix_100ns = ticks.checked_sub(EPOCH_DIFF_100NS)?;
        let secs = (unix_100ns / 10_000_000) as i64;
        let nanos = ((unix_100ns % 10_000_000) * 100) as u32;
        Utc.timestamp_opt(secs, nanos).single()
    }

    let mut matches = Vec::new();
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE || snap.is_null() {
        return matches;
    }

    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

    if unsafe { Process32FirstW(snap, &mut entry) } != 0 {
        loop {
            let end = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
            if name.eq_ignore_ascii_case("StarCitizen.exe") {
                let pid = entry.th32ProcessID;
                let mut exe_path = None;
                let mut started_utc = None;
                let hproc = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
                if !hproc.is_null() {
                    let mut buf = [0u16; 1024];
                    let mut len = buf.len() as u32;
                    if unsafe { QueryFullProcessImageNameW(hproc, 0, buf.as_mut_ptr(), &mut len) }
                        != 0
                    {
                        exe_path = Some(PathBuf::from(String::from_utf16_lossy(
                            &buf[..len as usize],
                        )));
                    }
                    let mut create_ft: FILETIME = unsafe { std::mem::zeroed() };
                    let mut exit_ft: FILETIME = unsafe { std::mem::zeroed() };
                    let mut kernel_ft: FILETIME = unsafe { std::mem::zeroed() };
                    let mut user_ft: FILETIME = unsafe { std::mem::zeroed() };
                    if unsafe {
                        GetProcessTimes(
                            hproc,
                            &mut create_ft,
                            &mut exit_ft,
                            &mut kernel_ft,
                            &mut user_ft,
                        )
                    } != 0
                    {
                        started_utc = filetime_to_utc(create_ft);
                    }
                    unsafe { CloseHandle(hproc) };
                }
                matches.push(StarCitizenProcessInfo {
                    pid,
                    exe_path,
                    started_utc,
                });
            }
            if unsafe { Process32NextW(snap, &mut entry) } == 0 {
                break;
            }
        }
    }
    unsafe { CloseHandle(snap) };
    let _ = ptr::null::<u8>();
    matches
}

pub fn read_game_feed_state() -> GameFeedState {
    if find_star_citizen_processes().is_empty() {
        GameFeedState::Offline
    } else {
        GameFeedState::Waiting
    }
}

/// Matches `Get-ShipLossLogPath` from `windows/ShipLoss.ps1`.
pub fn get_ship_loss_log_path() -> Option<PathBuf> {
    let games = find_star_citizen_processes();
    if games.len() != 1 {
        return None;
    }
    let game = &games[0];
    if let Some(ref exe) = game.exe_path {
        // e.g. ...\StarCitizen\LIVE\Bin64\StarCitizen.exe -> ...\StarCitizen\LIVE\Game.log
        let game_root = exe.parent()?.parent()?;
        return Some(game_root.join("Game.log"));
    }
    let started = game.started_utc?;
    let pf = std::env::var("ProgramW6432")
        .or_else(|_| std::env::var("ProgramFiles"))
        .ok()?;
    let root = Path::new(&pf)
        .join("Roberts Space Industries")
        .join("StarCitizen");
    let mut matching_logs = Vec::new();
    for branch in ["LIVE", "PTU", "EPTU", "HOTFIX"] {
        let candidate = root.join(branch).join("Game.log");
        if let Ok(meta) = std::fs::metadata(&candidate) {
            if let Ok(modified) = meta.modified() {
                let mod_utc: DateTime<Utc> = modified.into();
                if mod_utc >= started {
                    matching_logs.push(candidate);
                }
            }
        }
    }
    if matching_logs.len() == 1 {
        matching_logs.into_iter().next()
    } else {
        None
    }
}

/// Builds an environment map populated with `WYVERN_GAME_STARTED_AT` and `WYVERN_GAME_LOG`
/// identically to `GameFeedStatus.SetLogContext` and `Client-Token.ps1`.
pub fn build_game_log_env() -> HashMap<String, String> {
    let mut env_map: HashMap<String, String> = std::env::vars().collect();
    let games = find_star_citizen_processes();
    if games.len() == 1 {
        let game = &games[0];
        if let Some(started) = game.started_utc {
            env_map.insert(
                "WYVERN_GAME_STARTED_AT".to_string(),
                started.to_rfc3339_opts(SecondsFormat::AutoSi, true),
            );
        }
        if let Some(log_path) = get_ship_loss_log_path() {
            env_map.insert(
                "WYVERN_GAME_LOG".to_string(),
                log_path.to_string_lossy().to_string(),
            );
        }
    }
    env_map
}

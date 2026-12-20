use std::path::Path;

pub const APP_USER_MODEL_ID: &str = "Wyvern.Telemetry.Client";

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::ptr;
    use windows_sys::core::GUID;
    use windows_sys::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows_sys::Win32::UI::Shell::PropertiesSystem::{
        SHGetPropertyStoreFromParsingName, GPS_READWRITE, PROPERTYKEY,
    };
    use windows_sys::Win32::UI::Shell::{
        GetCurrentProcessExplicitAppUserModelID, SetCurrentProcessExplicitAppUserModelID,
    };

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn register_process() -> Result<(), String> {
        let wide = to_wide_null(APP_USER_MODEL_ID);
        let hr = unsafe { SetCurrentProcessExplicitAppUserModelID(wide.as_ptr()) };
        if hr < 0 {
            return Err(format!(
                "SetCurrentProcessExplicitAppUserModelID failed: 0x{:08x}",
                hr as u32
            ));
        }
        Ok(())
    }

    pub fn get_process_app_id() -> Result<String, String> {
        let mut pwstr: *mut u16 = ptr::null_mut();
        let hr = unsafe { GetCurrentProcessExplicitAppUserModelID(&mut pwstr) };
        if hr < 0 || pwstr.is_null() {
            return Err(format!(
                "GetCurrentProcessExplicitAppUserModelID failed: 0x{:08x}",
                hr as u32
            ));
        }
        let s = unsafe {
            let mut len = 0usize;
            while *pwstr.add(len) != 0 {
                len += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(pwstr, len))
        };
        unsafe { CoTaskMemFree(pwstr as *const _) };
        Ok(s)
    }

    // Raw COM vtable definitions for IShellLinkW, IPersistFile, and IPropertyStore
    #[repr(C)]
    struct IUnknownVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
    }

    #[repr(C)]
    struct IShellLinkWVtbl {
        base: IUnknownVtbl,
        get_path:
            unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut c_void, u32) -> i32,
        get_id_list: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32,
        set_id_list: unsafe extern "system" fn(*mut c_void, *const c_void) -> i32,
        get_description: unsafe extern "system" fn(*mut c_void, *mut u16, i32) -> i32,
        set_description: unsafe extern "system" fn(*mut c_void, *const u16) -> i32,
        get_working_directory: unsafe extern "system" fn(*mut c_void, *mut u16, i32) -> i32,
        set_working_directory: unsafe extern "system" fn(*mut c_void, *const u16) -> i32,
        get_arguments: unsafe extern "system" fn(*mut c_void, *mut u16, i32) -> i32,
        set_arguments: unsafe extern "system" fn(*mut c_void, *const u16) -> i32,
        get_hotkey: unsafe extern "system" fn(*mut c_void, *mut u16) -> i32,
        set_hotkey: unsafe extern "system" fn(*mut c_void, u16) -> i32,
        get_show_cmd: unsafe extern "system" fn(*mut c_void, *mut i32) -> i32,
        set_show_cmd: unsafe extern "system" fn(*mut c_void, i32) -> i32,
        get_icon_location:
            unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut i32) -> i32,
        set_icon_location: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32,
        set_relative_path: unsafe extern "system" fn(*mut c_void, *const u16, u32) -> i32,
        resolve: unsafe extern "system" fn(*mut c_void, *mut c_void, u32) -> i32,
        set_path: unsafe extern "system" fn(*mut c_void, *const u16) -> i32,
    }

    #[repr(C)]
    struct IPersistFileVtbl {
        base: IUnknownVtbl,
        get_class_id: unsafe extern "system" fn(*mut c_void, *mut GUID) -> i32,
        is_dirty: unsafe extern "system" fn(*mut c_void) -> i32,
        load: unsafe extern "system" fn(*mut c_void, *const u16, u32) -> i32,
        save: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32,
        save_completed: unsafe extern "system" fn(*mut c_void, *const u16) -> i32,
        get_cur_file: unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> i32,
    }

    #[repr(C)]
    struct PropVariantLpWstr {
        vt: u16,
        reserved1: u16,
        reserved2: u16,
        reserved3: u16,
        pwsz_val: *const u16,
        pad: u64,
    }

    #[repr(C)]
    struct IPropertyStoreVtbl {
        base: IUnknownVtbl,
        get_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
        get_at: unsafe extern "system" fn(*mut c_void, u32, *mut PROPERTYKEY) -> i32,
        get_value:
            unsafe extern "system" fn(*mut c_void, *const PROPERTYKEY, *mut PropVariantLpWstr) -> i32,
        set_value: unsafe extern "system" fn(
            *mut c_void,
            *const PROPERTYKEY,
            *const PropVariantLpWstr,
        ) -> i32,
        commit: unsafe extern "system" fn(*mut c_void) -> i32,
    }

    use std::ffi::c_void;

    const CLSID_SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
    const IID_ISHELL_LINK_W: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
    const IID_IPERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);
    const IID_IPROPERTY_STORE: GUID = GUID::from_u128(0x886d8eeb_8cf2_4446_8d02_cdba1dbdcf99);
    const PKEY_APP_USER_MODEL_ID: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
        pid: 5,
    };

    pub fn register_shortcut(shortcut_path: &Path) -> Result<(), String> {
        unsafe {
            let _ = CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32);
            let path_w = to_wide_null(&shortcut_path.to_string_lossy());
            let mut store: *mut c_void = ptr::null_mut();
            let hr = SHGetPropertyStoreFromParsingName(
                path_w.as_ptr(),
                ptr::null_mut(),
                GPS_READWRITE,
                &IID_IPROPERTY_STORE,
                &mut store,
            );
            if hr < 0 || store.is_null() {
                return Err(format!(
                    "SHGetPropertyStoreFromParsingName failed: 0x{:08x}",
                    hr as u32
                ));
            }
            let vtbl = &**(store as *mut *const IPropertyStoreVtbl);
            let id_w = to_wide_null(APP_USER_MODEL_ID);
            let pv = PropVariantLpWstr {
                vt: 31, // VT_LPWSTR
                reserved1: 0,
                reserved2: 0,
                reserved3: 0,
                pwsz_val: id_w.as_ptr(),
                pad: 0,
            };
            let hr_set = (vtbl.set_value)(store, &PKEY_APP_USER_MODEL_ID, &pv);
            let hr_commit = if hr_set >= 0 {
                (vtbl.commit)(store)
            } else {
                hr_set
            };
            (vtbl.base.release)(store);
            if hr_commit < 0 {
                return Err(format!(
                    "IPropertyStore::SetValue/Commit failed: 0x{:08x}",
                    hr_commit as u32
                ));
            }
            Ok(())
        }
    }

    pub fn create_shortcut(
        shortcut_path: &Path,
        target_exe: &Path,
        working_dir: &Path,
    ) -> Result<(), String> {
        unsafe {
            let _ = CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32);
            let mut shell_link: *mut c_void = ptr::null_mut();
            let hr = CoCreateInstance(
                &CLSID_SHELL_LINK,
                ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_ISHELL_LINK_W,
                &mut shell_link,
            );
            if hr < 0 || shell_link.is_null() {
                return Err(format!("CoCreateInstance(ShellLink) failed: 0x{:08x}", hr as u32));
            }
            let sl_vtbl = &**(shell_link as *mut *const IShellLinkWVtbl);
            let exe_w = to_wide_null(&target_exe.to_string_lossy());
            let dir_w = to_wide_null(&working_dir.to_string_lossy());

            let hr1 = (sl_vtbl.set_path)(shell_link, exe_w.as_ptr());
            let hr2 = (sl_vtbl.set_working_directory)(shell_link, dir_w.as_ptr());
            let hr3 = (sl_vtbl.set_icon_location)(shell_link, exe_w.as_ptr(), 0);
            if hr1 < 0 || hr2 < 0 || hr3 < 0 {
                (sl_vtbl.base.release)(shell_link);
                return Err("Failed to set shortcut properties.".to_string());
            }

            let mut persist_file: *mut c_void = ptr::null_mut();
            let hr_qi = (sl_vtbl.base.query_interface)(
                shell_link,
                &IID_IPERSIST_FILE,
                &mut persist_file,
            );
            if hr_qi < 0 || persist_file.is_null() {
                (sl_vtbl.base.release)(shell_link);
                return Err("QueryInterface(IPersistFile) failed.".to_string());
            }
            let pf_vtbl = &**(persist_file as *mut *const IPersistFileVtbl);
            let lnk_w = to_wide_null(&shortcut_path.to_string_lossy());
            let hr_save = (pf_vtbl.save)(persist_file, lnk_w.as_ptr(), 1);
            (pf_vtbl.base.release)(persist_file);
            (sl_vtbl.base.release)(shell_link);
            if hr_save < 0 {
                return Err(format!("IPersistFile::Save failed: 0x{:08x}", hr_save as u32));
            }
        }
        register_shortcut(shortcut_path)
    }

    pub fn read_shortcut_target(shortcut_path: &Path) -> Result<String, String> {
        unsafe {
            let _ = CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32);
            let mut shell_link: *mut c_void = ptr::null_mut();
            let hr = CoCreateInstance(
                &CLSID_SHELL_LINK,
                ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_ISHELL_LINK_W,
                &mut shell_link,
            );
            if hr < 0 || shell_link.is_null() {
                return Err("CoCreateInstance(ShellLink) failed.".to_string());
            }
            let sl_vtbl = &**(shell_link as *mut *const IShellLinkWVtbl);
            let mut persist_file: *mut c_void = ptr::null_mut();
            let hr_qi = (sl_vtbl.base.query_interface)(
                shell_link,
                &IID_IPERSIST_FILE,
                &mut persist_file,
            );
            if hr_qi < 0 || persist_file.is_null() {
                (sl_vtbl.base.release)(shell_link);
                return Err("QueryInterface(IPersistFile) failed.".to_string());
            }
            let pf_vtbl = &**(persist_file as *mut *const IPersistFileVtbl);
            let lnk_w = to_wide_null(&shortcut_path.to_string_lossy());
            let hr_load = (pf_vtbl.load)(persist_file, lnk_w.as_ptr(), 0);
            (pf_vtbl.base.release)(persist_file);
            if hr_load < 0 {
                (sl_vtbl.base.release)(shell_link);
                return Err("IPersistFile::Load failed.".to_string());
            }
            let mut buf = [0u16; 1024];
            let hr_get = (sl_vtbl.get_path)(
                shell_link,
                buf.as_mut_ptr(),
                buf.len() as i32,
                ptr::null_mut(),
                0,
            );
            (sl_vtbl.base.release)(shell_link);
            if hr_get < 0 {
                return Err("IShellLinkW::GetPath failed.".to_string());
            }
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Ok(String::from_utf16_lossy(&buf[..len]))
        }
    }
}

pub use win_impl::{
    create_shortcut, get_process_app_id, read_shortcut_target, register_process, register_shortcut,
};

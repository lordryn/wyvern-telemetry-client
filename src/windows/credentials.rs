use std::io;

pub const CREDENTIAL_TARGET: &str = "Wyvern.Telemetry.ClientToken";
const CREDENTIAL_USER: &str = "Wyvern";
const SETTINGS_SUBKEY: &str = r"Software\Wyvern\Telemetry";
const PASSPHRASE_VALUE_NAME: &str = "GameTelemetryPassphrase";

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::ptr;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NOT_FOUND, GetLastError, LocalFree};
    use windows_sys::Win32::Security::Credentials::{
        CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
        CRED_TYPE_GENERIC,
    };
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_BINARY,
        REG_OPTION_NON_VOLATILE,
    };

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn write_client_token(token: &str) -> io::Result<()> {
        let mut target_w = to_wide_null(CREDENTIAL_TARGET);
        let mut user_w = to_wide_null(CREDENTIAL_USER);
        let mut blob_utf16: Vec<u16> = token.encode_utf16().collect();
        let blob_byte_len = (blob_utf16.len() * 2) as u32;

        let cred = CREDENTIALW {
            Flags: 0,
            Type: CRED_TYPE_GENERIC,
            TargetName: target_w.as_mut_ptr(),
            Comment: ptr::null_mut(),
            LastWritten: unsafe { std::mem::zeroed() },
            CredentialBlobSize: blob_byte_len,
            CredentialBlob: if blob_utf16.is_empty() {
                ptr::null_mut()
            } else {
                blob_utf16.as_mut_ptr() as *mut u8
            },
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: ptr::null_mut(),
            TargetAlias: ptr::null_mut(),
            UserName: user_w.as_mut_ptr(),
        };

        let ok = unsafe { CredWriteW(&cred, 0) };
        for w in &mut blob_utf16 {
            *w = 0;
        }
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn read_client_token() -> io::Result<Option<String>> {
        let target_w = to_wide_null(CREDENTIAL_TARGET);
        let mut pcred: *mut CREDENTIALW = ptr::null_mut();
        let ok = unsafe { CredReadW(target_w.as_ptr(), CRED_TYPE_GENERIC, 0, &mut pcred) };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            if err == ERROR_NOT_FOUND {
                return Ok(None);
            }
            return Err(io::Error::from_raw_os_error(err as i32));
        }
        let result = unsafe {
            let cred = &*pcred;
            if cred.CredentialBlob.is_null() || cred.CredentialBlobSize == 0 {
                String::new()
            } else {
                let u16_len = (cred.CredentialBlobSize as usize) / 2;
                let slice =
                    std::slice::from_raw_parts(cred.CredentialBlob as *const u16, u16_len);
                String::from_utf16_lossy(slice)
            }
        };
        unsafe { CredFree(pcred as *const _) };
        Ok(Some(result))
    }

    pub fn forget_client_token() -> io::Result<()> {
        let target_w = to_wide_null(CREDENTIAL_TARGET);
        let ok = unsafe { CredDeleteW(target_w.as_ptr(), CRED_TYPE_GENERIC, 0) };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            if err != ERROR_NOT_FOUND {
                return Err(io::Error::from_raw_os_error(err as i32));
            }
        }
        Ok(())
    }

    pub fn dpapi_protect_current_user(plaintext: &[u8]) -> io::Result<Vec<u8>> {
        let mut in_copy = plaintext.to_vec();
        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: in_copy.len() as u32,
            pbData: if in_copy.is_empty() {
                ptr::null_mut()
            } else {
                in_copy.as_mut_ptr()
            },
        };
        let mut out_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };
        let ok = unsafe {
            CryptProtectData(
                &in_blob,
                ptr::null(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        for b in &mut in_copy {
            *b = 0;
        }
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let encrypted = unsafe {
            std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize).to_vec()
        };
        unsafe { LocalFree(out_blob.pbData as *mut _) };
        Ok(encrypted)
    }

    pub fn dpapi_unprotect_current_user(ciphertext: &[u8]) -> io::Result<Vec<u8>> {
        let mut in_copy = ciphertext.to_vec();
        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: in_copy.len() as u32,
            pbData: if in_copy.is_empty() {
                ptr::null_mut()
            } else {
                in_copy.as_mut_ptr()
            },
        };
        let mut out_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };
        let ok = unsafe {
            CryptUnprotectData(
                &in_blob,
                ptr::null_mut(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let decrypted = unsafe {
            let slice = std::slice::from_raw_parts_mut(out_blob.pbData, out_blob.cbData as usize);
            let copy = slice.to_vec();
            for b in slice {
                *b = 0;
            }
            copy
        };
        unsafe { LocalFree(out_blob.pbData as *mut _) };
        Ok(decrypted)
    }

    pub fn read_game_passphrase() -> io::Result<String> {
        let subkey_w = to_wide_null(SETTINGS_SUBKEY);
        let value_w = to_wide_null(PASSPHRASE_VALUE_NAME);
        let mut hkey: HKEY = ptr::null_mut();
        let status =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(String::new());
        }
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }

        let mut reg_type: u32 = 0;
        let mut data_len: u32 = 0;
        let q1 = unsafe {
            RegQueryValueExW(
                hkey,
                value_w.as_ptr(),
                ptr::null(),
                &mut reg_type,
                ptr::null_mut(),
                &mut data_len,
            )
        };
        if q1 == ERROR_FILE_NOT_FOUND {
            unsafe { RegCloseKey(hkey) };
            return Ok(String::new());
        }
        if q1 != 0 || reg_type != REG_BINARY || data_len == 0 {
            unsafe { RegCloseKey(hkey) };
            if q1 != 0 {
                return Err(io::Error::from_raw_os_error(q1 as i32));
            }
            return Ok(String::new());
        }

        let mut encrypted = vec![0u8; data_len as usize];
        let q2 = unsafe {
            RegQueryValueExW(
                hkey,
                value_w.as_ptr(),
                ptr::null(),
                &mut reg_type,
                encrypted.as_mut_ptr(),
                &mut data_len,
            )
        };
        unsafe { RegCloseKey(hkey) };
        if q2 != 0 {
            return Err(io::Error::from_raw_os_error(q2 as i32));
        }
        encrypted.truncate(data_len as usize);

        let mut plain = dpapi_unprotect_current_user(&encrypted)?;
        let text = String::from_utf8_lossy(&plain).to_string();
        for b in &mut plain {
            *b = 0;
        }
        Ok(text)
    }

    pub fn save_game_passphrase(value: &str) -> io::Result<()> {
        let subkey_w = to_wide_null(SETTINGS_SUBKEY);
        let value_w = to_wide_null(PASSPHRASE_VALUE_NAME);
        if value.is_empty() {
            let mut hkey: HKEY = ptr::null_mut();
            let status = unsafe {
                RegOpenKeyExW(HKEY_CURRENT_USER, subkey_w.as_ptr(), 0, KEY_WRITE, &mut hkey)
            };
            if status == ERROR_FILE_NOT_FOUND {
                return Ok(());
            }
            if status != 0 {
                return Err(io::Error::from_raw_os_error(status as i32));
            }
            let del = unsafe { RegDeleteValueW(hkey, value_w.as_ptr()) };
            unsafe { RegCloseKey(hkey) };
            if del != 0 && del != ERROR_FILE_NOT_FOUND {
                return Err(io::Error::from_raw_os_error(del as i32));
            }
            return Ok(());
        }

        let encrypted = dpapi_protect_current_user(value.as_bytes())?;
        let mut hkey: HKEY = ptr::null_mut();
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey_w.as_ptr(),
                0,
                ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                ptr::null(),
                &mut hkey,
                ptr::null_mut(),
            )
        };
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let set_status = unsafe {
            RegSetValueExW(
                hkey,
                value_w.as_ptr(),
                0,
                REG_BINARY,
                encrypted.as_ptr(),
                encrypted.len() as u32,
            )
        };
        unsafe { RegCloseKey(hkey) };
        if set_status != 0 {
            return Err(io::Error::from_raw_os_error(set_status as i32));
        }
        Ok(())
    }
}

pub use win_impl::{
    dpapi_protect_current_user, dpapi_unprotect_current_user, forget_client_token,
    read_client_token, read_game_passphrase, save_game_passphrase, write_client_token,
};

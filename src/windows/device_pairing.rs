use crate::windows::credentials::dpapi_protect_current_user;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::time::Duration;
use uuid::Uuid;

pub const APPROVED_ORIGIN_SHA256: &str =
    "f9d5f960efde1a9e3e9bab36f687205700b22d63445c11e10f57c366b5d074c8";
pub const DEVICE_KEY_NAME: &str = "Wyvern.Telemetry.Device.v1";
const P256_SPKI_DER_PREFIX_B64: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingProof {
    pub code: String,
    #[serde(rename = "publicKey")]
    pub public_key: String,
    pub signature: String,
}

#[derive(Debug, Deserialize)]
struct ClaimResponse {
    #[serde(rename = "requestId")]
    request_id: String,
    pickup: String,
    fingerprint: String,
}

#[cfg(windows)]
pub fn new_wyvern_pairing_proof(
    setup_code: &str,
    member_origin: Option<&str>,
    self_test: bool,
) -> Result<PairingProof, String> {
    use std::ptr;
    use windows_sys::Win32::Security::Cryptography::{
        NCryptCreatePersistedKey, NCryptDeleteKey, NCryptExportKey, NCryptFinalizeKey,
        NCryptFreeObject, NCryptGetProperty, NCryptOpenKey, NCryptOpenStorageProvider,
        NCryptSetProperty, NCryptSignHash, BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALGORITHM,
        MS_PLATFORM_CRYPTO_PROVIDER, NCRYPT_ALLOW_SIGNING_FLAG, NCRYPT_EXPORT_POLICY_PROPERTY,
        NCRYPT_KEY_USAGE_PROPERTY, NCRYPT_SILENT_FLAG,
    };

    let code_re = Regex::new(r"\A[A-Za-z0-9_-]{32}\z").unwrap();
    if !code_re.is_match(setup_code) {
        return Err("Invalid setup code format.".to_string());
    }

    let origin = if self_test {
        "https://self-test.invalid".to_string()
    } else {
        let orig = member_origin.unwrap_or("");
        let digest = hex::encode(Sha256::digest(orig.as_bytes()));
        if !digest.eq_ignore_ascii_case(APPROVED_ORIGIN_SHA256) {
            return Err("Unapproved pairing origin.".to_string());
        }
        orig.to_string()
    };

    let to_wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };

    let key_name = if self_test {
        format!("Wyvern.Test.{}", Uuid::new_v4())
    } else {
        DEVICE_KEY_NAME.to_string()
    };
    let key_name_w = to_wide(&key_name);

    let mut provider: usize = 0;
    let hr_prov =
        unsafe { NCryptOpenStorageProvider(&mut provider, MS_PLATFORM_CRYPTO_PROVIDER, 0) };
    if hr_prov < 0 || provider == 0 {
        return Err(format!(
            "Microsoft Platform Crypto Provider unavailable (0x{:08x}).",
            hr_prov as u32
        ));
    }

    let mut key: usize = 0;
    let result = (|| -> Result<PairingProof, String> {
        let hr_open = unsafe { NCryptOpenKey(provider, &mut key, key_name_w.as_ptr(), 0, 0) };
        if hr_open >= 0 {
            if self_test {
                return Err("Temporary key name already exists.".to_string());
            }
        } else {
            let hr_create = unsafe {
                NCryptCreatePersistedKey(
                    provider,
                    &mut key,
                    BCRYPT_ECDSA_P256_ALGORITHM,
                    key_name_w.as_ptr(),
                    0,
                    0,
                )
            };
            if hr_create < 0 {
                return Err(format!(
                    "Could not create Platform Crypto device key (0x{:08x}).",
                    hr_create as u32
                ));
            }
            let export_policy: u32 = 0; // None (non-exportable)
            let usage: u32 = NCRYPT_ALLOW_SIGNING_FLAG;
            let hr_ep = unsafe {
                NCryptSetProperty(
                    key,
                    NCRYPT_EXPORT_POLICY_PROPERTY,
                    &export_policy as *const u32 as *const u8,
                    4,
                    0,
                )
            };
            let hr_ku = unsafe {
                NCryptSetProperty(
                    key,
                    NCRYPT_KEY_USAGE_PROPERTY,
                    &usage as *const u32 as *const u8,
                    4,
                    0,
                )
            };
            let hr_fin = unsafe { NCryptFinalizeKey(key, 0) };
            if hr_ep < 0 || hr_ku < 0 || hr_fin < 0 {
                return Err("Could not finalize non-exportable P-256 device key.".to_string());
            }
        }

        let mut actual_export_policy: u32 = u32::MAX;
        let mut cb_res: u32 = 0;
        let hr_get_ep = unsafe {
            NCryptGetProperty(
                key,
                NCRYPT_EXPORT_POLICY_PROPERTY,
                &mut actual_export_policy as *mut u32 as *mut u8,
                4,
                &mut cb_res,
                0,
            )
        };
        if hr_get_ep < 0 || actual_export_policy != 0 {
            return Err("The device key must be non-exportable.".to_string());
        }

        let mut blob_len: u32 = 0;
        let hr_exp1 = unsafe {
            NCryptExportKey(
                key,
                0,
                BCRYPT_ECCPUBLIC_BLOB,
                ptr::null(),
                ptr::null_mut(),
                0,
                &mut blob_len,
                0,
            )
        };
        if hr_exp1 < 0 || blob_len != 72 {
            return Err("Expected a P-256 ECDSA public key.".to_string());
        }
        let mut blob = vec![0u8; 72];
        let hr_exp2 = unsafe {
            NCryptExportKey(
                key,
                0,
                BCRYPT_ECCPUBLIC_BLOB,
                ptr::null(),
                blob.as_mut_ptr(),
                72,
                &mut blob_len,
                0,
            )
        };
        if hr_exp2 < 0
            || &blob[0..4] != b"ECS1"
            || u32::from_le_bytes([blob[4], blob[5], blob[6], blob[7]]) != 32
        {
            return Err("Expected a P-256 ECDSA public key.".to_string());
        }

        let prefix = STANDARD.decode(P256_SPKI_DER_PREFIX_B64).unwrap();
        let mut spki = Vec::with_capacity(prefix.len() + 64);
        spki.extend_from_slice(&prefix);
        spki.extend_from_slice(&blob[8..72]);
        let public_key = URL_SAFE_NO_PAD.encode(&spki);

        let message = format!(
            "wyvern-device-claim-v1\n{}\n{}\n{}",
            origin, setup_code, public_key
        );
        let digest = Sha256::digest(message.as_bytes());

        let mut sig_len: u32 = 0;
        let hr_sig1 = unsafe {
            NCryptSignHash(
                key,
                ptr::null(),
                digest.as_ptr(),
                digest.len() as u32,
                ptr::null_mut(),
                0,
                &mut sig_len,
                NCRYPT_SILENT_FLAG,
            )
        };
        if hr_sig1 < 0 || sig_len == 0 {
            return Err("Could not sign device pairing proof.".to_string());
        }
        let mut sig = vec![0u8; sig_len as usize];
        let hr_sig2 = unsafe {
            NCryptSignHash(
                key,
                ptr::null(),
                digest.as_ptr(),
                digest.len() as u32,
                sig.as_mut_ptr(),
                sig_len,
                &mut sig_len,
                NCRYPT_SILENT_FLAG,
            )
        };
        if hr_sig2 < 0 {
            return Err("Could not sign device pairing proof.".to_string());
        }
        sig.truncate(sig_len as usize);

        Ok(PairingProof {
            code: setup_code.to_string(),
            public_key,
            signature: URL_SAFE_NO_PAD.encode(&sig),
        })
    })();

    if key != 0 {
        if self_test {
            unsafe {
                let _ = NCryptDeleteKey(key, 0);
            }
        } else {
            unsafe {
                let _ = NCryptFreeObject(key);
            }
        }
    }
    if provider != 0 {
        unsafe {
            let _ = NCryptFreeObject(provider);
        }
    }
    result
}

pub async fn pair_device(member_origin: &str, setup_code: &str) -> Result<String, String> {
    let claim = new_wyvern_pairing_proof(setup_code, Some(member_origin), false)?;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;

    let mut resp = client
        .post(format!("{member_origin}/devices/claim"))
        .header("content-type", "application/json")
        .body(serde_json::to_string(&claim).map_err(|e| e.to_string())?)
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if resp.status() != reqwest::StatusCode::CREATED {
        return Err("Pairing request was rejected or enrollment is unavailable.".to_string());
    }

    let mut raw = Vec::new();
    while let Some(b) = resp.chunk().await.map_err(|e| e.to_string())? {
        if raw.len() + b.len() > 8192 {
            return Err("Invalid claim response.".to_string());
        }
        raw.extend_from_slice(&b);
    }
    let json_text = String::from_utf8(raw).map_err(|_| "Invalid claim response.".to_string())?;
    let bounded_re =
        Regex::new(r#"^\s*\{(?:\s*"\w+"\s*:\s*"[A-Za-z0-9_-]+"\s*,?){3}\}\s*$"#).unwrap();
    if !bounded_re.is_match(&json_text) {
        return Err("Invalid claim response.".to_string());
    }
    let parsed: ClaimResponse =
        serde_json::from_str(&json_text).map_err(|_| "Invalid claim response.".to_string())?;
    let pickup_re = Regex::new(r"\A[A-Za-z0-9_-]{43}\z").unwrap();
    let request_uuid = Uuid::parse_str(&parsed.request_id)
        .map_err(|_| "Invalid pairing receipt.".to_string())?;
    if !pickup_re.is_match(&parsed.pickup) {
        return Err("Invalid pairing receipt.".to_string());
    }

    let pub_bytes = URL_SAFE_NO_PAD
        .decode(&claim.public_key)
        .map_err(|_| "Invalid public key.".to_string())?;
    let fingerprint = hex::encode(Sha256::digest(&pub_bytes));
    if parsed.fingerprint != fingerprint {
        return Err("The service acknowledged a different key.".to_string());
    }

    let local_app_data = std::env::var("LOCALAPPDATA")
        .map_err(|_| "LOCALAPPDATA environment variable is missing.".to_string())?;
    let dir = PathBuf::from(local_app_data).join("Wyvern").join("Telemetry");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let protected =
        dpapi_protect_current_user(json_text.as_bytes()).map_err(|e| e.to_string())?;
    let file = dir.join(format!("pending-{request_uuid}.bin"));
    std::fs::write(&file, protected).map_err(|e| e.to_string())?;

    Ok(format!(
        "PC awaiting approval. Compare this fingerprint on My Telemetry: {fingerprint}"
    ))
}

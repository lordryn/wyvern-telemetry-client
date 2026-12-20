use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use ed25519_dalek::pkcs8::DecodePublicKey;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use url::Url;

pub const PINNED_KEY: &str = "MCowBQYDK2VwAyEAMCt6vj0yCZu7rahVivpjJHcdOky7gH7t1UsXjk1nK78=";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedRoutes {
    pub upload: String,
    pub website: Option<String>,
}

fn origin_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\Ahttps://(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]{2,63}\z")
            .expect("valid origin regex")
    })
}

pub fn valid_origin(value: &str) -> bool {
    if value.len() > 261 || !origin_regex().is_match(value) {
        return false;
    }
    match Url::parse(value) {
        Ok(parsed) => {
            parsed.path() == "/"
                && parsed.query().is_none()
                && parsed.fragment().is_none()
                && parsed.port().is_none()
                && parsed.username().is_empty()
                && parsed.password().is_none()
                && parsed.origin().ascii_serialization() == value
        }
        Err(_) => false,
    }
}

fn decode_canonical_b64url(s: &str) -> Option<Vec<u8>> {
    let decoded = URL_SAFE_NO_PAD.decode(s).ok()?;
    if URL_SAFE_NO_PAD.encode(&decoded) == s {
        Some(decoded)
    } else {
        None
    }
}

fn parse_spki_key(public_key_b64: &str) -> Option<VerifyingKey> {
    let der = STANDARD.decode(public_key_b64).ok()?;
    VerifyingKey::from_public_key_der(&der).ok()
}

pub fn verified_routes(token: &str, public_key: Option<&str>) -> Option<VerifiedRoutes> {
    if token.is_empty() || token.len() > 1024 {
        return None;
    }
    let mut parts: Vec<&str> = token.split('.').collect();
    if parts.len() < 4 {
        return None;
    }
    let version = parts.remove(0);
    let sig = parts.pop()?;
    let secret = parts.pop()?;

    if !((version == "wvn2" && parts.len() == 1) || (version == "wvn3" && parts.len() == 2)) {
        return None;
    }
    if sig.len() != 86 || secret.len() != 43 {
        return None;
    }
    let sig_bytes = decode_canonical_b64url(sig)?;
    let _secret_bytes = decode_canonical_b64url(secret)?;
    if sig_bytes.len() != 64 {
        return None;
    }

    let mut origins = Vec::with_capacity(parts.len());
    for part in &parts {
        if part.is_empty() || part.len() > 348 {
            return None;
        }
        let raw = decode_canonical_b64url(part)?;
        let origin = String::from_utf8(raw).ok()?;
        origins.push(origin);
    }

    let key = parse_spki_key(public_key.unwrap_or(PINNED_KEY))?;
    let mut body_parts = Vec::with_capacity(parts.len() + 2);
    body_parts.push(version);
    body_parts.extend_from_slice(&parts);
    body_parts.push(secret);
    let body = body_parts.join(".");

    let signature = Signature::from_slice(&sig_bytes).ok()?;
    key.verify(body.as_bytes(), &signature).ok()?;

    if !origins.iter().all(|o| valid_origin(o)) {
        return None;
    }

    let website = if origins.len() > 1 {
        Some(origins.remove(1))
    } else {
        None
    };
    let upload = origins.remove(0);
    Some(VerifiedRoutes { upload, website })
}

/// A development checkout may have a separate signed routing file while the
/// issuer is still returning opaque credentials. It never contains a credential.
pub fn verified_legacy_routes(record: &str, public_key: Option<&str>) -> Option<VerifiedRoutes> {
    if record.is_empty() || record.len() > 1024 {
        return None;
    }
    let mut parts: Vec<&str> = record.split('.').collect();
    if parts.len() != 4 || parts[0] != "wvn-route-v1" {
        return None;
    }
    let sig = parts.pop()?;
    let sig_bytes = decode_canonical_b64url(sig)?;
    if sig_bytes.len() != 64 {
        return None;
    }

    let key = parse_spki_key(public_key.unwrap_or(PINNED_KEY))?;
    let body = parts.join(".");
    let signature = Signature::from_slice(&sig_bytes).ok()?;
    key.verify(body.as_bytes(), &signature).ok()?;

    let upload = String::from_utf8(decode_canonical_b64url(parts[1])?).ok()?;
    let website = String::from_utf8(decode_canonical_b64url(parts[2])?).ok()?;
    if valid_origin(&upload) && valid_origin(&website) {
        Some(VerifiedRoutes {
            upload,
            website: Some(website),
        })
    } else {
        None
    }
}

/// CLI entrypoint behavior matching `node protocol/client-token.cjs [--legacy-profile]`.
/// Only verified origins can reach stdout; exits with code 25 on rejection.
pub fn verify_cli_stdin(raw_input: &str, legacy_profile: bool) -> Result<String, i32> {
    let trimmed = raw_input
        .strip_suffix("\r\n")
        .or_else(|| raw_input.strip_suffix('\n'))
        .unwrap_or(raw_input);
    let routes = if legacy_profile {
        verified_legacy_routes(trimmed, None)
    } else {
        verified_routes(trimmed, None)
    };
    match routes {
        Some(r) => serde_json::to_string(&r)
            .map(|s| format!("{s}\n"))
            .map_err(|_| 25),
        None => Err(25),
    }
}

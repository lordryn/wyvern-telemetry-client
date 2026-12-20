use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use ed25519_dalek::pkcs8::EncodePublicKey;
use ed25519_dalek::{Signer, SigningKey};
use rand::rngs::OsRng;
use rand::RngCore;
use std::io::Write;
use std::process::{Command, Stdio};
use wyvern_telemetry::protocol::client_token::{
    verified_legacy_routes, verified_routes, VerifiedRoutes,
};

fn generate_keypair() -> (SigningKey, String) {
    let mut secret = [0u8; 32];
    OsRng.fill_bytes(&mut secret);
    let signing = SigningKey::from_bytes(&secret);
    let der = signing
        .verifying_key()
        .to_public_key_der()
        .expect("encode spki");
    let b64 = STANDARD.encode(der.as_bytes());
    (signing, b64)
}

fn random_secret_b64url(len: usize) -> String {
    let mut bytes = vec![0u8; len];
    OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(&bytes)
}

fn issue_token(signing: &SigningKey, host: &str, version: &str) -> String {
    let body = format!(
        "{}.{}.{}",
        version,
        URL_SAFE_NO_PAD.encode(host.as_bytes()),
        random_secret_b64url(32)
    );
    let sig = signing.sign(body.as_bytes());
    format!("{}.{}", body, URL_SAFE_NO_PAD.encode(sig.to_bytes()))
}

#[test]
fn only_separately_signed_https_website_can_supply_personal_link() {
    let (signing, key) = generate_keypair();
    let origin = "https://feed.example.test";
    let member = "https://account.example.test";

    let signed_wvn3 = |site: &str| -> String {
        let body = format!(
            "wvn3.{}.{}.{}",
            URL_SAFE_NO_PAD.encode(origin.as_bytes()),
            URL_SAFE_NO_PAD.encode(site.as_bytes()),
            random_secret_b64url(32)
        );
        let sig = signing.sign(body.as_bytes());
        format!("{}.{}", body, URL_SAFE_NO_PAD.encode(sig.to_bytes()))
    };

    let token = signed_wvn3(member);
    assert_eq!(
        verified_routes(&token, Some(&key)),
        Some(VerifiedRoutes {
            upload: origin.to_string(),
            website: Some(member.to_string()),
        })
    );
    let tampered = token.replace(
        &URL_SAFE_NO_PAD.encode(member.as_bytes()),
        &URL_SAFE_NO_PAD.encode(origin.as_bytes()),
    );
    assert_eq!(verified_routes(&tampered, Some(&key)), None);

    for bad_site in [
        format!("{member}/redirect"),
        format!("{member}?token=x"),
        "http://account.example.test".to_string(),
        "https://user@account.example.test".to_string(),
        String::new(),
    ] {
        assert_eq!(verified_routes(&signed_wvn3(&bad_site), Some(&key)), None);
    }

    assert_eq!(
        verified_routes(&issue_token(&signing, origin, "wvn2"), Some(&key)),
        Some(VerifiedRoutes {
            upload: origin.to_string(),
            website: None,
        })
    );
}

#[test]
fn token_binds_server_version_and_credential_to_one_trusted_signature() {
    let (signing, key) = generate_keypair();
    let origin = "https://feed.example.test";
    let token = issue_token(&signing, origin, "wvn2");

    assert_eq!(
        verified_routes(&token, Some(&key)).map(|r| r.upload),
        Some(origin.to_string())
    );
    assert_eq!(verified_routes(&token, None), None);

    let replacements = [
        "wvn3".to_string(),
        URL_SAFE_NO_PAD.encode(b"https://other.example.test"),
        random_secret_b64url(32),
        random_secret_b64url(64),
    ];
    for (idx, val) in replacements.iter().enumerate() {
        let mut parts: Vec<String> = token.split('.').map(|s| s.to_string()).collect();
        parts[idx] = val.clone();
        assert_eq!(verified_routes(&parts.join("."), Some(&key)), None);
    }

    for invalid in [
        issue_token(&signing, origin, "wvn3"),
        format!("{token}x"),
        String::new(),
        format!("{token}\n"),
        "a".repeat(1025),
    ] {
        assert_eq!(verified_routes(&invalid, Some(&key)), None);
    }
}

#[test]
fn only_canonical_https_origins_are_accepted_even_when_signed() {
    let (signing, key) = generate_keypair();
    let origin = "https://feed.example.test";
    let bad_hosts = [
        "http://feed.example.test".to_string(),
        "https://localhost".to_string(),
        "https://127.0.0.1".to_string(),
        "https://user@feed.example.test".to_string(),
        format!("{origin}/path"),
        format!("{origin}?x"),
        format!("{origin}#fragment"),
        format!("{origin}:443"),
        format!("{origin}:444"),
        format!("{origin}/"),
        "https://-host.example.test".to_string(),
    ];
    for host in bad_hosts {
        assert_eq!(
            verified_routes(&issue_token(&signing, &host, "wvn2"), Some(&key)),
            None,
            "expected rejection for {host}"
        );
    }
}

#[test]
fn compatibility_profile_is_signed_separately_from_client_credentials() {
    let (signing, key) = generate_keypair();
    let origin = "https://feed.example.test";
    let website = "https://member.example.test";
    let body = format!(
        "wvn-route-v1.{}.{}",
        URL_SAFE_NO_PAD.encode(origin.as_bytes()),
        URL_SAFE_NO_PAD.encode(website.as_bytes())
    );
    let sig = signing.sign(body.as_bytes());
    let profile = format!("{}.{}", body, URL_SAFE_NO_PAD.encode(sig.to_bytes()));

    assert_eq!(
        verified_legacy_routes(&profile, Some(&key)),
        Some(VerifiedRoutes {
            upload: origin.to_string(),
            website: Some(website.to_string()),
        })
    );
    assert_eq!(verified_legacy_routes(&profile, None), None);
    let swapped = profile.replace(
        &URL_SAFE_NO_PAD.encode(origin.as_bytes()),
        &URL_SAFE_NO_PAD.encode(website.as_bytes()),
    );
    assert_eq!(verified_legacy_routes(&swapped, Some(&key)), None);
    assert_eq!(
        verified_legacy_routes(&issue_token(&signing, origin, "wvn2"), Some(&key)),
        None
    );
    assert_eq!(verified_routes(&profile, Some(&key)), None);
}

#[test]
fn production_cli_verifier_and_sender_reject_untrusted_and_legacy_tokens_before_any_connection() {
    let (signing, key) = generate_keypair();
    let untrusted = issue_token(&signing, "https://feed.example.test", "wvn2");
    let cli = env!("CARGO_BIN_EXE_wyvern-cli");

    // 1. verify-token ignores caller keys and prints nothing on rejection
    let mut child = Command::new(cli)
        .args(["verify-token", &key])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(format!("{untrusted}\r\n").as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(25));
    assert!(out.stdout.is_empty() && out.stderr.is_empty());

    // 2. token -Action Connect -DesktopParentId rejects untrusted (25) and legacy unrouted (26) without leaking token
    let legacy_prefix = ["wvn", "client", ""].join("_");
    let legacy_token = format!("{}{}", legacy_prefix, random_secret_b64url(32));
    let missing_profile = std::env::temp_dir().join("wyvern-nonexistent-legacy-route.signed");

    for (value, expected_code) in [(untrusted, 25), (legacy_token, 26)] {
        let mut proc = Command::new(cli)
            .args([
                "token",
                "-Action",
                "Connect",
                "-DesktopParentId",
                "1",
                "--legacy-profile-path",
                &missing_profile.to_string_lossy(),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        proc.stdin
            .as_mut()
            .unwrap()
            .write_all(format!("{value}\r\n").as_bytes())
            .unwrap();
        let res = proc.wait_with_output().unwrap();
        assert_eq!(res.status.code(), Some(expected_code));
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&res.stdout),
            String::from_utf8_lossy(&res.stderr)
        );
        assert!(!combined.contains(&value));
    }
}

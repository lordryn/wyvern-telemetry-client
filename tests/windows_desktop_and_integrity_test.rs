#![cfg(windows)]

use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs;
use uuid::Uuid;
use wyvern_telemetry::windows::cockpit_display::{
    build_field_rows, merge_accepted_payload, personal_page,
};
use wyvern_telemetry::windows::integrity::verify_legacy_manifest;
use wyvern_telemetry::windows::taskbar::{get_process_app_id, register_process, APP_USER_MODEL_ID};
use wyvern_telemetry::windows::updates::{download_url, latest_from_json, ReleaseSemver};

#[test]
fn windows_release_integrity_refuses_changed_missing_or_unexpected_files() {
    let dir = std::env::temp_dir().join(format!("wyvern-rust-integrity-{}", Uuid::new_v4()));
    let pkg_root = dir.join("release");
    let names = [
        "runtime/node.exe",
        "windows/Client-Token.ps1",
        "windows/ShipLoss.ps1",
        "preview/game.mjs",
        "protocol/cockpit.cjs",
        "protocol/client-token.cjs",
        "node_modules/example/index.js",
        "package.json",
        "package-lock.json",
        "Wyvern Telemetry.exe.config",
    ];

    for name in names {
        let file = pkg_root.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, name.as_bytes()).unwrap();
    }
    let manifest_text = names
        .iter()
        .map(|name| format!("{}|{name}", hex::encode(Sha256::digest(name.as_bytes()))))
        .collect::<Vec<_>>()
        .join("\n");

    assert!(verify_legacy_manifest(&pkg_root, &manifest_text).is_ok());

    let module = pkg_root.join("node_modules/example/index.js");
    fs::write(&module, b"modified fixture").unwrap();
    assert!(verify_legacy_manifest(&pkg_root, &manifest_text)
        .unwrap_err()
        .contains("has changed"));

    fs::remove_file(&module).unwrap();
    assert!(verify_legacy_manifest(&pkg_root, &manifest_text)
        .unwrap_err()
        .contains("missing"));

    fs::write(&module, b"node_modules/example/index.js").unwrap();
    fs::write(pkg_root.join("preview/unexpected.js"), b"unexpected").unwrap();
    assert!(verify_legacy_manifest(&pkg_root, &manifest_text)
        .unwrap_err()
        .contains("Unexpected release file"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn taskbar_identity_personal_page_release_updates_and_accepted_delta_fields() {
    // 1. Taskbar AppUserModelID
    register_process().unwrap();
    assert_eq!(get_process_app_id().unwrap(), APP_USER_MODEL_ID);

    // 2. PersonalPage strict origin parsing
    assert_eq!(
        personal_page("Website https://account.example.test").as_deref(),
        Some("https://account.example.test/personal")
    );
    assert_eq!(
        personal_page("Website https://account.example.test/?token=fixture"),
        None
    );

    // 3. ReleaseUpdates feed selection
    let mk_rel = |tag: &str, draft: bool, state: &str, url: Option<String>| {
        let dl = url.unwrap_or_else(|| {
            format!("https://github.com/eggmastadev/wyvern-telemetry-client/releases/download/{tag}/Wyvern-Telemetry-Setup.exe")
        });
        json!({
            "tag_name": tag,
            "draft": draft,
            "assets": [{
                "name": "Wyvern-Telemetry-Setup.exe",
                "state": state,
                "browser_download_url": dl
            }]
        })
    };
    let releases = json!([
        mk_rel("v1.0.0", true, "uploaded", None),
        mk_rel("v2.0.0", false, "uploaded", Some("https://example.test/untrusted.exe".to_string())),
        mk_rel("v3.0.0", false, "new", None),
        mk_rel("v0.2.10", false, "uploaded", None),
        mk_rel("v0.2.9", false, "uploaded", None),
        mk_rel("v1.2.3.4", false, "uploaded", None),
        mk_rel("v2.0.0?bad", false, "uploaded", None),
    ]);
    let selected = latest_from_json(&releases.to_string()).unwrap();
    assert_eq!(
        selected,
        ReleaseSemver {
            major: 0,
            minor: 2,
            patch: 10
        }
    );
    assert_eq!(
        download_url(selected),
        "https://github.com/eggmastadev/wyvern-telemetry-client/releases/download/v0.2.10/Wyvern-Telemetry-Setup.exe"
    );
    assert!(latest_from_json("[]").is_err());

    // 4. CockpitDisplay delta merge & Fields rows
    let mut last_reading = None;
    let _ = merge_accepted_payload(
        &mut last_reading,
        r#"{"schema_version":2,"sequence":1,"source_state":"available","location_label":"Area","player_health_pct":98,"coupled_active":true,"shield_faces_pct":[50,100]}"#,
        None,
        0,
        None,
        0,
    )
    .unwrap();

    let view2 = merge_accepted_payload(
        &mut last_reading,
        r#"{"sequence":2,"location_label":null,"coupled_active":false,"shield_faces_pct":[0,50]}"#,
        None,
        1,
        Some("ANVL_Arrow"),
        1,
    )
    .unwrap();
    let rows2 = build_field_rows(Some(&view2));
    let labels2: Vec<&str> = rows2.iter().map(|r| r.label.as_str()).collect();
    let values2: Vec<&str> = rows2.iter().map(|r| r.value.as_str()).collect();

    assert!(!labels2.contains(&"Location"));
    assert!(!labels2.contains(&"Sequence"));
    assert!(!values2.contains(&"Unavailable"));
    assert!(labels2.contains(&"Player-owned ships destroyed"));
    assert!(labels2.contains(&"Destroyed ship class"));
    assert!(labels2.contains(&"Credited kills"));
    assert!(values2.contains(&"98%"));
    assert!(values2.contains(&"No"));
    assert!(values2.iter().any(|v| v.contains("Front 0%")));

    let view3 = merge_accepted_payload(
        &mut last_reading,
        r#"{"sequence":3,"player_health_pct":0}"#,
        None,
        0,
        None,
        0,
    )
    .unwrap();
    let rows3 = build_field_rows(Some(&view3));
    let labels3: Vec<&str> = rows3.iter().map(|r| r.label.as_str()).collect();
    let values3: Vec<&str> = rows3.iter().map(|r| r.value.as_str()).collect();
    assert!(!labels3.contains(&"Player-owned ships destroyed"));
    assert!(!labels3.contains(&"Credited kills"));
    assert!(values3.contains(&"0%"));
}

#[test]
fn setup_installer_verifies_shortcut_idempotent_reinstall_tamper_repair_and_clean_removal() {
    use std::io::Write;
    use wyvern_telemetry::windows::setup::{install_from_zip_bytes, remove_installed_files};
    use wyvern_telemetry::windows::taskbar::read_shortcut_target;
    use zip::write::SimpleFileOptions;

    let mut zip_buf = std::io::Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut zip_buf);
        let opts = SimpleFileOptions::default();
        zw.start_file("Wyvern Telemetry.exe", opts).unwrap();
        zw.write_all(b"synthetic-exe-payload").unwrap();
        zw.start_file("wyvern-cli.exe", opts).unwrap();
        zw.write_all(b"synthetic-cli-payload").unwrap();
        zw.start_file("docs/PRIVACY.md", opts).unwrap();
        zw.write_all(b"# Privacy policy").unwrap();
        zw.finish().unwrap();
    }
    let zip_bytes = zip_buf.into_inner();

    let root = std::env::temp_dir().join(format!("wyvern-rust-setup-test-{}", Uuid::new_v4()));
    let releases = root.join(r"Telemetry\Releases");
    let programs = root.join("Programs");

    let app = install_from_zip_bytes(&zip_bytes, &releases, &programs).unwrap();
    let shortcut = programs.join("Wyvern Telemetry.lnk");
    assert!(shortcut.is_file());
    assert_eq!(
        read_shortcut_target(&shortcut).unwrap().to_ascii_lowercase(),
        app.to_string_lossy().to_ascii_lowercase()
    );

    // Idempotent reinstall reuses unchanged release directory
    let app2 = install_from_zip_bytes(&zip_bytes, &releases, &programs).unwrap();
    assert_eq!(app2, app);

    // Tampered file triggers isolated -repair- folder
    let dest_dir = app.parent().unwrap();
    fs::write(dest_dir.join("docs/PRIVACY.md"), b"tampered").unwrap();
    let repaired = install_from_zip_bytes(&zip_bytes, &releases, &programs).unwrap();
    assert_ne!(repaired, app);
    assert!(repaired
        .parent()
        .unwrap()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .contains("-repair-"));

    // Unrelated directory is preserved during uninstall
    let unrelated = releases.join("unrelated");
    fs::create_dir_all(&unrelated).unwrap();
    remove_installed_files(&releases, &programs).unwrap();
    assert!(!app.exists());
    assert!(!repaired.exists());
    assert!(!shortcut.exists());
    assert!(unrelated.exists());

    let _ = fs::remove_dir_all(&root);
}


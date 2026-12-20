use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use wyvern_telemetry::protocol::snapshot::{parse_receipt, parse_snapshot, MAX_SAFE_INTEGER};

fn fixture(name: &str) -> Vec<u8> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    fs::read(root.join("fixtures").join(format!("{name}-v1.json"))).expect("read fixture")
}

#[test]
fn reads_synthetic_snapshots_and_validates_matching_receipt() {
    let sample = fixture("snapshot");
    let receipt = fixture("receipt");
    assert_eq!(parse_snapshot(&sample).unwrap().player_health_pct, Some(74.0));
    assert_eq!(
        parse_snapshot(&fixture("unavailable")).unwrap().ship_state,
        None
    );
    assert_eq!(
        parse_receipt(&receipt, 7, 42).unwrap().received_at,
        "2026-12-01T18:45:10Z"
    );
}

#[test]
fn rejects_values_outside_v1_snapshot_contract() {
    let sample = fixture("snapshot");
    let base: Value = serde_json::from_slice(&sample).unwrap();

    let patches = [
        json!({ "user_id": 1 }),
        json!({ "role": "command" }),
        json!({ "player_health_pct": 101 }),
        json!({ "ship_shield_pct": "62" }),
        json!({ "ship_state": "docked" }),
        json!({ "source_state": "unavailable" }),
        json!({ "sequence": 0 }),
        json!({ "sequence": (MAX_SAFE_INTEGER as u64) + 1 }),
        json!({ "schema_version": 2 }),
    ];

    for patch in patches {
        let mut merged = base.as_object().unwrap().clone();
        for (k, v) in patch.as_object().unwrap() {
            merged.insert(k.clone(), v.clone());
        }
        let encoded = serde_json::to_vec(&Value::Object(merged)).unwrap();
        assert!(
            parse_snapshot(&encoded).is_err(),
            "expected error for patch {patch}"
        );
    }

    let dup = String::from_utf8(sample.clone())
        .unwrap()
        .replace("\"sequence\":42", "\"sequence\":1,\"sequence\":42");
    assert!(parse_snapshot(dup.as_bytes()).is_err());
    assert!(parse_snapshot(&vec![0u8; 8193]).is_err());
    assert!(parse_snapshot(&[0xff]).is_err());
}

#[test]
fn rejects_mismatched_acknowledgments_and_invalid_receipt_dates() {
    let receipt = fixture("receipt");
    assert!(parse_receipt(&receipt, 7, 43).is_err());
    assert!(parse_receipt(&receipt, 8, 42).is_err());
    let impossible = String::from_utf8(receipt)
        .unwrap()
        .replace("12-01", "02-30");
    assert!(parse_receipt(impossible.as_bytes(), 7, 42).is_err());
}

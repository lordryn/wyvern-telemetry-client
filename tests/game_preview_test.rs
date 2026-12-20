use chrono::DateTime;
use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};
use wyvern_telemetry::preview::frame::preview_frame;
use wyvern_telemetry::preview::location_log::{quantum_destination_from_log, travel_from_log};
use wyvern_telemetry::preview::snapshot::{
    encode_cockpit_snapshot, escape_pipe_json, track_quantum, QuantumTrackerState,
};

fn msg(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let mut body = Vec::new();
    for p in parts {
        body.extend_from_slice(p);
    }
    assert!(body.len() < 128);
    let mut out = Vec::with_capacity(2 + body.len());
    out.push(tag * 8 + 2);
    out.push(body.len() as u8);
    out.extend_from_slice(&body);
    out
}

#[test]
fn refuses_missing_or_malformed_passphrases_before_streaming() {
    let cli = env!("CARGO_BIN_EXE_wyvern-cli");
    let cases: &[(&[&str], &str)] = &[
        (&["game", "--stream-cockpit"], ""),
        (&["game", "--passphrase-stdin", "--stream-cockpit"], "\n"),
        (
            &["game", "--passphrase-stdin", "--stream-cockpit"],
            " invalid-example\n",
        ),
    ];
    for (args, input) in cases {
        let mut child = Command::new(cli)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(24));
        assert!(out.stdout.is_empty());
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("passphrase"));
        assert!(!stderr.contains("invalid-example"));
    }
}

#[test]
fn proto3_zeroes_are_readings_when_their_containing_record_exists() {
    let bytes = hex::decode("32090a070a05150000c8421a0b120942071a051d00000000").unwrap();
    let frame = preview_frame(&bytes, false).unwrap();
    let shared: Value =
        serde_json::from_slice(&encode_cockpit_snapshot(&frame, 1).unwrap()).unwrap();
    assert_eq!(shared["player_health_pct"], json!(0.0));
    for key in [
        "ship_speed_raw",
        "hydrogen_fuel_pct",
        "quantum_fuel_raw",
        "heading_raw",
        "vertical_speed_raw",
        "radar_altitude_raw",
    ] {
        assert_eq!(shared[key], json!(0.0), "expected 0 for {key}");
    }
    assert!(shared["altitude_raw"].is_null());
    assert!(shared["boost_reserve_pct"].is_null());

    let absent = preview_frame(&[], false).unwrap();
    assert!(absent["health_current"].is_null());
    assert!(absent["ship_speed_raw"].is_null());
    assert!(absent["hydrogen_fuel_pct"].is_null());
}

#[test]
fn reads_sdk_loading_state_and_actor_presence_for_local_casualty_detection() {
    let game = hex::decode("4a0e08021a0a53435f44656661756c74").unwrap();
    let loading = preview_frame(&game, false).unwrap();
    assert_eq!(loading["game_state"], json!("loading"));
    assert_eq!(loading["game_mode"], json!("SC_Default"));
    assert_eq!(loading["actor_present"], json!(false));

    let mut with_actor = game;
    with_actor.extend_from_slice(&hex::decode("3200").unwrap());
    assert_eq!(
        preview_frame(&with_actor, false).unwrap()["actor_present"],
        json!(true)
    );
}

#[test]
fn prefers_sdk_display_name_and_retains_class_id_for_log_matching_and_upload_fallback() {
    for name in ["RSI Perseus", "Vaisseau étoilé"] {
        let m1 = msg(1, &[name.as_bytes()]);
        let m2 = msg(2, &[b"RSI_Perseus"]);
        let m_state = msg(2, &[&m1, &m2]);
        let wire = msg(3, &[&m_state]);
        let frame = preview_frame(&wire, false).unwrap();
        assert_eq!(frame["ship_model"], json!(name));
        assert_eq!(frame["ship_class"], json!("RSI_Perseus"));
        let shared: Value =
            serde_json::from_slice(&encode_cockpit_snapshot(&frame, 1).unwrap()).unwrap();
        let expected = if name == "RSI Perseus" {
            name
        } else {
            "RSI_Perseus"
        };
        assert_eq!(shared["ship_model"], json!(expected));
    }
}

#[test]
fn ignores_game_food_water_and_oxygen_gauges() {
    let wire =
        hex::decode("321c0a1a1205150000c8421a05150000c842220a0d00004842150000c842").unwrap();
    let frame = preview_frame(&wire, false).unwrap();
    let reading: Value =
        serde_json::from_slice(&encode_cockpit_snapshot(&frame, 1).unwrap()).unwrap();
    for key in ["food_pct", "hydration_pct", "oxygen_pct"] {
        assert!(!frame.contains_key(key));
        assert!(!reading.as_object().unwrap().contains_key(key));
    }
    assert!(reading["player_health_pct"].is_null());
}

#[test]
fn reads_health_and_preserves_low_raw_shield_value_without_inferring_units() {
    let wire = hex::decode("320e0a0c0a0a0d00009642150000c8421a09120752050d0000003f").unwrap();
    let frame = preview_frame(&wire, false).unwrap();
    assert_eq!(frame["health_current"], json!(75.0));
    assert_eq!(frame["health_maximum"], json!(100.0));
    assert_eq!(frame["player_health_pct"], json!(75.0));
    assert_eq!(frame["shield_level_record_present"], json!(true));
    assert_eq!(frame["shield_level_raw"], json!(0.5));
    assert_eq!(frame["flight_state_present"], json!(false));
    assert!(frame["landed_flag"].is_null());
}

#[test]
fn absent_values_remain_unknown_and_truncated_throws() {
    let missing = preview_frame(&hex::decode("32090a070a050d00000000").unwrap(), false).unwrap();
    assert_eq!(missing["health_current"], json!(0.0));
    assert!(missing["health_maximum"].is_null());
    assert!(missing["player_health_pct"].is_null());
    assert_eq!(
        preview_frame(&hex::decode("22030a0178").unwrap(), false).unwrap(),
        preview_frame(&[], false).unwrap()
    );
    assert_eq!(
        preview_frame(&hex::decode("1a08120642040a020800").unwrap(), false).unwrap()["landed_flag"],
        json!(false)
    );
    assert!(preview_frame(&hex::decode("320e0a").unwrap(), false).is_err());
}

#[test]
fn flight_boost_shield_hull_and_instrument_wire_semantics() {
    // Omitted landed flag in flight record vs missing record
    let present = preview_frame(&hex::decode("1a06120442020a00").unwrap(), false).unwrap();
    assert_eq!(present["flight_state_present"], json!(true));
    assert_eq!(present["landed_flag"], json!(false));
    assert_eq!(
        preview_frame(&[], false).unwrap()["flight_state_present"],
        json!(false)
    );

    // Omitted 5.0 landed and boost flags when parent records exist
    let marked = preview_frame(
        &hex::decode("1a151213420d0a0210011a072a051d0000803f62020802").unwrap(),
        false,
    )
    .unwrap();
    assert_eq!(marked["landed_flag"], json!(false));
    assert_eq!(marked["boost_engaged"], json!(false));
    let missing_parents =
        preview_frame(&hex::decode("1a06120462020802").unwrap(), false).unwrap();
    assert!(missing_parents["landed_flag"].is_null());
    assert!(missing_parents["boost_engaged"].is_null());

    // Shield power bits & shield level zero
    let pwr = preview_frame(&hex::decode("1a0612044a024001").unwrap(), false).unwrap();
    assert_eq!(pwr["shield_generators_powered"], json!(true));
    assert!(pwr["shield_emitters_powered"].is_null());
    assert!(pwr["shield_level_raw"].is_null());
    assert_eq!(
        preview_frame(&hex::decode("1a0412025200").unwrap(), false).unwrap()["shield_level_raw"],
        json!(0.0)
    );

    // Vehicle health raw scale
    for (wire, expected) in [("00000000", 0.0), ("0000003f", 0.5), ("0000a042", 80.0)] {
        let f = preview_frame(&hex::decode(format!("1a0712055d{wire}")).unwrap(), false).unwrap();
        assert_eq!(f["vehicle_health_raw"], json!(expected));
    }

    // Movement states & f32::MAX radar altitude
    for (wire, exp) in [
        ("01", json!("on_foot")),
        ("02", json!("eva")),
        ("03", json!("seated")),
        ("00", Value::Null),
        ("04", Value::Null),
    ] {
        let f = preview_frame(&hex::decode(format!("3204120208{wire}")).unwrap(), false).unwrap();
        assert_eq!(f["movement_state"], exp);
    }
    assert_eq!(
        preview_frame(&hex::decode("1a0b120942071a053d00000000").unwrap(), false).unwrap()
            ["radar_altitude_raw"],
        json!(0.0)
    );
    assert_eq!(
        preview_frame(&hex::decode("1a0b120942071a053d0000c841").unwrap(), false).unwrap()
            ["radar_altitude_raw"],
        json!(25.0)
    );
    assert!(
        preview_frame(&hex::decode("1a0b120942071a053dffff7f7f").unwrap(), false).unwrap()
            ["radar_altitude_raw"]
            .is_null()
    );

    // Hydrogen, quantum fuel, speed, heading, signed vertical speed, boost, G-meter, coupled
    assert_eq!(
        preview_frame(&hex::decode("1a0b120942071a05150000003f").unwrap(), false).unwrap()
            ["hydrogen_fuel_pct"],
        json!(50.0)
    );
    assert!(
        preview_frame(&hex::decode("1a0b120942071a051500004842").unwrap(), false).unwrap()
            ["hydrogen_fuel_pct"]
            .is_null()
    );
    assert_eq!(
        preview_frame(&hex::decode("1a0b120942071a051d0000403f").unwrap(), false).unwrap()
            ["quantum_fuel_raw"],
        json!(0.75)
    );
    assert_eq!(
        preview_frame(&hex::decode("1a0b120942071a0545000020c1").unwrap(), false).unwrap()
            ["vertical_speed_raw"],
        json!(-10.0)
    );
    assert_eq!(
        preview_frame(&hex::decode("1a0d120b42091a0722050d0000c03f").unwrap(), false).unwrap()
            ["g_load_raw"],
        json!(1.5)
    );
    let coupled_only =
        preview_frame(&hex::decode("1a0a1208420612040a020801").unwrap(), false).unwrap();
    assert_eq!(coupled_only["coupled_enabled"], json!(true));
    assert!(coupled_only["coupled_active"].is_null());
}

#[test]
fn reads_crew_events_warnings_shield_faces_travel_and_diagnostics_together() {
    let actor_msg = msg(6, &[&msg(2, &[&hex::decode("10031a03454e472803").unwrap()])]);
    let events_msg = msg(5, &[&msg(1, &[&hex::decode("0806").unwrap()])]);
    let v_state = msg(
        2,
        &[
            &msg(2, &[b"Test"]),
            &msg(3, &[b"Maker"]),
            &msg(7, &[&hex::decode("0803").unwrap()]),
            &msg(
                8,
                &[
                    &msg(1, &[&hex::decode("10031801").unwrap()]),
                    &msg(3, &[&hex::decode("350000c842").unwrap()]),
                ],
            ),
            &msg(10, &[&msg(2, &[&hex::decode("000000000000803f").unwrap()])]),
            &msg(12, &[&hex::decode("0802").unwrap()]),
            &msg(13, &[&hex::decode("0804150000003f").unwrap()]),
        ],
    );
    let vehicle_msg = msg(3, &[&v_state]);
    let game_msg = msg(
        9,
        &[&msg(
            5,
            &[
                &hex::decode("0d00007042").unwrap(),
                &msg(7, &[&hex::decode("0d00002042").unwrap()]),
                &msg(8, &[&hex::decode("0d0000f041").unwrap()]),
            ],
        )],
    );
    let mut combined = Vec::new();
    for part in [actor_msg, events_msg, vehicle_msg, game_msg] {
        combined.extend_from_slice(&part);
    }

    let frame = preview_frame(&combined, false).unwrap();
    assert_eq!(frame["crew_role"], json!("crew"));
    assert_eq!(frame["seat"], json!("ENG"));
    assert_eq!(frame["operator_mode"], json!("combat"));
    assert_eq!(frame["ship_model"], json!("Test"));
    assert_eq!(frame["manufacturer"], json!("Maker"));
    assert_eq!(frame["master_mode"], json!("scm"));
    assert_eq!(frame["landing_gear"], json!("deployed"));
    assert_eq!(frame["vtol"], json!("retracted"));
    assert_eq!(frame["altitude_raw"], json!(100.0));
    assert_eq!(frame["shield_faces_raw"], json!([0.0, 1.0]));
    assert_eq!(frame["annunciators"], json!({ "power": "minor_flashing" }));
    assert_eq!(frame["actor_events"], json!(["downed"]));
    assert_eq!(frame["quantum_travel"]["state"], json!("traveling"));
    assert_eq!(frame["quantum_travel"]["spool_raw"], json!(0.5));
    assert_eq!(frame["server_fps"], json!(30.0));
}

#[test]
fn location_hierarchy_mining_base_hash_escape_pipe_json_and_shard_labels() {
    let extended =
        hex::decode("321e121c321a0a031201410a030a01490a051203487562120512034c61771801").unwrap();
    let frame = preview_frame(&extended, false).unwrap();
    assert_eq!(frame["location_names"], json!(["A", "Hub"]));
    let mut shared_map: serde_json::Map<String, Value> =
        serde_json::from_slice(&encode_cockpit_snapshot(&frame, 1).unwrap()).unwrap();
    assert_eq!(shared_map["location_path"], json!("A \u{203a} Hub"));
    assert_eq!(shared_map["location_jurisdiction"], json!("Law"));
    assert_eq!(shared_map["location_armistice"], json!(true));
    assert!(!shared_map.contains_key("location_names"));

    shared_map.insert(
        "location_jurisdiction".to_string(),
        json!("Port Étoile"),
    );
    let escaped = escape_pipe_json(&serde_json::to_string(&shared_map).unwrap());
    assert!(escaped.is_ascii());
    let reparsed: Value = serde_json::from_str(&escaped).unwrap();
    assert_eq!(reparsed["location_jurisdiction"], json!("Port Étoile"));

    // Mining base containing '#'
    let name = "Mining Base #5U5-TLC";
    let p_stanton = msg(1, &[&msg(2, &[b"Stanton"])]);
    let p_base = msg(1, &[&msg(2, &[name.as_bytes()])]);
    let actor = msg(6, &[&msg(2, &[&msg(6, &[&p_stanton, &p_base])])]);
    let jump = msg(
        3,
        &[&msg(
            2,
            &[&msg(
                13,
                &[&[8u8, 4u8], &msg(4, &[&msg(2, &[name.as_bytes()])])],
            )],
        )],
    );
    let mut wire = actor;
    wire.extend_from_slice(&jump);
    let mut m_frame = preview_frame(&wire, false).unwrap();
    assert_eq!(
        m_frame["location_path"],
        json!(format!("Stanton › {name}"))
    );
    let qt = track_quantum(&QuantumTrackerState::default(), &m_frame, 0.0);
    qt.reading.as_ref().unwrap().apply_to(&mut m_frame);
    let m_shared: Value =
        serde_json::from_slice(&encode_cockpit_snapshot(&m_frame, 1).unwrap()).unwrap();
    assert_eq!(m_shared["quantum_destination"], json!(name));

    // Quantum log fallback
    let ts = DateTime::parse_from_rfc3339("2026-12-18T22:33:38.640Z")
        .unwrap()
        .timestamp_millis();
    let mk_line = |target: &str| {
        format!("<2026-12-18T22:33:38.640Z> [Notice] <Player Selected Quantum Target - Local> [ItemNavigation][CL][1] | NOT AUTH | TestShip_42[42]|CSCItemNavigation::OnPlayerSelectedQuantumTarget|Player has selected point {target} as their destination, routing locally ")
    };
    let known = travel_from_log(&[mk_line("RR_HUR_L1")], ts - 10_000, Some("TestShip"), ts);
    assert_eq!(
        quantum_destination_from_log(known.as_ref(), Some((ts + 1000) as f64), None),
        Some("HUR-L1 Green Glade Station".to_string())
    );
    assert_eq!(
        quantum_destination_from_log(known.as_ref(), Some((ts + 40_000) as f64), None),
        None
    );
    let numeric = travel_from_log(&[mk_line("901754228571")], ts - 10_000, Some("TestShip"), ts);
    assert_eq!(
        quantum_destination_from_log(numeric.as_ref(), Some(ts as f64), None),
        Some("901754228571".to_string())
    );
    assert_eq!(
        quantum_destination_from_log(numeric.as_ref(), Some(ts as f64), Some("other_point")),
        None
    );

    // SDK GameDebugInfo shard labels
    let mk_debug = |id: &str, sname: &str| {
        let d = msg(
            9,
            &[&msg(
                5,
                &[&msg(10, &[id.as_bytes()]), &msg(11, &[sname.as_bytes()])],
            )],
        );
        preview_frame(&d, false).unwrap()
    };
    let valid_shard: Value = serde_json::from_slice(
        &encode_cockpit_snapshot(&mk_debug("abc-123", "pub_use1b_13165446_380"), 1).unwrap(),
    )
    .unwrap();
    assert_eq!(valid_shard["shard_id"], json!("abc-123"));
    assert_eq!(valid_shard["shard_name"], json!("pub_use1b_13165446_380"));

    let bad_shard: Value = serde_json::from_slice(
        &encode_cockpit_snapshot(&mk_debug("a\nb", "<invalid>"), 1).unwrap(),
    )
    .unwrap();
    assert!(bad_shard["shard_id"].is_null());
    assert!(bad_shard["shard_name"].is_null());
}

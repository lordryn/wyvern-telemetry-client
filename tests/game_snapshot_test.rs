use serde_json::{json, Map, Value};
use std::time::Duration;
use wyvern_telemetry::preview::snapshot::{
    actor_signal, encode_cockpit_snapshot, encode_game_snapshot, queue_casualty_frame,
    track_quantum, CasualtyState, CockpitCadence, QuantumTrackerState,
};
use wyvern_telemetry::protocol::cockpit::{parse_cockpit, short_location, PlaceRef};

fn base_frame() -> Map<String, Value> {
    json!({
        "source_state": "available",
        "movement_state": "seated",
        "flight_state_present": true,
        "landed_flag": true,
        "player_health_pct": 0.0,
        "shield_generators_powered": true,
        "location_names": ["Private"]
    })
    .as_object()
    .unwrap()
    .clone()
}

fn patched(base: &Map<String, Value>, patch: Value) -> Map<String, Value> {
    let mut m = base.clone();
    for (k, v) in patch.as_object().unwrap() {
        m.insert(k.clone(), v.clone());
    }
    m
}

#[test]
fn game_snapshot_and_cockpit_consent_schema_validation() {
    let f = base_frame();
    let s0: Value = serde_json::from_slice(&encode_game_snapshot(&f, 4).unwrap()).unwrap();
    assert_eq!(
        s0,
        json!({
            "schema_version": 1,
            "sequence": 4,
            "source_state": "available",
            "player_health_pct": 0.0,
            "ship_shield_pct": null,
            "ship_state": "landed"
        })
    );
    let s_null: Value = serde_json::from_slice(
        &encode_game_snapshot(&patched(&f, json!({"landed_flag": null})), 4).unwrap(),
    )
    .unwrap();
    assert!(s_null["ship_state"].is_null());

    let s_flight: Value = serde_json::from_slice(
        &encode_game_snapshot(&patched(&f, json!({"landed_flag": false})), 4).unwrap(),
    )
    .unwrap();
    assert_eq!(s_flight["ship_state"], json!("in_flight"));

    let s_sh: Value = serde_json::from_slice(
        &encode_game_snapshot(&patched(&f, json!({"shield_level_raw": 0.625})), 4).unwrap(),
    )
    .unwrap();
    assert_eq!(s_sh["ship_shield_pct"], json!(62.5));
    assert!(encode_game_snapshot(&f, 0).is_err());

    // Cockpit consent schema discards private fields
    let c_data: Map<String, Value> = serde_json::from_slice(
        &encode_cockpit_snapshot(
            &patched(
                &f,
                json!({
                    "ship_speed_raw": 0.0,
                    "crew_role": "pilot",
                    "seat": "private",
                    "annunciators": {"shields": "off"},
                    "ship_model": "Test ship",
                    "shield_faces_raw": [0.0, 0.625, null, 1.0]
                }),
            ),
            1,
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(c_data["schema_version"], json!(2));
    assert_eq!(c_data["warning_shields"], json!("off"));
    assert_eq!(c_data["shield_faces_pct"], json!([0.0, 62.5, null, 100.0]));
    assert!(!c_data.contains_key("location_names"));
    assert!(!c_data.contains_key("seat"));

    // Backwards-compatible v2 client without optional shield_faces_pct or location_label
    let mut legacy_v2 = c_data.clone();
    legacy_v2.remove("shield_faces_pct");
    legacy_v2.remove("location_label");
    assert!(parse_cockpit(&serde_json::to_vec(&legacy_v2).unwrap()).is_ok());

    // Recognized shortLocation
    let station = short_location(&[
        PlaceRef {
            id: None,
            display_name: Some("Pyro System".to_string()),
        },
        PlaceRef {
            id: Some("rr_p2_l4".to_string()),
            display_name: None,
        },
        PlaceRef {
            id: None,
            display_name: Some("Hangar 7".to_string()),
        },
    ]);
    assert_eq!(station.as_deref(), Some("Checkmate, Pyro"));
    assert_eq!(
        short_location(&[PlaceRef {
            id: Some("ship_instance_12345".to_string()),
            display_name: None
        }]),
        None
    );
}

#[tokio::test]
async fn actor_signals_cadence_wakeup_and_600ms_missing_actor_death_detection() {
    let mk_ev = |events: &[&str]| -> Map<String, Value> {
        json!({ "actor_events": events, "movement_state": "on_foot" })
            .as_object()
            .unwrap()
            .clone()
    };
    let down = actor_signal(None, &mk_ev(&["downed"]), 100.0, |_| {}, false);
    assert_eq!(down.as_ref().unwrap().state, "downed");
    let dead = actor_signal(down.as_ref(), &mk_ev(&["dead"]), 5100.0, |_| {}, false);
    assert_eq!(dead.as_ref().unwrap().state, "dead");
    assert_eq!(
        actor_signal(dead.as_ref(), &mk_ev(&["downed"]), 5150.0, |_| {}, false)
            .unwrap()
            .state,
        "dead"
    );
    assert!(actor_signal(dead.as_ref(), &mk_ev(&["respawn"]), 5200.0, |_| {}, false).is_none());

    // Cadence wakes immediately before the 5000ms interval
    let cadence = CockpitCadence::new(5000);
    assert!(cadence.next().await.is_none());
    let wait_task = {
        let c = cadence.clone();
        tokio::spawn(async move { c.next().await })
    };
    tokio::time::sleep(Duration::from_millis(20)).await;
    let burst_frame = json!({
        "source_state": "available",
        "movement_state": "seated",
        "actor_events": ["downed", "downed", "dead", "respawn"]
    })
    .as_object()
    .unwrap()
    .clone();
    assert!(actor_signal(
        None,
        &burst_frame,
        100.0,
        |state| {
            let mut f = burst_frame.clone();
            f.insert(
                "actor_status".to_string(),
                state.map(|s| json!(s)).unwrap_or(Value::Null),
            );
            cadence.enqueue_frame(f);
        },
        false
    )
    .is_none());

    let first = tokio::time::timeout(Duration::from_millis(500), wait_task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(first["actor_status"], json!("downed"));
    assert_eq!(cadence.next().await.unwrap()["actor_status"], json!("dead"));
    assert!(cadence.next().await.unwrap()["actor_status"].is_null());

    // Respawn closes unresolved down even when death event was missed
    for initial_events in [vec![], vec!["downed"], vec!["dead"]] {
        let mut sent: Vec<Value> = Vec::new();
        let mut enq = |f: Map<String, Value>| sent.push(f["actor_status"].clone());
        let dead_f = json!({
            "source_state": "available",
            "player_health_pct": 0.0,
            "actor_events": initial_events
        })
        .as_object()
        .unwrap()
        .clone();
        let healthy_f = json!({
            "source_state": "available",
            "player_health_pct": 100.0,
            "actor_events": ["respawn"]
        })
        .as_object()
        .unwrap()
        .clone();
        let c1 = queue_casualty_frame(&CasualtyState::default(), &dead_f, 100.0, &mut enq);
        let c2 = queue_casualty_frame(&c1, &healthy_f, 90_000.0, &mut enq);
        assert!(c2.signal.is_none());
        assert_eq!(sent.last(), Some(&Value::Null));
        assert!(sent.contains(&json!("dead")));
    }

    // 600ms missing actor in same game mode reports death before respawn
    let active = json!({
        "source_state": "available",
        "game_state": "in_game",
        "game_mode": "SC_Default",
        "actor_present": true,
        "player_health_pct": 0.0
    })
    .as_object()
    .unwrap()
    .clone();
    let missing_actor = patched(&active, json!({"actor_present": false, "player_health_pct": null}));
    let mut emitted: Vec<Map<String, Value>> = Vec::new();

    let injured = queue_casualty_frame(&CasualtyState::default(), &active, 100.0, &mut emitted);
    let gap = queue_casualty_frame(&injured, &missing_actor, 250.0, &mut emitted);
    let returned = queue_casualty_frame(&gap, &active, 600.0, &mut emitted);
    assert!(returned.actor_missing_at.is_none());
    let started = queue_casualty_frame(&returned, &missing_actor, 700.0, &mut emitted);
    let still_missing = queue_casualty_frame(&started, &missing_actor, 1299.0, &mut emitted);
    assert_eq!(emitted.len(), 1);
    let confirmed_dead = queue_casualty_frame(&still_missing, &missing_actor, 1300.0, &mut emitted);
    assert_eq!(confirmed_dead.signal.as_ref().unwrap().state, "dead");
    let snap: Map<String, Value> =
        serde_json::from_slice(&encode_cockpit_snapshot(&emitted[1], 2).unwrap()).unwrap();
    assert_eq!(snap["actor_status"], json!("dead"));
    assert!(!snap.contains_key("actor_present"));
    assert!(!snap.contains_key("game_state"));
    assert!(!snap.contains_key("game_mode"));
}

#[test]
fn quantum_origin_and_aligning_to_travel_handoff() {
    let before = json!({
        "source_state": "available",
        "movement_state": "seated",
        "location_path": "Stanton › Crusader › Orison"
    })
    .as_object()
    .unwrap()
    .clone();
    let travel = json!({
        "source_state": "available",
        "movement_state": "seated",
        "location_path": "Stanton › microTech › New Babbage",
        "local_quantum_destination": "microTech",
        "quantum_travel": {
            "state": "traveling",
            "eta_seconds": 73.0,
            "remaining_distance_m": 1_400_000_000.0
        }
    })
    .as_object()
    .unwrap()
    .clone();

    let dep = track_quantum(&QuantumTrackerState::default(), &before, 100.0);
    let first = track_quantum(&dep, &travel, 200.0);
    assert_eq!(
        first.reading.as_ref().unwrap().quantum_origin.as_deref(),
        Some("Orison")
    );
    assert_eq!(
        first
            .reading
            .as_ref()
            .unwrap()
            .quantum_destination
            .as_deref(),
        Some("microTech")
    );

    // Aligning -> Traveling handoff
    let aligning = json!({
        "source_state": "available",
        "movement_state": "seated",
        "location_path": "Stanton › microTech",
        "local_quantum_destination": "Everus Harbor",
        "local_quantum_destination_id": "known",
        "quantum_travel": { "state": "aligning" }
    })
    .as_object()
    .unwrap()
    .clone();
    let traveling = json!({
        "source_state": "available",
        "movement_state": "seated",
        "location_path": "Stanton › microTech",
        "quantum_travel": { "state": "traveling", "eta_seconds": 95.0 }
    })
    .as_object()
    .unwrap()
    .clone();
    let prep = track_quantum(&QuantumTrackerState::default(), &aligning, 100.0);
    let trip = track_quantum(&prep, &traveling, 200.0);
    assert_eq!(
        trip.reading
            .as_ref()
            .unwrap()
            .quantum_destination
            .as_deref(),
        Some("Everus Harbor")
    );
    assert!(
        track_quantum(
            &prep,
            &patched(&traveling, json!({"local_quantum_destination_id": "different"})),
            200.0
        )
        .reading
        .unwrap()
        .quantum_destination
        .is_none()
    );
    assert!(
        track_quantum(&prep, &traveling, 20_000.0)
            .reading
            .unwrap()
            .quantum_destination
            .is_none()
    );
}

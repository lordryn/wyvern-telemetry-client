#![cfg(windows)]

use chrono::{Duration as ChronoDuration, SecondsFormat, Utc};
use serde_json::{json, Map, Value};
use std::fs::{self, OpenOptions};
use std::io::Write;
use uuid::Uuid;
use wyvern_telemetry::windows::ship_loss::{
    enable_kill_credit, read_ship_loss, test_local_death, update_local_respawn, ShipLossCursor,
};

fn append_lines(path: &std::path::Path, lines: &[String]) {
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    for l in lines {
        writeln!(f, "{l}").unwrap();
    }
}

fn append_raw(path: &std::path::Path, text: &str) {
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    f.write_all(text.as_bytes()).unwrap();
}

#[test]
fn correlates_fresh_local_pilot_loss_kill_credits_vehicle_credits_and_respawns() {
    let dir = std::env::temp_dir().join(format!("wyvern-rust-log-test-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Game.log");

    let now_str = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
    let notice = format!("<{now_str}> [Notice]");
    let control = format!(
        "{notice} <Vehicle Control Flow> CVehicleMovementBase::ClearDriver: Local client node [55] releasing control token for 'Ship_111' [111]"
    );
    let destroy = format!(
        "{notice} <Vehicle Destroyed> Vehicle 'Ship_111' [111] class 'Ship' (owner player [7], driver [0]) destroyed: reason [Collision] level [0] -> [2]"
    );
    let nose = format!(
        "{notice} <FatalCollision> Fatal Collision occured for vehicle Ship_111 [Part: geo_nose, Pos: private]"
    );

    fs::write(&path, format!("{control}\r\n{destroy}\r\n")).unwrap();
    let mut c = ShipLossCursor::new(Some(path.clone()));
    assert_eq!(read_ship_loss(&mut c), None, "pre-consent history ignored");

    append_lines(
        &path,
        &[
            control.clone(),
            destroy.replace("111", "222"),
            nose.clone(),
        ],
    );
    assert_eq!(read_ship_loss(&mut c), None, "other ship ignored");

    append_raw(&path, &destroy);
    assert_eq!(read_ship_loss(&mut c), None, "incomplete line ignored");

    append_raw(&path, "\r\n");
    assert_eq!(
        read_ship_loss(&mut c).as_deref(),
        Some("collision-nose"),
        "matched local nose collision"
    );
    assert_eq!(read_ship_loss(&mut c), None, "no replay");

    fs::write(&path, "").unwrap();
    assert_eq!(read_ship_loss(&mut c), None, "truncation silent");
    append_lines(&path, &[destroy.clone()]);
    assert_eq!(read_ship_loss(&mut c), None, "identity cleared on reset");

    // Kill credits & vehicle destruction credits
    let login = format!("{notice} User Login Success - Handle[LocalPilot]");
    let bind = format!("{notice} <Bind Change Layout Player> local entityId=12345678");
    let kill = format!(
        "{notice} <Actor Death> CActor::Kill: 'Target' [99999999] in zone 'Zone' killed by 'LocalPilot' [12345678] using 'Weapon'"
    );
    let own_death = format!(
        "{notice} <Actor Death> CActor::Kill: 'LocalPilot' [12345678] in zone 'Zone' killed by 'OtherPilot' [55555555] using 'Weapon'"
    );
    let other_kill = format!(
        "{notice} <Actor Death> CActor::Kill: 'RemoteTarget' [99999991] in zone 'Zone' killed by 'OtherPilot' [55555555] using 'Weapon'"
    );

    fs::write(&path, format!("{login}\r\n{bind}\r\n{kill}\r\n")).unwrap();
    let mut c = ShipLossCursor::new(Some(path.clone()));
    enable_kill_credit(&mut c);
    assert!(c.kill_enabled && c.kill_local_id == "12345678");
    let _ = read_ship_loss(&mut c);
    assert_eq!(c.kill_credits, 0);

    append_lines(&path, &[own_death.clone(), other_kill]);
    append_raw(&path, &kill);
    let _ = read_ship_loss(&mut c);
    assert_eq!(c.kill_credits, 0);
    assert!(c.local_death_pending && c.local_death_at.is_some());
    c.local_death_pending = false;

    append_raw(&path, "\r\n");
    append_lines(&path, &[own_death, kill.clone()]);
    let _ = read_ship_loss(&mut c);
    assert_eq!(c.kill_credits, 1);
    assert!(!c.local_death_pending);

    let vehicle = format!(
        "{notice} <Vehicle Destroyed> Vehicle 'Ship_111' [111] class 'ANVL_Arrow' (owner player [87654321], driver [0]) destroyed: reason [Combat] level [0] -> [2] flags [123] killer 'Pilot' [12345678] authority [0] [Team_CGP4][Vehicle]"
    );
    let other = vehicle
        .replace("111", "222")
        .replace("ANVL_Arrow", "RSI_Perseus");
    let stale_stamp = (Utc::now() - ChronoDuration::minutes(1))
        .to_rfc3339_opts(SecondsFormat::Millis, true);
    append_lines(
        &path,
        &[
            vehicle.clone(),
            vehicle.clone(),
            other.replace("Combat", "Collision"),
            other.replace("12345678", "56781234"),
            other.replace("driver [0]", "driver [12345678]"),
            other.replace("player [87654321]", "player [12345678]"),
            other.replace("player [87654321]", "player [0]"),
            other.replace("owner player", "owner npc"),
            other.replace("-> [2]", "-> [1]"),
            other.replace(&now_str, &stale_stamp),
        ],
    );
    let _ = read_ship_loss(&mut c);
    assert_eq!(c.target_class.as_deref(), Some("ANVL_Arrow"));
    assert_eq!(c.vehicle_credits, 1);
    assert_eq!(c.kill_credits, 1);

    append_lines(&path, &[vehicle, other.replace("Combat", "SelfDestruct")]);
    let _ = read_ship_loss(&mut c);
    assert_eq!(c.target_class.as_deref(), Some("RSI_Perseus"));
    assert_eq!(c.vehicle_credits, 2);

    // Truncation clears kill identity
    fs::write(&path, "").unwrap();
    let _ = read_ship_loss(&mut c);
    append_lines(&path, &[kill]);
    let _ = read_ship_loss(&mut c);
    assert_eq!(c.kill_credits, 1);

    // PTU ActorInitialization respawn-after-downed inference
    let time = Utc::now();
    let init_stamp = (time - ChronoDuration::seconds(2))
        .to_rfc3339_opts(SecondsFormat::Millis, true);
    let init_line = format!(
        "<{init_stamp}> [Notice] <Initializing Game Telemetry> Initializing game telemetry component of local player [Team_GameServices][Haptic]"
    );
    let down: Map<String, Value> = json!({
        "source_state": "available",
        "player_health_pct": 0.0,
        "actor_status": "downed"
    })
    .as_object()
    .unwrap()
    .clone();
    let healthy: Map<String, Value> = json!({
        "source_state": "available",
        "player_health_pct": 100.0,
        "actor_status": null
    })
    .as_object()
    .unwrap()
    .clone();

    let mut reading = healthy.clone();
    update_local_respawn(&mut c, &mut down.clone(), time - ChronoDuration::seconds(15));
    update_local_respawn(&mut c, &mut reading, time - ChronoDuration::seconds(10));
    assert!(reading["actor_status"].is_null());

    append_lines(&path, &[init_line]);
    let _ = read_ship_loss(&mut c);
    update_local_respawn(&mut c, &mut reading, time);
    assert!(reading["actor_status"].is_null());

    update_local_respawn(&mut c, &mut down.clone(), time - ChronoDuration::seconds(5));
    update_local_respawn(&mut c, &mut reading, time);
    assert_eq!(reading["actor_status"], json!("dead"));

    // Arena Commander ScheduleRespawn death detection
    let death_stamp = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
    let arena = format!(
        "<{death_stamp}> [Notice] <[EASpawn] ScheduleRespawn> [EASpawn][EASpawn::CRespawnScheduler::ScheduleRespawn] player:LocalPilot id:12345678 reason:OnPlayerDeath scheduleSpawnType:SignalRespawn [Team_CGP5][EA]"
    );
    fs::write(&path, format!("{login}\r\n{bind}\r\n")).unwrap();
    let mut c = ShipLossCursor::new(Some(path.clone()));
    enable_kill_credit(&mut c);
    append_lines(
        &path,
        &[
            arena.replace("OnPlayerDeath", "ProcessSpawning"),
            arena.replace("player:LocalPilot", "player:OtherPilot"),
        ],
    );
    let _ = read_ship_loss(&mut c);
    assert!(!c.local_death_pending && c.kill_credits == 0);

    append_lines(&path, &[arena.clone()]);
    let _ = read_ship_loss(&mut c);
    assert!(c.local_death_pending && c.local_death_at.is_some());
    c.local_death_pending = false;
    c.local_death_at = Some(Utc::now() - ChronoDuration::seconds(90));
    assert!(test_local_death(&mut c, &down));
    assert!(!test_local_death(&mut c, &healthy));
    assert!(!test_local_death(&mut c, &down));

    let _ = fs::remove_dir_all(&dir);
}

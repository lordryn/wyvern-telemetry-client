use crate::protocol::cockpit::{is_location_name, is_shard_label, short_location, PlaceRef};
use prost::Message;
use serde_json::{json, Map, Value};

#[derive(Clone, PartialEq, Message)]
pub struct Gauge {
    #[prost(float, optional, tag = "1")]
    pub current: Option<f32>,
    #[prost(float, optional, tag = "2")]
    pub maximum: Option<f32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Vitals {
    #[prost(message, optional, tag = "1")]
    pub health: Option<Gauge>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Place {
    #[prost(string, optional, tag = "1")]
    pub id: Option<String>,
    #[prost(string, optional, tag = "2")]
    pub display_name: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Location {
    #[prost(message, repeated, tag = "1")]
    pub hierarchy: Vec<Place>,
    #[prost(message, optional, tag = "2")]
    pub jurisdiction: Option<Place>,
    #[prost(bool, optional, tag = "3")]
    pub armistice: Option<bool>,
}

#[derive(Clone, PartialEq, Message)]
pub struct ActorState {
    #[prost(uint32, optional, tag = "1")]
    pub locomotion: Option<u32>,
    #[prost(uint32, optional, tag = "2")]
    pub role: Option<u32>,
    #[prost(string, optional, tag = "3")]
    pub seat: Option<String>,
    #[prost(uint32, optional, tag = "5")]
    pub operator: Option<u32>,
    #[prost(message, optional, tag = "6")]
    pub location: Option<Location>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Actor {
    #[prost(message, optional, tag = "1")]
    pub vitals: Option<Vitals>,
    #[prost(message, optional, tag = "2")]
    pub state: Option<ActorState>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Shields {
    #[prost(float, optional, tag = "1")]
    pub level: Option<f32>,
    #[prost(float, repeated, packed = "true", tag = "2")]
    pub faces: Vec<f32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct FlightState {
    #[prost(bool, optional, tag = "1")]
    pub landed: Option<bool>,
    #[prost(uint32, optional, tag = "2")]
    pub gear: Option<u32>,
    #[prost(uint32, optional, tag = "3")]
    pub vtol: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Boost {
    #[prost(bool, optional, tag = "1")]
    pub engaged: Option<bool>,
    #[prost(float, optional, tag = "3")]
    pub reserves: Option<f32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Instruments {
    #[prost(float, optional, tag = "1")]
    pub speed: Option<f32>,
    #[prost(float, optional, tag = "2")]
    pub hydrogen_fuel: Option<f32>,
    #[prost(float, optional, tag = "3")]
    pub quantum_fuel: Option<f32>,
    #[prost(message, optional, tag = "4")]
    pub g_meter: Option<Gauge>,
    #[prost(message, optional, tag = "5")]
    pub boost: Option<Boost>,
    #[prost(float, optional, tag = "6")]
    pub altitude: Option<f32>,
    #[prost(float, optional, tag = "7")]
    pub radar_altitude: Option<f32>,
    #[prost(float, optional, tag = "8")]
    pub vertical_speed: Option<f32>,
    #[prost(float, optional, tag = "10")]
    pub heading: Option<f32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Availability {
    #[prost(bool, optional, tag = "1")]
    pub enabled: Option<bool>,
    #[prost(bool, optional, tag = "2")]
    pub active: Option<bool>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Settings {
    #[prost(message, optional, tag = "1")]
    pub coupled: Option<Availability>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Flight {
    #[prost(message, optional, tag = "1")]
    pub state: Option<FlightState>,
    #[prost(message, optional, tag = "2")]
    pub settings: Option<Settings>,
    #[prost(message, optional, tag = "3")]
    pub instruments: Option<Instruments>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Power {
    #[prost(bool, optional, tag = "8")]
    pub generators: Option<bool>,
    #[prost(bool, optional, tag = "9")]
    pub emitters: Option<bool>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Mode {
    #[prost(uint32, optional, tag = "1")]
    pub mode: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Quantum {
    #[prost(uint32, optional, tag = "1")]
    pub state: Option<u32>,
    #[prost(float, optional, tag = "2")]
    pub spool: Option<f32>,
    #[prost(float, optional, tag = "3")]
    pub calibration: Option<f32>,
    #[prost(message, optional, tag = "4")]
    pub destination: Option<Place>,
    #[prost(float, optional, tag = "5")]
    pub eta: Option<f32>,
    #[prost(double, optional, tag = "6")]
    pub distance: Option<f64>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Warnings {
    #[prost(uint32, optional, tag = "1")]
    pub power: Option<u32>,
    #[prost(uint32, optional, tag = "2")]
    pub weapons: Option<u32>,
    #[prost(uint32, optional, tag = "3")]
    pub thrust: Option<u32>,
    #[prost(uint32, optional, tag = "4")]
    pub shields: Option<u32>,
    #[prost(uint32, optional, tag = "5")]
    pub cooling: Option<u32>,
    #[prost(uint32, optional, tag = "6")]
    pub quantum: Option<u32>,
    #[prost(uint32, optional, tag = "7")]
    pub radar: Option<u32>,
    #[prost(uint32, optional, tag = "8")]
    pub proximity: Option<u32>,
    #[prost(uint32, optional, tag = "9")]
    pub hit: Option<u32>,
    #[prost(uint32, optional, tag = "10")]
    pub missile: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct VehicleState {
    #[prost(string, optional, tag = "1")]
    pub display_name: Option<String>,
    #[prost(string, optional, tag = "2")]
    pub class_name: Option<String>,
    #[prost(string, optional, tag = "3")]
    pub maker: Option<String>,
    #[prost(message, optional, tag = "7")]
    pub warnings: Option<Warnings>,
    #[prost(message, optional, tag = "8")]
    pub flight: Option<Flight>,
    #[prost(message, optional, tag = "9")]
    pub power: Option<Power>,
    #[prost(message, optional, tag = "10")]
    pub shields: Option<Shields>,
    #[prost(float, optional, tag = "11")]
    pub health: Option<f32>,
    #[prost(message, optional, tag = "12")]
    pub master: Option<Mode>,
    #[prost(message, optional, tag = "13")]
    pub quantum: Option<Quantum>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Vehicle {
    #[prost(message, optional, tag = "2")]
    pub state: Option<VehicleState>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Event {
    #[prost(uint32, optional, tag = "1")]
    pub kind: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Events {
    #[prost(message, repeated, tag = "1")]
    pub entries: Vec<Event>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Server {
    #[prost(float, optional, tag = "1")]
    pub fps: Option<f32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Diagnostics {
    #[prost(message, optional, tag = "8")]
    pub server: Option<Server>,
    #[prost(string, optional, tag = "10")]
    pub shard_id: Option<String>,
    #[prost(string, optional, tag = "11")]
    pub shard_name: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Game {
    #[prost(uint32, optional, tag = "1")]
    pub state: Option<u32>,
    #[prost(string, optional, tag = "3")]
    pub mode: Option<String>,
    #[prost(message, optional, tag = "5")]
    pub debug: Option<Diagnostics>,
}

#[derive(Clone, PartialEq, Message)]
pub struct WireFrame {
    #[prost(message, optional, tag = "3")]
    pub vehicle: Option<Vehicle>,
    #[prost(message, optional, tag = "5")]
    pub events: Option<Events>,
    #[prost(message, optional, tag = "6")]
    pub actor: Option<Actor>,
    #[prost(message, optional, tag = "9")]
    pub game: Option<Game>,
}

fn map_enum(table: &[Option<&'static str>], code: Option<u32>) -> Option<&'static str> {
    let idx = usize::try_from(code?).ok()?;
    table.get(idx).copied().flatten()
}

const MOVEMENT_STATES: &[Option<&str>] = &[None, Some("on_foot"), Some("eva"), Some("seated")];
const CREW_ROLES: &[Option<&str>] = &[None, Some("pilot"), Some("gunner"), Some("crew")];
const OPERATOR_MODES: &[Option<&str>] = &[
    None,
    Some("inactive"),
    Some("flight"),
    Some("combat"),
    Some("turret"),
    Some("missile"),
    Some("scanning"),
    Some("mining"),
    Some("quantum_navigation"),
    Some("refuel"),
    None,
    Some("salvage"),
];
const DEPLOYMENTS: &[Option<&str>] = &[
    None,
    Some("retracted"),
    Some("deploying"),
    Some("deployed"),
    Some("retracting"),
];
const MASTER_MODES: &[Option<&str>] = &[None, Some("navigation"), Some("scm"), Some("stealth")];
const QUANTUM_STATES: &[Option<&str>] = &[
    None,
    Some("off"),
    Some("idle"),
    Some("aligning"),
    Some("traveling"),
    Some("cooldown"),
];
const EVENT_TYPES: &[Option<&str>] = &[
    None,
    Some("spawn"),
    Some("dead"),
    Some("enter_seat"),
    Some("leave_seat"),
    Some("respawn"),
    Some("downed"),
];
const GAME_STATES: &[Option<&str>] = &[None, Some("front_end"), Some("loading"), Some("in_game")];
const WARNING_STATES: &[Option<&str>] = &[
    None,
    Some("nominal"),
    Some("off"),
    Some("minor_flashing"),
    Some("minor_on"),
    Some("major_flashing"),
    Some("major_on"),
];

fn text_field(value: Option<&str>) -> Option<String> {
    let trimmed = value?.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.chars().take(128).collect())
    }
}

fn finite_f32(value: Option<f32>) -> Option<f64> {
    let v = value? as f64;
    if v.is_finite() {
        Some(v)
    } else {
        None
    }
}

fn finite_f64(value: Option<f64>) -> Option<f64> {
    let v = value?;
    if v.is_finite() {
        Some(v)
    } else {
        None
    }
}

/// 5.0 proto3 defaults apply only inside a present record.
fn vehicle_scalar_f32(record_present: bool, field: Option<f32>) -> Option<f64> {
    if !record_present {
        return None;
    }
    match field {
        None => Some(0.0),
        Some(v) => finite_f32(Some(v)),
    }
}

fn fraction_to_percent(value: Option<f64>) -> Option<f64> {
    let v = value?;
    if (0.0..=1.0).contains(&v) {
        Some(v * 100.0)
    } else {
        None
    }
}

fn gauge_readings(gauge: Option<&Gauge>) -> (Option<f64>, Option<f64>, Option<f64>) {
    let Some(g) = gauge else {
        return (None, None, None);
    };
    let maximum = finite_f32(g.maximum);
    let current = match g.current {
        Some(c) => finite_f32(Some(c)),
        None => {
            if maximum.is_some_and(|m| m > 0.0) {
                Some(0.0)
            } else {
                None
            }
        }
    };
    let pct = match (current, maximum) {
        (Some(c), Some(m)) if m > 0.0 && c >= 0.0 && c <= m => Some(100.0 * (c / m)),
        _ => None,
    };
    (current, maximum, pct)
}

fn to_place_ref(p: &Place) -> PlaceRef {
    PlaceRef {
        id: p.id.clone(),
        display_name: p.display_name.clone(),
    }
}

fn opt_num(v: Option<f64>) -> Value {
    match v {
        Some(n) if n.is_finite() => json!(n),
        _ => Value::Null,
    }
}

fn opt_str(v: Option<&str>) -> Value {
    match v {
        Some(s) => Value::String(s.to_string()),
        None => Value::Null,
    }
}

fn opt_string(v: Option<String>) -> Value {
    match v {
        Some(s) => Value::String(s),
        None => Value::Null,
    }
}

fn opt_bool(v: Option<bool>) -> Value {
    match v {
        Some(b) => Value::Bool(b),
        None => Value::Null,
    }
}

pub fn preview_frame(bytes: &[u8], include_location_details: bool) -> Result<Map<String, Value>, String> {
    let frame = WireFrame::decode(bytes).map_err(|e| format!("Invalid protobuf frame: {e}"))?;

    let gauge = frame
        .actor
        .as_ref()
        .and_then(|a| a.vitals.as_ref())
        .and_then(|v| v.health.as_ref());
    let (current, maximum, player_health_pct) = gauge_readings(gauge);

    let vehicle = frame.vehicle.as_ref().and_then(|v| v.state.as_ref());
    let flight_msg = vehicle.and_then(|v| v.flight.as_ref());
    let instruments = flight_msg.and_then(|f| f.instruments.as_ref());
    let coupled = flight_msg
        .and_then(|f| f.settings.as_ref())
        .and_then(|s| s.coupled.as_ref());
    let flight_state = flight_msg.and_then(|f| f.state.as_ref());

    let boost = instruments.and_then(|i| i.boost.as_ref());
    let g_meter = instruments.and_then(|i| i.g_meter.as_ref());

    let reserve = vehicle_scalar_f32(boost.is_some(), boost.and_then(|b| b.reserves));
    let hydrogen = vehicle_scalar_f32(instruments.is_some(), instruments.and_then(|i| i.hydrogen_fuel));
    let radar_altitude_raw = vehicle_scalar_f32(
        instruments.is_some(),
        instruments.and_then(|i| i.radar_altitude),
    )
    .filter(|&v| v != (f32::MAX as f64));

    let display_name = text_field(vehicle.and_then(|v| v.display_name.as_deref()));
    let class_name = text_field(vehicle.and_then(|v| v.class_name.as_deref()));

    let actor_state = frame.actor.as_ref().and_then(|a| a.state.as_ref());
    let location = actor_state.and_then(|a| a.location.as_ref());
    let hierarchy_refs: Vec<PlaceRef> = location
        .map(|l| l.hierarchy.iter().map(to_place_ref).collect())
        .unwrap_or_default();

    let places: Vec<String> = location
        .map(|l| {
            l.hierarchy
                .iter()
                .filter_map(|p| text_field(p.display_name.as_deref()))
                .collect()
        })
        .unwrap_or_default();

    let named_path: Vec<String> = places
        .iter()
        .filter(|p| is_location_name(p))
        .take(6)
        .cloned()
        .collect();

    let jurisdiction = text_field(
        location
            .and_then(|l| l.jurisdiction.as_ref())
            .and_then(|j| j.display_name.as_deref()),
    );

    let quantum = vehicle.and_then(|v| v.quantum.as_ref());
    let quantum_destination_id = text_field(
        quantum
            .and_then(|q| q.destination.as_ref())
            .and_then(|d| d.id.as_deref()),
    );
    let quantum_destination = text_field(
        quantum
            .and_then(|q| q.destination.as_ref())
            .and_then(|d| d.display_name.as_deref()),
    )
    .or_else(|| {
        let dest = quantum.and_then(|q| q.destination.as_ref())?;
        let label = short_location(&[to_place_ref(dest)])?;
        label.split(", ").next().map(|s| s.to_string())
    });

    let debug = frame.game.as_ref().and_then(|g| g.debug.as_ref());
    let altitude = finite_f32(instruments.and_then(|i| i.altitude)).filter(|&v| v != (f32::MAX as f64));

    let shield_faces_raw = vehicle
        .and_then(|v| v.shields.as_ref())
        .filter(|s| !s.faces.is_empty())
        .map(|s| {
            Value::Array(
                s.faces
                    .iter()
                    .map(|&f| {
                        let d = f as f64;
                        if d.is_finite() {
                            json!(d)
                        } else {
                            Value::Null
                        }
                    })
                    .collect(),
            )
        })
        .unwrap_or(Value::Null);

    let quantum_travel = match quantum {
        Some(q) => json!({
            "state": opt_str(map_enum(QUANTUM_STATES, q.state)),
            "spool_raw": opt_num(finite_f32(q.spool)),
            "calibration_raw": opt_num(finite_f32(q.calibration)),
            "eta_seconds": opt_num(finite_f32(q.eta)),
            "remaining_distance_m": opt_num(finite_f64(q.distance)),
        }),
        None => Value::Null,
    };

    let annunciators = match vehicle.and_then(|v| v.warnings.as_ref()) {
        Some(w) => {
            let mut map = Map::new();
            let entries = [
                ("power", w.power),
                ("weapons", w.weapons),
                ("thrust", w.thrust),
                ("shields", w.shields),
                ("cooling", w.cooling),
                ("quantum", w.quantum),
                ("radar", w.radar),
                ("proximity", w.proximity),
                ("hit", w.hit),
                ("missile", w.missile),
            ];
            for (k, raw) in entries {
                if let Some(code) = raw {
                    map.insert(k.to_string(), opt_str(map_enum(WARNING_STATES, Some(code))));
                }
            }
            Value::Object(map)
        }
        None => Value::Null,
    };

    let actor_events = match frame.events.as_ref() {
        Some(ev) => {
            let list: Vec<Value> = ev
                .entries
                .iter()
                .filter_map(|e| map_enum(EVENT_TYPES, e.kind))
                .map(|s| Value::String(s.to_string()))
                .collect();
            Value::Array(list)
        }
        None => Value::Null,
    };

    let mut out = Map::new();
    out.insert(
        "location_label".to_string(),
        opt_string(if location.is_some() {
            short_location(&hierarchy_refs)
        } else {
            None
        }),
    );

    if include_location_details {
        let detail_places: Vec<Value> = location
            .map(|l| {
                l.hierarchy
                    .iter()
                    .take(16)
                    .map(|p| {
                        json!({
                            "id": opt_string(text_field(p.id.as_deref())),
                            "name": opt_string(text_field(p.display_name.as_deref())),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.insert(
            "location_details".to_string(),
            json!({
                "actor_state_present": actor_state.is_some(),
                "location_present": location.is_some(),
                "places": detail_places,
            }),
        );
    }

    out.insert(
        "location_names".to_string(),
        if places.is_empty() {
            Value::Null
        } else {
            Value::Array(places.into_iter().map(Value::String).collect())
        },
    );

    if !named_path.is_empty() {
        out.insert(
            "location_path".to_string(),
            Value::String(named_path.join(" › ")),
        );
    }

    let valid_jurisdiction = jurisdiction
        .as_deref()
        .is_some_and(is_location_name);
    if valid_jurisdiction {
        out.insert(
            "location_jurisdiction".to_string(),
            Value::String(jurisdiction.clone().unwrap()),
        );
    }

    if location.and_then(|l| l.armistice) == Some(true)
        || !named_path.is_empty()
        || valid_jurisdiction
    {
        let armistice = location.and_then(|l| l.armistice).unwrap_or(false);
        out.insert("location_armistice".to_string(), Value::Bool(armistice));
    }

    if let Some(qd) = quantum_destination {
        out.insert("local_quantum_destination".to_string(), Value::String(qd));
    }
    if let Some(qdid) = quantum_destination_id {
        out.insert(
            "local_quantum_destination_id".to_string(),
            Value::String(qdid),
        );
    }

    out.insert(
        "crew_role".to_string(),
        opt_str(map_enum(CREW_ROLES, actor_state.and_then(|a| a.role))),
    );
    out.insert(
        "seat".to_string(),
        opt_string(text_field(actor_state.and_then(|a| a.seat.as_deref()))),
    );
    out.insert(
        "operator_mode".to_string(),
        opt_str(map_enum(
            OPERATOR_MODES,
            actor_state.and_then(|a| a.operator),
        )),
    );

    let ship_model = display_name.clone().or_else(|| class_name.clone());
    out.insert("ship_model".to_string(), opt_string(ship_model));
    if let (Some(dn), Some(cn)) = (&display_name, &class_name) {
        if dn != cn {
            out.insert("ship_class".to_string(), Value::String(cn.clone()));
        }
    }

    out.insert(
        "manufacturer".to_string(),
        opt_string(text_field(vehicle.and_then(|v| v.maker.as_deref()))),
    );
    out.insert(
        "master_mode".to_string(),
        opt_str(map_enum(
            MASTER_MODES,
            vehicle.and_then(|v| v.master.as_ref()).and_then(|m| m.mode),
        )),
    );
    out.insert(
        "landing_gear".to_string(),
        opt_str(map_enum(DEPLOYMENTS, flight_state.and_then(|f| f.gear))),
    );
    out.insert(
        "vtol".to_string(),
        opt_str(map_enum(DEPLOYMENTS, flight_state.and_then(|f| f.vtol))),
    );
    out.insert("altitude_raw".to_string(), opt_num(altitude));
    out.insert("shield_faces_raw".to_string(), shield_faces_raw);
    out.insert("quantum_travel".to_string(), quantum_travel);
    out.insert("annunciators".to_string(), annunciators);
    out.insert("actor_events".to_string(), actor_events);
    out.insert("client_fps".to_string(), Value::Null);

    if let Some(sn) = debug.and_then(|d| d.shard_name.as_deref()) {
        if is_shard_label(sn) {
            out.insert("shard_name".to_string(), Value::String(sn.to_string()));
        }
    }
    if let Some(sid) = debug.and_then(|d| d.shard_id.as_deref()) {
        if is_shard_label(sid) {
            out.insert("shard_id".to_string(), Value::String(sid.to_string()));
        }
    }

    out.insert(
        "server_fps".to_string(),
        opt_num(finite_f32(
            debug.and_then(|d| d.server.as_ref()).and_then(|s| s.fps),
        )),
    );
    out.insert("ping_ms".to_string(), Value::Null);
    out.insert(
        "source_state".to_string(),
        Value::String("available".to_string()),
    );

    if let Some(g) = frame.game.as_ref() {
        out.insert("actor_present".to_string(), Value::Bool(frame.actor.is_some()));
        out.insert(
            "game_state".to_string(),
            opt_str(map_enum(GAME_STATES, g.state)),
        );
        out.insert(
            "game_mode".to_string(),
            opt_string(text_field(g.mode.as_deref())),
        );
    }

    out.insert("health_current".to_string(), opt_num(current));
    out.insert("health_maximum".to_string(), opt_num(maximum));
    out.insert("player_health_pct".to_string(), opt_num(player_health_pct));
    out.insert(
        "movement_state".to_string(),
        opt_str(map_enum(
            MOVEMENT_STATES,
            actor_state.and_then(|a| a.locomotion),
        )),
    );
    out.insert("hydrogen_fuel_raw".to_string(), opt_num(hydrogen));
    out.insert(
        "hydrogen_fuel_pct".to_string(),
        opt_num(fraction_to_percent(hydrogen)),
    );

    let boost_engaged = boost.map(|b| b.engaged.unwrap_or(false));
    out.insert("boost_engaged".to_string(), opt_bool(boost_engaged));
    out.insert("boost_reserve_raw".to_string(), opt_num(reserve));
    out.insert(
        "boost_reserve_pct".to_string(),
        opt_num(fraction_to_percent(reserve)),
    );
    out.insert(
        "g_load_raw".to_string(),
        opt_num(vehicle_scalar_f32(
            g_meter.is_some(),
            g_meter.and_then(|g| g.current),
        )),
    );
    out.insert(
        "vertical_speed_raw".to_string(),
        opt_num(vehicle_scalar_f32(
            instruments.is_some(),
            instruments.and_then(|i| i.vertical_speed),
        )),
    );
    out.insert(
        "heading_raw".to_string(),
        opt_num(vehicle_scalar_f32(
            instruments.is_some(),
            instruments.and_then(|i| i.heading),
        )),
    );
    out.insert(
        "ship_speed_raw".to_string(),
        opt_num(vehicle_scalar_f32(
            instruments.is_some(),
            instruments.and_then(|i| i.speed),
        )),
    );
    out.insert(
        "quantum_fuel_raw".to_string(),
        opt_num(finite_f32(instruments.and_then(|i| i.quantum_fuel))),
    );
    out.insert("radar_altitude_raw".to_string(), opt_num(radar_altitude_raw));
    out.insert(
        "vehicle_health_raw".to_string(),
        opt_num(finite_f32(vehicle.and_then(|v| v.health))),
    );
    out.insert(
        "coupled_enabled".to_string(),
        opt_bool(coupled.and_then(|c| c.enabled)),
    );
    out.insert(
        "coupled_active".to_string(),
        opt_bool(coupled.and_then(|c| c.active)),
    );
    out.insert(
        "flight_state_present".to_string(),
        Value::Bool(flight_state.is_some()),
    );
    let power = vehicle.and_then(|v| v.power.as_ref());
    out.insert(
        "shield_generators_powered".to_string(),
        opt_bool(power.and_then(|p| p.generators)),
    );
    out.insert(
        "shield_emitters_powered".to_string(),
        opt_bool(power.and_then(|p| p.emitters)),
    );
    let shields = vehicle.and_then(|v| v.shields.as_ref());
    out.insert(
        "shield_level_record_present".to_string(),
        Value::Bool(shields.is_some()),
    );
    let shield_level_raw = shields.and_then(|s| match s.level {
        Some(lvl) => finite_f32(Some(lvl)),
        None => Some(0.0),
    });
    out.insert("shield_level_raw".to_string(), opt_num(shield_level_raw));
    let landed_flag = flight_state.map(|f| f.landed.unwrap_or(false));
    out.insert("landed_flag".to_string(), opt_bool(landed_flag));

    Ok(out)
}

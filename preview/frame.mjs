import protobuf from 'protobufjs';
import cockpit from '../protocol/cockpit.cjs';

// Partial wire projection. Unlisted fields are never included in the preview.
const schema = protobuf.parse(`
  syntax = "proto2";
  message Gauge { optional float current = 1; optional float maximum = 2; }
  message Vitals { optional Gauge health = 1; }
  message Place { optional string id = 1; optional string displayName = 2; }
  message Location { repeated Place hierarchy = 1; optional Place jurisdiction = 2; optional bool armistice = 3; }
  message ActorState { optional uint32 locomotion = 1; optional uint32 role = 2; optional string seat = 3; optional uint32 operator = 5; optional Location location = 6; }
  message Actor { optional Vitals vitals = 1; optional ActorState state = 2; }
  message Shields { optional float level = 1; repeated float faces = 2 [packed=true]; }
  message FlightState { optional bool landed = 1; optional uint32 gear = 2; optional uint32 vtol = 3; }
  message Boost { optional bool engaged = 1; optional float reserves = 3; }
  message Instruments { optional float speed = 1; optional float hydrogenFuel = 2; optional float quantumFuel = 3; optional Gauge gMeter = 4; optional Boost boost = 5; optional float altitude = 6; optional float radarAltitude = 7; optional float verticalSpeed = 8; optional float heading = 10; }
  message Availability { optional bool enabled = 1; optional bool active = 2; }
  message Settings { optional Availability coupled = 1; }
  message Flight { optional FlightState state = 1; optional Settings settings = 2; optional Instruments instruments = 3; }
  message Power { optional bool generators = 8; optional bool emitters = 9; }
  message Mode { optional uint32 mode = 1; }
  message Quantum { optional uint32 state = 1; optional float spool = 2; optional float calibration = 3; optional Place destination = 4; optional float eta = 5; optional double distance = 6; }
  message Warnings {
    optional uint32 power = 1; optional uint32 weapons = 2; optional uint32 thrust = 3; optional uint32 shields = 4;
    optional uint32 cooling = 5; optional uint32 quantum = 6; optional uint32 radar = 7; optional uint32 proximity = 8;
    optional uint32 hit = 9; optional uint32 missile = 10;
  }
  message VehicleState { optional string displayName = 1; optional string className = 2; optional string maker = 3; optional Warnings warnings = 7; optional Flight flight = 8; optional Power power = 9; optional Shields shields = 10; optional float health = 11; optional Mode master = 12; optional Quantum quantum = 13; }
  message Vehicle { optional VehicleState state = 2; }
  message Event { optional uint32 kind = 1; }
  message Events { repeated Event entries = 1; }
  message Server { optional float fps = 1; }
  message Diagnostics { optional Server server = 8; }
  message Game { optional uint32 state = 1; optional string mode = 3; optional Diagnostics debug = 5; }
  message Frame { optional Events events = 5; optional Game game = 9; optional Vehicle vehicle = 3; optional Actor actor = 6; }
`).root.lookupType('Frame');

const movementStates = [null, 'on_foot', 'eva', 'seated'];

const crewRoles = [null, 'pilot', 'gunner', 'crew'];
const operatorModes = [null, 'inactive', 'flight', 'combat', 'turret', 'missile', 'scanning', 'mining', 'quantum_navigation', 'refuel', null, 'salvage'];
const deployments = [null, 'retracted', 'deploying', 'deployed', 'retracting'];
const masterModes = [null, 'navigation', 'scm', 'stealth'];
const quantumStates = [null, 'off', 'idle', 'aligning', 'traveling', 'cooldown'];
const eventTypes = [null, 'spawn', 'dead', 'enter_seat', 'leave_seat', 'respawn', 'downed'];
const gameStates = [null, 'front_end', 'loading', 'in_game'];
const warningStates = [null, 'nominal', 'off', 'minor_flashing', 'minor_on', 'major_flashing', 'major_on'];

function textField(value) {
  return typeof value === 'string' && value.trim() ? value.trim().slice(0,128) : null;
}

function booleanField(message, key) {
  return message && Object.hasOwn(message, key) ? message[key] : null;
}

function numberField(message, key) {
  return message && Object.hasOwn(message, key) && Number.isFinite(message[key]) ? message[key] : null;
}

function fractionToPercent(value) {
  return value !== null && value >= 0 && value <= 1 ? value * 100 : null;
}

function gaugePercent(gauge) {
  const maximum = numberField(gauge,'maximum');
  const current = numberField(gauge,'current') ?? (maximum > 0 && !Object.hasOwn(gauge,'current') ? 0 : null);
  return current !== null && maximum > 0 && current >= 0 && current <= maximum ? 100 * (current / maximum) : null;
}

export function previewFrame(bytes, includeLocationDetails = false, authenticated = false) {
  const frame = schema.decode(bytes);
  const gauge = frame.actor?.vitals?.health;
  const maximum = numberField(gauge, 'maximum');
  const current = numberField(gauge, 'current') ?? (maximum > 0 && !Object.hasOwn(gauge,'current') ? 0 : null);
  const vehicle = frame.vehicle?.state;
  const instruments = vehicle?.flight?.instruments;
  const coupled = vehicle?.flight?.settings?.coupled;
  const flight = vehicle?.flight?.state;
  // The legacy feed may omit unsupported scalars. Apply proto3 defaults only to 5.0 records.
  const hasV5Vehicle = authenticated || Boolean(vehicle?.master || vehicle?.quantum || Object.hasOwn(vehicle ?? {},'health'));
  const vehicleScalar = (record,key) => hasV5Vehicle && record && !Object.hasOwn(record,key) ? 0 : numberField(record,key);
  const reserve = vehicleScalar(instruments?.boost, 'reserves');
  const hydrogen = vehicleScalar(instruments, 'hydrogenFuel');
  const radarAltitude = vehicleScalar(instruments, 'radarAltitude');
  const displayName = textField(vehicle?.displayName);
  const className = textField(vehicle?.className);
  const actor = frame.actor?.state;
  const location = actor?.location;
  const hierarchy = location?.hierarchy;
  const places = hierarchy?.map(place => textField(place.displayName)).filter(Boolean);
  const namedPath = places?.filter(cockpit.locationName).slice(0,6);
  const jurisdiction = textField(location?.jurisdiction?.displayName);
  const quantum = vehicle?.quantum;
  const quantumDestinationId = textField(quantum?.destination?.id);
  const quantumDestination = textField(quantum?.destination?.displayName)
    ?? cockpit.shortLocation(quantum?.destination ? [quantum.destination] : [])?.split(', ')[0];
  const debug = frame.game?.debug;
  const altitude = numberField(instruments, 'altitude');
  const faces = vehicle?.shields?.faces;
  return {
    location_label: cockpit.shortLocation(hierarchy),
    ...(includeLocationDetails ? {location_details: {
      actor_state_present: Boolean(actor),
      location_present: Boolean(actor?.location),
      places: (hierarchy ?? []).slice(0,16).map(place => ({
        id: textField(place.id)?.slice(0,128) ?? null,
        name: textField(place.displayName)?.slice(0,128) ?? null
      }))
    }} : {}),
    location_names: places?.length ? places : null,
    ...(namedPath?.length ? {location_path:namedPath.join(' › ')} : {}),
    ...(cockpit.locationName(jurisdiction) ? {location_jurisdiction:jurisdiction} : {}),
    ...(location?.armistice === true || namedPath?.length || cockpit.locationName(jurisdiction)
      ? {location_armistice:location.armistice ?? false} : {}),
    ...(quantumDestination ? {local_quantum_destination:quantumDestination} : {}),
    ...(quantumDestinationId ? {local_quantum_destination_id:quantumDestinationId} : {}),
    crew_role: crewRoles[actor?.role] ?? null,
    seat: textField(actor?.seat),
    operator_mode: operatorModes[actor?.operator] ?? null,
    ship_model: displayName ?? className,
    ...(displayName && className && displayName!==className ? {ship_class:className} : {}),
    manufacturer: textField(vehicle?.maker),
    master_mode: masterModes[vehicle?.master?.mode] ?? null,
    landing_gear: deployments[flight?.gear] ?? null,
    vtol: deployments[flight?.vtol] ?? null,
    altitude_raw: altitude === 3.4028234663852886e38 ? null : altitude,
    shield_faces_raw: faces?.length ? faces.map(value => Number.isFinite(value) ? value : null) : null,
    quantum_travel: quantum ? {
      state: quantumStates[quantum.state] ?? null,
      spool_raw: numberField(quantum,'spool'), calibration_raw: numberField(quantum,'calibration'),
      eta_seconds: numberField(quantum,'eta'), remaining_distance_m: numberField(quantum,'distance')
    } : null,
    annunciators: vehicle?.warnings ? Object.fromEntries(Object.entries(vehicle.warnings)
      .filter(([key]) => ['power','weapons','thrust','shields','cooling','quantum','radar','proximity','hit','missile'].includes(key))
      .map(([key,value]) => [key,warningStates[value] ?? null])) : null,
    actor_events: frame.events ? frame.events.entries.map(event => eventTypes[event.kind]).filter(Boolean) : null,
    client_fps: null,
    server_fps: numberField(debug?.server,'fps'),
    ping_ms: null,
    source_state: 'available',
    ...(frame.game ? {
      actor_present: Boolean(frame.actor),
      game_state: gameStates[frame.game.state] ?? null,
      game_mode: textField(frame.game.mode)
    } : {}),
    health_current: current,
    health_maximum: maximum,
    player_health_pct: gaugePercent(gauge),
    movement_state: movementStates[numberField(frame.actor?.state, 'locomotion')] ?? null,
    hydrogen_fuel_raw: hydrogen,
    hydrogen_fuel_pct: fractionToPercent(hydrogen),
    boost_engaged: booleanField(instruments?.boost, 'engaged') ?? (hasV5Vehicle && instruments?.boost ? false : null),
    boost_reserve_raw: reserve,
    boost_reserve_pct: fractionToPercent(reserve),
    g_load_raw: vehicleScalar(instruments?.gMeter, 'current'),
    vertical_speed_raw: vehicleScalar(instruments, 'verticalSpeed'),
    heading_raw: vehicleScalar(instruments, 'heading'),
    ship_speed_raw: vehicleScalar(instruments, 'speed'),
    quantum_fuel_raw: numberField(instruments, 'quantumFuel'),
    radar_altitude_raw: radarAltitude === 3.4028234663852886e38 ? null : radarAltitude,
    vehicle_health_raw: numberField(vehicle, 'health'),
    coupled_enabled: booleanField(coupled, 'enabled'),
    coupled_active: booleanField(coupled, 'active'),
    flight_state_present: Boolean(flight),
    shield_generators_powered: booleanField(vehicle?.power, 'generators'),
    shield_emitters_powered: booleanField(vehicle?.power, 'emitters'),
    shield_level_record_present: Boolean(vehicle?.shields),
    // PTU sends a non-optional scalar. In a reported shields message, an omitted level is zero.
    shield_level_raw: vehicle?.shields ? (Object.hasOwn(vehicle.shields,'level') ? numberField(vehicle.shields,'level') : 0) : null,
    landed_flag: booleanField(flight, 'landed') ?? (hasV5Vehicle && flight ? false : null)
  };
}

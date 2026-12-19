// Shared verbatim with the standard client's protocol/cockpit.cjs.
const finite = Number.isFinite;
const percent = value => finite(value) && value >= 0 && value <= 100;
const flag = value => typeof value === 'boolean';
const memberOf = (...values) => value => values.includes(value);
const warning = memberOf('nominal','off','minor_flashing','minor_on','major_flashing','major_on');
const deployment = memberOf('retracted','deploying','deployed','retracting');
// Only recognized place names leave the client. Prefer a port over a body or system.
const locations = new Map();
const labels = new Set();
const placeKey = name => name.toLowerCase().replace(/[^a-z0-9]/g,'');
function registerPlace(system, name, priority, ...aliases) {
  const label = name === system ? system : name + ', ' + system;
  labels.add(label);
  for (const alias of [name,...aliases]) locations.set(placeKey(alias),{label,priority});
}
for (const system of ['Pyro','Stanton','Nyx']) registerPlace(system,system,0,system+' System');
for (const body of ['Monox','Bloom','Terminus','Pyro V','Pyro I','Pyro IV']) registerPlace('Pyro',body,1);
for (const body of ['Hurston','Crusader','ArcCorp','microTech']) registerPlace('Stanton',body,1);
registerPlace('Nyx','Delamar',1);
registerPlace('Pyro','Checkmate',2,'RR P2 L4','Checkmate (P2-L4)');
for (const port of ['Orbituary','Ruin Station','Patch City','Gaslight','Endgame']) registerPlace('Pyro',port,2);
for (const port of ['Area18','Lorville','Orison','New Babbage','Port Tressler','Everus Harbor','Baijini Point','Seraphim Station']) registerPlace('Stanton',port,2);
registerPlace('Nyx','Levski',2,'Nyx_Levski');
registerPlace('Nyx','PSS Alpha',2,"People's Service Station Alpha",'AsteroidClusterBase_Nyx_Social_Keeger_001');
function shortLocation(hierarchy = []) {
  let best;
  for (const place of hierarchy) {
    for (const name of [place.displayName,place.id]) {
      if (typeof name !== 'string') continue;
      const match = locations.get(placeKey(name));
      if (match && (!best || match.priority > best.priority)) best=match;
    }
  }
  return best?.label ?? null;
}
const locationName = value => typeof value === 'string' && /^[\p{L}\p{N}][\p{L}\p{M}\p{N} .,'’()&#–-]{0,63}$/u.test(value) && value === value.trim();
const quantumWaypointId = value => typeof value === 'string' && /^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$/.test(value);
const quantumFields = ['quantum_state','quantum_origin','quantum_destination','quantum_eta_seconds','quantum_remaining_m'];
const shardLabel = value => typeof value === 'string' && value===value.trim() &&
  /^[A-Za-z0-9][A-Za-z0-9._ -]{0,95}$/.test(value);
const readings = {
  shard_name: shardLabel, shard_id: shardLabel,
  quantum_state: memberOf('traveling'),
  quantum_origin: locationName,
  quantum_destination: value => locationName(value) || quantumWaypointId(value),
  quantum_eta_seconds: value => finite(value) && value >= 0 && value <= 86400,
  quantum_remaining_m: value => finite(value) && value >= 0 && value <= 1e15,
  location_label: value => labels.has(value),
  location_path: value => {
    if (typeof value !== 'string') return false;
    const places = value.split(' › ');
    return places.length <= 6 && places.every(locationName);
  },
  location_jurisdiction: locationName,
  location_armistice: flag,
  actor_status: memberOf('downed','dead'),
  shield_faces_pct: value => Array.isArray(value) && value.length >= 1 && value.length <= 8 &&
    value.some(percent) && value.every(face => face === null || percent(face)),
  player_health_pct: percent, ship_shield_pct: percent, ship_state: memberOf('on_foot','landed','in_flight'),
  ship_speed_raw: finite, heading_raw: finite, vertical_speed_raw: finite, radar_altitude_raw: finite,
  altitude_raw: finite, g_load_raw: finite, hydrogen_fuel_pct: percent, quantum_fuel_raw: finite,
  boost_engaged: flag, boost_reserve_pct: percent, vehicle_health_raw: finite, shield_level_raw: finite,
  coupled_enabled: flag, coupled_active: flag, shield_generators_powered: flag, shield_emitters_powered: flag,
  ship_model: value => typeof value === 'string' && /^[A-Za-z0-9][A-Za-z0-9 _.-]{0,127}$/.test(value),
  crew_role: memberOf('pilot','gunner','crew'), movement_state: memberOf('on_foot','seated','eva'),
  landing_gear: deployment, vtol: deployment, master_mode: memberOf('navigation','scm','stealth'),
  operator_mode: memberOf('inactive','flight','combat','turret','missile','scanning','mining','quantum_navigation','refuel','salvage'),
  client_fps: finite, server_fps: finite, ping_ms: finite
};
const lights = ['power','weapons','thrust','shields','cooling','quantum','radar','proximity','hit','missile'];
for (const light of lights) readings['warning_' + light] = warning;
const fields = Object.keys(readings);

function parseCockpit(bytes) {
  if (!Buffer.isBuffer(bytes) || bytes.length > 8192) throw new Error('Invalid cockpit payload size');
  const text = new TextDecoder('utf-8',{fatal:true}).decode(bytes);
  const data = JSON.parse(text);
  const optional = ['shard_name','shard_id','location_label','actor_status','shield_faces_pct','location_path','location_jurisdiction','location_armistice',...quantumFields];
  const count = fields.length + 3 - optional.filter(key => !Object.hasOwn(data ?? {},key)).length;
  if (!data || data.schema_version !== 2 || !Number.isSafeInteger(data.sequence) || data.sequence < 1 ||
      !['available','unavailable'].includes(data.source_state) || Object.keys(data).length !== count ||
      (text.match(/"\s*:/g) || []).length !== count) throw new Error('Invalid cockpit envelope');
  for (const key of fields) {
    if (optional.includes(key) && !Object.hasOwn(data,key)) continue;
    if (!Object.hasOwn(data,key)) throw new Error('Missing cockpit field');
    if (data[key] !== null && (data.source_state !== 'available' || !readings[key](data[key]))) {
      throw new Error('Invalid cockpit reading: ' + key);
    }
  }
  return data;
}
module.exports = {shardLabel,fields,parseCockpit,shortLocation,locationName,quantumWaypointId};

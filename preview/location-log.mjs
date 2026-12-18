import { open } from 'node:fs/promises';
import { join } from 'node:path';
import cockpit from '../protocol/cockpit.cjs';

const stamp = /^<(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z)>/m;
const update = / \[Notice\] <Update Inventory Location> Player \[([^\]]+)\] is changing location\. Landing \[(\d+)\] -> \[(\d+)\]\. Location \[(\d+)\] -> \[(\d+)\]\./;
const request = / \[Notice\] <RequestLocationInventory> Player\[([^\]]+)\] requested inventory for Location\[([A-Za-z0-9_ -]{1,128})\]/;
const jumpSystems = new Map([['RR_JP_PyroNyx','Pyro'],['RR_JP_NyxPyro','Nyx']]);

export function locationFromLog(lines, started) {
  let pending = null;
  let label = null;
  for (const line of lines) {
    const time = Date.parse(stamp.exec(line)?.[1] ?? '');
    if (!Number.isFinite(time) || time < started - 2000) continue;
    const movement = update.exec(line);
    if (movement) {
      const [, pilot, oldLanding, landing, oldLocation, location] = movement;
      if (oldLanding !== landing || oldLocation !== location || landing === '0') {
        label = null;
        pending = landing !== '0' ? {pilot,time} : null;
      }
      continue;
    }
    const inventory = request.exec(line);
    if (!inventory || !pending || inventory[1] !== pending.pilot ||
        time < pending.time || time - pending.time > 2000) continue;
    const id = inventory[2];
    label = jumpSystems.get(id) ?? cockpit.shortLocation([{id}]);
    pending = null;
  }
  return label;
}

const quantumTarget = / \[Notice\] <Player Selected Quantum Target - Local> \[ItemNavigation\]\[CL\]\[\d+\] \| [A-Z ]+ \| ([A-Za-z0-9_]+_\d+)\[\d+\]\|CSCItemNavigation::OnPlayerSelectedQuantumTarget\|Player has selected point ([A-Za-z0-9_-]{1,100}) as their destination, routing locally /;
const quantumArrival = / \[Notice\] <Quantum Drive Arrived - Arrived at Final Destination> \[ItemNavigation\]\[CL\]\[\d+\] \| [A-Z ]+ \| ([A-Za-z0-9_]+_\d+)\[\d+\]\|CSCItemNavigation::OnQuantumDriveArrived\|Quantum Drive has arrived at final destination /;
const quantumNames = new Map([
  ['rs_ext_pyro-nyx_jp','Pyro–Nyx jump point'],
  ['levski_all-001','Levski, Nyx'],
  ['rr_hur_l1','HUR-L1 Green Glade Station']
]);
const modelKey = value => (value ?? '').toLowerCase().replace(/[^a-z0-9]/g,'');

export function travelFromLog(lines, started, model, now = Date.now()) {
  const key = modelKey(model);
  if (!key) return null;
  let selected = null;
  let arrival = null;
  for (const line of lines) {
    const time = Date.parse(stamp.exec(line)?.[1] ?? '');
    if (!(time >= Math.max(started - 2000,now - 600000) && time <= now + 2000)) continue;
    const target = quantumTarget.exec(line);
    if (target) {
      selected = modelKey(target[1].replace(/_\d+$/,'')) === key
        ? {ship:target[1], id:target[2], name:quantumNames.get(target[2].toLowerCase()) ?? null, time}
        : null;
      continue;
    }
    const arrived = quantumArrival.exec(line);
    if (arrived && selected?.ship === arrived[1]) {
      arrival = {name:selected.name, time};
      selected = null;
    }
  }
  return selected || arrival ? {target:selected?.name ?? null, targetId:selected?.id ?? null, targetAt:selected?.time ?? null, arrival} : null;
}

export function quantumDestinationFromLog(travel, startedAt, expectedId) {
  if (!Number.isFinite(startedAt) || !Number.isFinite(travel?.targetAt) ||
      travel.targetAt<startedAt-30000 || travel.targetAt>startedAt+1000 ||
      (expectedId && expectedId!==travel.targetId)) return null;
  if (cockpit.locationName(travel.target)) return travel.target;
  return cockpit.quantumWaypointId(travel.targetId) ? travel.targetId : null;
}

async function readSessionLog(path, started) {
  const log = await open(path,'r');
  try {
    const {size} = await log.stat();
    const header = Buffer.alloc(Math.min(size,8192));
    const {bytesRead} = await log.read(header,0,header.length,0);
    const first = Date.parse(stamp.exec(header.toString('utf8',0,bytesRead))?.[1] ?? '');
    if (!Number.isFinite(first) || first < started - 2000 || first > started + 120000) return undefined;
    const length = Math.min(size,512*1024);
    const start = size - length;
    const tail = Buffer.alloc(length);
    const read = await log.read(tail,0,length,start);
    const lines = tail.toString('utf8',0,read.bytesRead).split(/\r?\n/);
    lines.pop(); // A line still being written cannot establish a place.
    if (start > 0) lines.shift();
    return lines;
  } finally {
    await log.close();
  }
}

export async function withLogLocation(frame, env = process.env, includeTravel = false) {
  if (frame.source_state !== 'available' || (frame.location_label && !includeTravel)) return frame;
  const started = Date.parse(env.WYVERN_GAME_STARTED_AT ?? '');
  if (!Number.isFinite(started)) return frame;
  const programFiles = env.ProgramW6432 ?? env.ProgramFiles;
  const paths = env.WYVERN_GAME_LOG ? [env.WYVERN_GAME_LOG] : programFiles
    ? ['LIVE','PTU','HOTFIX'].map(branch => join(programFiles,'Roberts Space Industries','StarCitizen',branch,'Game.log'))
    : [];
  let lines;
  for (const path of paths) {
    try {
      const match = await readSessionLog(path,started);
      if (match === undefined) continue;
      if (lines !== undefined) return frame; // Ambiguous log ownership.
      lines = match;
    } catch {
      // An unavailable log cannot override the game feed.
    }
  }
  if (!lines) return frame;
  const location = frame.location_label ?? locationFromLog(lines,started);
  const travel = includeTravel && frame.movement_state === 'seated' ? travelFromLog(lines,started,frame.ship_class ?? frame.ship_model) : null;
  return {...frame,location_label:location,...(travel ? {local_travel:travel} : {})};
}

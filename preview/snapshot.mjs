import {parseSnapshot} from '../protocol/snapshot.mjs';

import cockpit from '../protocol/cockpit.cjs';

// Windows PowerShell and .NET Framework can decode redirected stdout with different code pages.
export function escapePipeJson(json) {
  return json.replace(/[^\x00-\x7f]/g, char => '\\u' + char.charCodeAt(0).toString(16).padStart(4,'0'));
}

export function ratioToPercent(ratio) {
  return Number.isFinite(ratio) && ratio >= 0 && ratio <= 1 ? ratio * 100 : null;
}

function shieldFacePercentages(frame) {
  if (['on_foot','eva'].includes(frame.movement_state) || !frame.shield_faces_raw?.length ||
      frame.shield_faces_raw.length > 8) return null;
  const percentages=frame.shield_faces_raw.map(ratioToPercent);
  return percentages.some(value=>value!==null) ? percentages : null;
}

export function encodeGameSnapshot(frame, sequence) {
  const available = frame.source_state === 'available';
  let shipState = null;
  if (available && frame.movement_state === 'on_foot') {
    shipState = 'on_foot';
  } else if (available && frame.movement_state === 'seated' && frame.flight_state_present) {
    if (frame.landed_flag === true) shipState = 'landed';
    if (frame.landed_flag === false) shipState = 'in_flight';
  }
  const payload = Buffer.from(JSON.stringify({
    schema_version: 1,
    sequence,
    source_state: frame.source_state,
    player_health_pct: available ? frame.player_health_pct ?? null : null,
    ship_shield_pct: available && !['on_foot','eva'].includes(frame.movement_state)
      ? ratioToPercent(frame.shield_level_raw) : null,
    ship_state: shipState
  }));
  parseSnapshot(payload);
  return payload;
}

// Keep the incident until recovery, even after the displayed signal expires.
export function actorSignal(previous, frame, now, onTransition, unresolvedZero = false) {
  let signal = previous ?? null;
  for (const event of frame.actor_events ?? []) {
    if (event === 'downed' && signal?.state === 'dead') continue;
    if (event === 'dead' || event === 'downed') {
      if (signal?.state !== event) onTransition?.(event);
      signal = {state:event,at:now};
    } else if (['spawn','respawn','enter_seat'].includes(event)) {
      // The SDK defines respawn as following death. A zero reading alone only indicates Downed.
      if (event === 'respawn' && (signal?.state === 'downed' || (!signal && unresolvedZero))) {
        onTransition?.('dead');
      }
      if (signal || unresolvedZero) onTransition?.(null);
      signal = null;
      unresolvedZero = false;
    }
  }
  return signal;
}

export function queueCasualtyFrame(previous, frame, now, cadence) {
  let transitioned=false;
  const health=Number.isFinite(frame.player_health_pct) ? frame.player_health_pct : previous.health;
  let unresolvedZero=previous.unresolvedZero ?? false;
  let signal=actorSignal(previous.signal,frame,now,state=>{
    transitioned=true;
    if (state===null) unresolvedZero=false;
    cadence.enqueue({...frame,actor_status:state});
  },unresolvedZero);
  if(!transitioned && ((!signal && health===0 && previous.health!==0) || (health>0 && previous.health===0))){
    unresolvedZero=health===0;
    signal=null;
    cadence.enqueue({...frame,actor_status:null});
  }
  const downed=signal?.state==='downed' || (!signal && unresolvedZero);
  const modeChanged=previous.downedMode && frame.game_mode && frame.game_mode!==previous.downedMode;
  const downedMode=downed && frame.source_state==='available' && frame.game_state!=='front_end' && !modeChanged
    ? (previous.downedMode ?? (frame.game_state==='in_game' && frame.actor_present ? frame.game_mode : null))
    : null;
  // During a PTU respawn the game can stay in_game while removing the old actor.
  // Require the same active mode and sustained absence on the connected stream.
  const actorMissingAt=downedMode && ['in_game','loading'].includes(frame.game_state) &&
    frame.game_mode===downedMode && frame.actor_present===false
    ? previous.actorMissingAt ?? now : null;
  if (actorMissingAt!==null && now-actorMissingAt>=600) {
    signal={state:'dead',at:now};
    cadence.enqueue({...frame,actor_status:'dead'});
    return {signal,health,unresolvedZero:false};
  }
  return {signal,health,unresolvedZero,downedMode,actorMissingAt};
}

export function trackQuantum(previous, frame, now) {
  if (frame.source_state!=='available' || ['on_foot','eva'].includes(frame.movement_state)) return {};
  const travel=frame.quantum_travel;
  const destinationId=cockpit.quantumWaypointId(frame.local_quantum_destination_id) ? frame.local_quantum_destination_id : null;
  const destination=cockpit.locationName(frame.local_quantum_destination) ? frame.local_quantum_destination : null;
  const sameTarget=!destinationId || !previous.destinationId || destinationId===previous.destinationId;
  if (travel?.state==='traveling') {
    const active=previous.reading?.quantum_state==='traveling';
    const departure=active ? previous.reading.quantum_origin : now-previous.locationAt<=15000 ? previous.location : null;
    const remembered=sameTarget && (active ? previous.reading.quantum_destination :
      now-previous.targetAt<=15000 ? previous.target : null);
    const bounded=(value,max)=>Number.isFinite(value) && value>=0 && value<=max ? value : null;
    const startedAt=active ? previous.startedAt : now-previous.observedAt<=6000 ? now : null;
    const observedId=active || now-previous.targetAt<=15000 ? previous.destinationId : null;
    return {updatedAt:now,startedAt,destinationId:destinationId ?? observedId,reading:{
      quantum_state:'traveling',quantum_origin:departure ?? null,quantum_destination:destination ?? (remembered || null),
      quantum_eta_seconds:bounded(travel.eta_seconds,86400),quantum_remaining_m:bounded(travel.remaining_distance_m,1e15)
    }};
  }
  if (!travel && previous.reading && now-previous.updatedAt<750) return previous;
  const location=frame.location_path?.split(' › ').filter(cockpit.locationName).at(-1)
    ?? frame.location_label?.split(', ')[0];
  const next=cockpit.locationName(location) ? {location,locationAt:now,observedAt:now} :
    {...(!previous.reading && {location:previous.location,locationAt:previous.locationAt}),observedAt:now};
  if (travel?.state==='aligning') {
    const retained=sameTarget && now-previous.targetAt<=15000;
    if (destination || destinationId || retained) return {...next,
      target:destination ?? (retained ? previous.target : null),
      targetAt:destination || destinationId ? now : previous.targetAt,
      destinationId:destinationId ?? (retained ? previous.destinationId : null)
    };
  }
  return next;
}

export function createCockpitCadence(intervalMs=3000) {
  const pending=[];
  let nextAt=0, wake;
  return {
    enqueue(frame) {
      if(pending.length===8) pending.shift();
      pending.push(frame);
      wake?.();
    },
    async next() {
      const delay=nextAt-performance.now();
      if(!pending.length && delay>0){
        await new Promise(resolve=>{
          const timer=setTimeout(()=>wake(),delay);
          wake=()=>{
            clearTimeout(timer);
            wake=null;
            resolve();
          };
        });
      }
      nextAt=performance.now()+intervalMs;
      return pending.shift();
    }
  };
}

export function encodeCockpitSnapshot(frame, sequence) {
  const base = JSON.parse(encodeGameSnapshot(frame,sequence));
  const data = {schema_version:2,sequence,source_state:base.source_state};
  for (const key of cockpit.fields) {
    let value = Object.hasOwn(base,key) ? base[key] : frame[key];
    if (key==='actor_status' && !Object.hasOwn(frame,key)) value=actorSignal(null,frame,0)?.state;
    if (key.startsWith('warning_')) value = frame.annunciators?.[key.slice(8)];
    if (key==='shield_faces_pct') value=shieldFacePercentages(frame);
    if (key==='ship_model') {
      // Keep the existing upload format for deployed servers. The local preview can show any locale.
      value=[value,frame.ship_class].find(name=>typeof name==='string' && /^[A-Za-z0-9][A-Za-z0-9 _.-]{0,127}$/.test(name));
    }
    data[key] = base.source_state === 'available' ? value ?? null : null;
  }
  const bytes = Buffer.from(JSON.stringify(data));
  cockpit.parseCockpit(bytes);
  return bytes;
}

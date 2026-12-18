import test from 'node:test';
import assert from 'node:assert/strict';
import {encodeGameSnapshot,encodeCockpitSnapshot} from '../preview/snapshot.mjs';

const frame = {source_state:'available', movement_state:'seated', flight_state_present:true,
  landed_flag:true, player_health_pct:0, shield_generators_powered:true, location_names:['Private']};
const snapshot = patch => JSON.parse(encodeGameSnapshot({...frame,...patch},4));

test('game snapshot contains only approved fields and preserves measured zero health', () => {
  assert.deepEqual(snapshot({}), {schema_version:1,sequence:4,source_state:'available',
    player_health_pct:0,ship_shield_pct:null,ship_state:'landed'});
  assert.equal(snapshot({landed_flag:null}).ship_state,null);
  assert.equal(snapshot({landed_flag:false}).ship_state,'in_flight');
  assert.equal(snapshot({movement_state:'on_foot'}).ship_state,'on_foot');
});

test('converts reported ship shield ratios while keeping missing and on-foot readings unknown', () => {
  assert.equal(snapshot({shield_level_raw:0.625}).ship_shield_pct,62.5);
  assert.equal(snapshot({shield_level_raw:0}).ship_shield_pct,0);
  assert.equal(snapshot({shield_level_raw:1.01}).ship_shield_pct,null);
  assert.equal(snapshot({shield_level_raw:1,movement_state:'on_foot'}).ship_shield_pct,null);
  assert.equal(snapshot({shield_level_raw:1,source_state:'unavailable'}).ship_shield_pct,null);
});

test('an unavailable feed clears every reading; the protocol validates the result', () => {
  assert.deepEqual(snapshot({source_state:'unavailable'}), {schema_version:1,sequence:4,
    source_state:'unavailable',player_health_pct:null,ship_shield_pct:null,ship_state:null});
  assert.throws(() => encodeGameSnapshot(frame,0));
});

test('cockpit consent schema allows readings and discards private preview fields', () => {
  const data = JSON.parse(encodeCockpitSnapshot({...frame,ship_speed_raw:0,crew_role:'pilot',seat:'private',
    annunciators:{shields:'off'},ship_model:'Test ship',location_names:['private']},1));
  assert.equal(data.schema_version,2);
  assert.equal(data.ship_speed_raw,0);
  assert.equal(data.warning_shields,'off');
  assert.equal(data.ship_model,'Test ship');
  assert.equal(data.client_fps,null);
  assert.equal(Object.hasOwn(data,'location_names'),false);
  assert.equal(Object.hasOwn(data,'seat'),false);
  assert.equal(JSON.parse(encodeCockpitSnapshot({...frame,source_state:'unavailable'},1)).crew_role,null);
});

test('carries individual shield percentages in game order and clears them off ship', async () => {
  const {default: schema}=await import('../protocol/cockpit.cjs');
  const rawFaces=[0,0.625,NaN,1];
  const payload=JSON.parse(encodeCockpitSnapshot({...frame,shield_faces_raw:rawFaces},1));
  assert.deepEqual(payload.shield_faces_pct,[0,62.5,null,100]);
  assert.equal(Object.hasOwn(payload,'shield_faces_raw'),false);
  for(const movement_state of ['on_foot','eva']){
    assert.equal(JSON.parse(encodeCockpitSnapshot({...frame,movement_state,shield_faces_raw:rawFaces},1)).shield_faces_pct,null);
  }
  assert.equal(JSON.parse(encodeCockpitSnapshot({...frame,shield_faces_raw:Array(9).fill(1)},1)).shield_faces_pct,null);
  delete payload.shield_faces_pct;
  assert.deepEqual(schema.parseCockpit(Buffer.from(JSON.stringify(payload))),payload);
});

test('shares only a recognized short location, and accepts older v2 clients', async () => {
  const {default: schema}=await import('../protocol/cockpit.cjs');
  const station=schema.shortLocation([{displayName:'Pyro System'},{id:'rr_p2_l4'},{displayName:'Hangar 7'}]);
  assert.equal(station,'Checkmate, Pyro');
  assert.equal(schema.shortLocation([{displayName:'Pyro'},{id:'unknown'}]),'Pyro');
  assert.equal(schema.shortLocation([{id:'ship_instance_12345'}]),null);
  const data=JSON.parse(encodeCockpitSnapshot({...frame,location_label:station},1));
  assert.equal(data.location_label,station);
  assert.throws(()=>schema.parseCockpit(Buffer.from(JSON.stringify({...data,location_label:'private'}))));
  delete data.location_label;
  assert.deepEqual(schema.parseCockpit(Buffer.from(JSON.stringify(data))),data);
});

test('downed and dead use ordered events and clear on recovery or seat entry',async()=>{
  const {actorSignal}=await import('../preview/snapshot.mjs');
  const event=(previous,events,now,movement_state='on_foot')=>actorSignal(previous,{actor_events:events,movement_state},now);
  const down=event(null,['downed'],100);
  assert.equal(event(down,[],5000).state,'downed');
  const dead=event(down,['dead'],5100);
  assert.equal(dead.state,'dead');
  assert.equal(event(dead,['downed'],5150).state,'dead');
  assert.equal(event(dead,['respawn','downed'],5200).state,'downed');
  const seatedDeath=event(null,['dead'],200,'seated');
  assert.equal(event(seatedDeath,[],500,'seated').state,'dead');
  assert.equal(event(dead,['respawn'],5200),null);
  assert.equal(event(down,[],60100).state,'downed');
  assert.equal(event(down,[],200,'seated').state,'downed');
  assert.equal(event(down,['enter_seat'],200,'seated'),null);
  assert.equal(event(null,['downed','dead','spawn'],20),null);
});

test('casualty transitions wake the sender before the next ordinary sample and stay ordered',async()=>{
  const {actorSignal,createCockpitCadence}=await import('../preview/snapshot.mjs');
  const cadence=createCockpitCadence(5000);
  assert.equal(await cadence.next(),undefined);
  const next=cadence.next();
  const frame={source_state:'available',movement_state:'seated',actor_events:['downed','downed','dead','respawn']};
  assert.equal(actorSignal(null,frame,100,state=>cadence.enqueue({...frame,actor_status:state})),null);
  const abort=AbortSignal.timeout(500);
  const result=await Promise.race([next,new Promise((_,reject)=>abort.addEventListener('abort',()=>reject(abort.reason),{once:true}))]);
  assert.equal(result.actor_status,'downed');
  assert.equal((await cadence.next()).actor_status,'dead');
  assert.equal((await cadence.next()).actor_status,null);
});

test('zero health wakes the sender without guessing a downed or death state',async()=>{
  const {createCockpitCadence,queueCasualtyFrame}=await import('../preview/snapshot.mjs');
  const cadence=createCockpitCadence(5000);
  assert.equal(await cadence.next(),undefined);
  const next=cadence.next();
  const frame={source_state:'available',player_health_pct:0,movement_state:'on_foot'};
  const capture=queueCasualtyFrame({health:35},frame,100,cadence);
  assert.equal(capture.signal,null);
  const abort=AbortSignal.timeout(500);
  const result=await Promise.race([next,new Promise((_,reject)=>abort.addEventListener('abort',()=>reject(abort.reason),{once:true}))]);
  assert.deepEqual(result,{...frame,actor_status:null});
  const recovery=cadence.next();
  const absent=queueCasualtyFrame({...capture,signal:{state:'downed',at:100}}, {...frame,player_health_pct:null},150,cadence);
  const healthy={...frame,player_health_pct:100};
  assert.equal(queueCasualtyFrame(absent,healthy,200,cadence).signal,null);
  assert.deepEqual(await recovery,{...healthy,actor_status:null});
});

test('a respawn closes an unresolved down even when the death event was missed',async()=>{
  const {queueCasualtyFrame}=await import('../preview/snapshot.mjs');
  const deadFrame={source_state:'available',player_health_pct:0};
  const healthy={source_state:'available',player_health_pct:100,actor_events:['respawn']};
  for(const actor_events of [[],['downed'],['dead']]){
    const sent=[];
    const cadence={enqueue:frame=>sent.push(frame.actor_status)};
    const casualty=queueCasualtyFrame({}, {...deadFrame,actor_events},100,cadence);
    const recovered=queueCasualtyFrame(casualty,healthy,90000,cadence);
    queueCasualtyFrame(recovered,healthy,90050,cadence);
    assert.deepEqual(sent,[actor_events[0] ?? null,...(actor_events[0]==='dead'?[]:['dead']),null]);
    assert.equal(recovered.signal,null);
  }
  const emitted=[];
  queueCasualtyFrame({},healthy,200,{enqueue:frame=>emitted.push(frame.actor_status)});
  assert.deepEqual(emitted,[]);
});

test('a downed actor removed from the same game mode reports death before respawn',async()=>{
  const {queueCasualtyFrame,encodeCockpitSnapshot}=await import('../preview/snapshot.mjs');
  const active={source_state:'available',game_state:'in_game',game_mode:'SC_Default',actor_present:true,player_health_pct:0};
  const missingActor={...active,actor_present:false,player_health_pct:null};
  const sent=[];
  const cadence={enqueue:frame=>sent.push(frame)};
  const injured=queueCasualtyFrame({},active,100,cadence);
  const initialGap=queueCasualtyFrame(injured,missingActor,250,cadence);
  const actorReturned=queueCasualtyFrame(initialGap,active,600,cadence);
  assert.equal(actorReturned.actorMissingAt,null);
  const started=queueCasualtyFrame(actorReturned,missingActor,700,cadence);
  const stillMissing=queueCasualtyFrame(started,missingActor,1299,cadence);
  assert.equal(sent.length,1);
  const dead=queueCasualtyFrame(stillMissing,missingActor,1300,cadence);
  assert.equal(dead.signal.state,'dead');
  const snapshot=JSON.parse(encodeCockpitSnapshot(sent[1],2));
  assert.equal(snapshot.actor_status,'dead');
  for (const localField of ['actor_present','game_state','game_mode']) {
    assert.equal(Object.hasOwn(snapshot,localField),false);
  }
  const recovered=queueCasualtyFrame(dead,{...active,player_health_pct:100},1500,cadence);
  assert.equal(recovered.signal,null);
  const nextDown=queueCasualtyFrame(recovered,active,1750,cadence);
  const nextLoad={...missingActor,game_state:'loading'};
  const nextMissing=queueCasualtyFrame(nextDown,nextLoad,2000,cadence);
  assert.equal(queueCasualtyFrame(nextMissing,nextLoad,2600,cadence).signal.state,'dead');
  assert.deepEqual(sent.map(frame=>frame.actor_status),[null,'dead',null,null,'dead']);
});

test('revival, a brief gap, menu exit and mode changes do not become death',async()=>{
  const {queueCasualtyFrame}=await import('../preview/snapshot.mjs');
  const active={source_state:'available',game_state:'in_game',game_mode:'SC_Default',actor_present:true,player_health_pct:0};
  const sent=[];
  const cadence={enqueue:frame=>sent.push(frame.actor_status)};
  const injured=queueCasualtyFrame({},active,100,cadence);
  const gap={...active,actor_present:false,player_health_pct:null};
  const noActor=queueCasualtyFrame(injured,gap,400,cadence);
  queueCasualtyFrame(noActor,gap,850,cadence);
  const modeChange=queueCasualtyFrame(injured,{...gap,game_state:'loading',game_mode:'EA_Duel'},900,cadence);
  assert.equal(modeChange.actorMissingAt,null);
  const exited=queueCasualtyFrame(injured,{...gap,game_state:'front_end',game_mode:null},1100,cadence);
  const reentry=queueCasualtyFrame(exited,{...gap,game_state:'loading'},1500,cadence);
  assert.equal(reentry.actorMissingAt,null);
  const recovered=queueCasualtyFrame(noActor,{...active,player_health_pct:42},1800,cadence);
  assert.equal(recovered.signal,null);
  assert.equal(sent.includes('dead'),false);
});

test('quantum origin stays fixed until the jump ends and the next jump captures a new origin',async()=>{
  const {trackQuantum,encodeCockpitSnapshot}=await import('../preview/snapshot.mjs');
  const seated={source_state:'available',movement_state:'seated'};
  const before={...seated,location_path:'Stanton › Crusader › Orison'};
  const destination={...seated,location_path:'Stanton › microTech › New Babbage'};
  const travel={...destination,local_quantum_destination:'microTech',
    quantum_travel:{state:'traveling',eta_seconds:73,remaining_distance_m:1400000000}};
  const departure=trackQuantum({},before,100);
  const first=trackQuantum(departure,travel,200);
  assert.equal(first.reading.quantum_origin,'Orison');
  assert.equal(first.reading.quantum_destination,'microTech');
  const final=trackQuantum(first,{...travel,local_quantum_destination:null,
    quantum_travel:{state:'traveling',eta_seconds:0,remaining_distance_m:0}},250);
  assert.deepEqual(final.reading,{quantum_state:'traveling',quantum_origin:'Orison',quantum_destination:'microTech',
    quantum_eta_seconds:0,quantum_remaining_m:0});
  assert.deepEqual(trackQuantum(final,destination,400),final);
  const ended=trackQuantum(final,{...destination,quantum_travel:{state:'cooldown'}},500);
  assert.equal(ended.reading,undefined);
  assert.equal(trackQuantum(ended,travel,600).reading.quantum_origin,'New Babbage');
  assert.equal(trackQuantum({},travel,600).reading.quantum_origin,null);
  const shared=JSON.parse(encodeCockpitSnapshot({...travel,...first.reading},1));
  assert.equal(shared.quantum_remaining_m,1400000000);
  assert.equal(shared.quantum_origin,'Orison');
  assert.equal(Object.hasOwn(shared,'quantum_travel'),false);
  assert.equal(JSON.parse(encodeCockpitSnapshot({...destination,...ended.reading},2)).quantum_state,null);
});

test('quantum destination survives the aligning-to-travel handoff without reusing an abandoned target',async()=>{
  const {trackQuantum,encodeCockpitSnapshot}=await import('../preview/snapshot.mjs');
  const active={source_state:'available',movement_state:'seated',location_path:'Stanton › microTech'};
  const aligning={...active,local_quantum_destination:'Everus Harbor',local_quantum_destination_id:'known',
    quantum_travel:{state:'aligning'}};
  const traveling={...active,quantum_travel:{state:'traveling',eta_seconds:95}};
  const prepared=trackQuantum({},aligning,100);
  const trip=trackQuantum(prepared,traveling,200);
  assert.equal(trip.reading.quantum_destination,'Everus Harbor');
  const delta=JSON.parse(encodeCockpitSnapshot({...traveling,...trip.reading},1));
  assert.equal(delta.quantum_destination,'Everus Harbor');
  assert.equal(Object.hasOwn(delta,'local_quantum_destination_id'),false);
  assert.equal(trackQuantum(prepared,{...traveling,local_quantum_destination_id:'different'},200).reading.quantum_destination,null);
  assert.equal(trackQuantum(prepared,traveling,20000).reading.quantum_destination,null);
  const abandoned=trackQuantum(prepared,{...active,quantum_travel:{state:'idle'}},300);
  assert.equal(trackQuantum(abandoned,traveling,400).reading.quantum_destination,null);
});

test('quantum tracker carries a raw target into travel when alignment has only an ID',async()=>{
  const {trackQuantum,encodeCockpitSnapshot}=await import('../preview/snapshot.mjs');
  const frame={source_state:'available',movement_state:'seated'};
  const prepared=trackQuantum({}, {...frame,quantum_travel:{state:'aligning'},local_quantum_destination_id:'rr_hur_l1'},100);
  const trip=trackQuantum(prepared,{...frame,quantum_travel:{state:'traveling'}},200);
  assert.equal(trip.destinationId,'rr_hur_l1');
  assert.equal(trip.startedAt,200);
  assert.equal(trip.reading.quantum_destination,null);
  const shared=JSON.parse(encodeCockpitSnapshot({...frame,...trip.reading,quantum_destination:trip.destinationId},1));
  assert.equal(shared.quantum_destination,'rr_hur_l1');
  assert.equal(Object.hasOwn(shared,'local_quantum_target_id'),false);
});

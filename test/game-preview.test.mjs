import assert from 'node:assert/strict';
import {test} from 'node:test';
import {spawnSync} from 'node:child_process';

test('5.0 refuses missing or malformed passphrases before streaming', () => {
  for (const [args,input] of [[[], ''], [['--passphrase-stdin'], '\n'], [['--passphrase-stdin'], ' invalid-example\n']]) {
    const result=spawnSync(process.execPath,['preview/game.mjs',...args,'--stream-cockpit'],{input,encoding:'utf8',timeout:5000});
    assert.equal(result.status,24);
    assert.equal(result.stdout,'');
    assert.match(result.stderr,/passphrase/);
    assert.doesNotMatch(result.stderr,/invalid-example/);
  }
});
import {previewFrame} from '../preview/frame.mjs';
import {encodeCockpitSnapshot,escapePipeJson} from '../preview/snapshot.mjs';

test('proto3 zeroes are readings when their containing record exists', () => {
  // SDK tags: actor vitals with max 100, vehicle flight instruments with only optional quantum fuel.
  const frame = previewFrame(Buffer.from(
    '32090a070a05150000c8421a0b120942071a051d00000000','hex'));
  const shared = JSON.parse(encodeCockpitSnapshot(frame,1));
  assert.equal(shared.player_health_pct,0);
  assert.deepEqual([shared.ship_speed_raw,shared.hydrogen_fuel_pct,shared.quantum_fuel_raw,
    shared.heading_raw,shared.vertical_speed_raw,shared.radar_altitude_raw],[0,0,0,0,0,0]);
  assert.equal(shared.altitude_raw,null);
  assert.equal(shared.boost_reserve_pct,null);
  const absent = previewFrame(Buffer.alloc(0));
  assert.deepEqual([absent.health_current,absent.ship_speed_raw,absent.hydrogen_fuel_pct],[null,null,null]);
});

test('reads the SDK loading state and actor presence for local casualty detection', () => {
  const game=Buffer.from('4a0e08021a0a53435f44656661756c74','hex');
  const loading=previewFrame(game);
  assert.equal(loading.game_state,'loading');
  assert.equal(loading.game_mode,'SC_Default');
  assert.equal(loading.actor_present,false);
  assert.equal(previewFrame(Buffer.concat([game,Buffer.from('3200','hex')])).actor_present,true);
});

test('prefers the SDK display name and retains the class ID for log matching and upload fallback', () => {
  function message(tag,body) {return Buffer.concat([Buffer.from([tag*8+2,body.length]),body]);}
  for (const name of ['RSI Perseus','Vaisseau étoilé']) {
    const state = Buffer.concat([message(1,Buffer.from(name)),message(2,Buffer.from('RSI_Perseus'))]);
    const frame = previewFrame(message(3,message(2,state)));
    assert.equal(frame.ship_model,name);
    assert.equal(frame.ship_class,'RSI_Perseus');
    assert.equal(JSON.parse(encodeCockpitSnapshot(frame,1)).ship_model,name==='RSI Perseus' ? name : 'RSI_Perseus');
  }
});

test('ignores game food, water and oxygen gauges', () => {
  const frame=previewFrame(Buffer.from('321c0a1a1205150000c8421a05150000c842220a0d00004842150000c842','hex'));
  const reading=JSON.parse(encodeCockpitSnapshot(frame,1));
  for (const key of ['food_pct','hydration_pct','oxygen_pct']) {
    assert.equal(Object.hasOwn(frame,key),false);
    assert.equal(Object.hasOwn(reading,key),false);
  }
  assert.equal(reading.player_health_pct,null);
});

test('reads health and preserves a low raw shield value without inferring units', () => {
  // Actor/vitals/gauge (75,100), vehicle/state/shields (0.5).
  const frame = Buffer.from('320e0a0c0a0a0d00009642150000c8421a09120752050d0000003f','hex');
  assert.deepEqual(previewFrame(frame), {
    location_label:null, location_names:null, crew_role:null, seat:null, operator_mode:null, ship_model:null, manufacturer:null,
    master_mode:null, landing_gear:null, vtol:null, altitude_raw:null, shield_faces_raw:null,
    quantum_travel:null, annunciators:null, actor_events:null, client_fps:null, server_fps:null, ping_ms:null,
    source_state:'available', health_current:75, health_maximum:100,
    player_health_pct:75, movement_state:null, hydrogen_fuel_raw:null, hydrogen_fuel_pct:null, quantum_fuel_raw:null, ship_speed_raw:null, heading_raw:null, boost_engaged:null, boost_reserve_raw:null, boost_reserve_pct:null, g_load_raw:null, vertical_speed_raw:null, radar_altitude_raw:null, vehicle_health_raw:null, coupled_enabled:null, coupled_active:null, flight_state_present:false, shield_generators_powered:null, shield_emitters_powered:null, shield_level_record_present:true, shield_level_raw:0.5, landed_flag:null
  });
});

test('absent values remain unknown and unrelated fields stay out of the output', () => {
  const missing = previewFrame(Buffer.from('32090a070a050d00000000','hex'));
  assert.equal(missing.health_current,0);
  assert.equal(missing.health_maximum,null);
  assert.equal(missing.player_health_pct,null);
  assert.deepEqual(previewFrame(Buffer.from('22030a0178','hex')),previewFrame(Buffer.alloc(0)));
  assert.equal(previewFrame(Buffer.from('1a08120642040a020800','hex')).landed_flag,false);
  assert.throws(() => previewFrame(Buffer.from('320e0a','hex')));
});

test('distinguishes an omitted landed flag in a flight record from a missing record', () => {
  const present = previewFrame(Buffer.from('1a06120442020a00','hex'));
  assert.equal(present.flight_state_present,true);
  assert.equal(present.landed_flag,false);
  assert.equal(previewFrame(Buffer.alloc(0)).flight_state_present,false);
});

test('decodes omitted 5.0 landed and boost flags only when their parent records exist', () => {
  // Vehicle/state has a 5.0 master mode, flight state with gear, and a boost record with reserve.
  const marked = previewFrame(Buffer.from('1a151213420d0a0210011a072a051d0000803f62020802','hex'));
  assert.equal(marked.landed_flag,false);
  assert.equal(marked.boost_engaged,false);
  const missing = previewFrame(Buffer.from('1a06120462020802','hex'));
  assert.equal(missing.landed_flag,null);
  assert.equal(missing.boost_engaged,null);
});

test('shield power is independent of charge and omitted power bits stay unknown', () => {
  const frame = previewFrame(Buffer.from('1a0612044a024001','hex'));
  assert.equal(frame.shield_generators_powered,true);
  assert.equal(frame.shield_emitters_powered,null);
  assert.equal(frame.shield_level_raw,null);
  assert.equal(frame.shield_level_record_present,false);
});

test('uses protobuf zero for shield level only when the shield message is present', () => {
  assert.equal(previewFrame(Buffer.from('1a0412025200','hex')).shield_level_raw,0);
  assert.equal(previewFrame(Buffer.alloc(0)).shield_level_raw,null);
});

test('vehicle health retains its raw scale and distinguishes explicit zero from absence', () => {
  for (const [wire, expected] of [['00000000',0],['0000003f',0.5],['0000a042',80]]) {
    const frame = previewFrame(Buffer.from('1a0712055d' + wire,'hex'));
    assert.equal(frame.vehicle_health_raw,expected);
    assert.equal(frame.player_health_pct,null);
  }
});

test('maps movement states and preserves a reported radar altitude of zero', () => {
  for (const [wire, expected] of [['01','on_foot'],['02','eva'],['03','seated'],['00',null],['04',null]]) {
    assert.equal(previewFrame(Buffer.from('3204120208' + wire,'hex')).movement_state,expected);
  }
  const prefix = '1a0b120942071a053d';
  assert.equal(previewFrame(Buffer.from(prefix+'00000000','hex')).radar_altitude_raw,0);
  assert.equal(previewFrame(Buffer.from(prefix+'0000c841','hex')).radar_altitude_raw,25);
  assert.equal(previewFrame(Buffer.from(prefix+'ffff7f7f','hex')).radar_altitude_raw,null);
});

test('keeps hydrogen fuel in reported units, including zero', () => {
  const prefix = '1a0b120942071a0515';
  for (const [wire, expected] of [['00000000',0],['0000003f',0.5],['00004842',50]]) {
    const frame = previewFrame(Buffer.from(prefix + wire,'hex'));
    assert.equal(frame.hydrogen_fuel_raw,expected);
    assert.equal(frame.hydrogen_fuel_pct,expected <= 1 ? expected * 100 : null);
  }
});

test('reads quantum fuel independently of hydrogen', () => {
  const frame = previewFrame(Buffer.from('1a0b120942071a051d0000403f','hex'));
  assert.equal(frame.quantum_fuel_raw,0.75);
  assert.equal(frame.hydrogen_fuel_pct,0);
});

test('reads ship speed including an explicit stationary value', () => {
  const prefix = '1a0b120942071a050d';
  for (const [wire, expected] of [['00000000',0],['00002042',40]]) {
    assert.equal(previewFrame(Buffer.from(prefix + wire,'hex')).ship_speed_raw,expected);
  }
});

test('reads heading independently of speed, including explicit north', () => {
  const prefix = '1a0b120942071a0555';
  for (const [wire, expected] of [['00000000',0],['0000b442',90]]) {
    const frame = previewFrame(Buffer.from(prefix + wire,'hex'));
    assert.equal(frame.heading_raw,expected);
    assert.equal(frame.ship_speed_raw,0);
  }
});

test('preserves signed vertical speed, including explicit zero', () => {
  const prefix = '1a0b120942071a0545';
  for (const [wire, expected] of [['000020c1',-10],['00000000',0],['00002041',10]]) {
    assert.equal(previewFrame(Buffer.from(prefix + wire,'hex')).vertical_speed_raw,expected);
  }
});

test('reads boost engagement and raw reserve independently', () => {
  const active = previewFrame(Buffer.from('1a0f120d420b1a092a0708011d0000003f','hex'));
  assert.equal(active.boost_engaged,true);
  assert.equal(active.boost_reserve_raw,0.5);
  assert.equal(active.boost_reserve_pct,50);
  const empty = previewFrame(Buffer.from('1a0d120b42091a072a051d00000000','hex'));
  assert.equal(empty.boost_engaged,false);
  assert.equal(empty.boost_reserve_raw,0);
  assert.equal(empty.boost_reserve_pct,0);
});

test('reads current G-meter value independently of the maximum', () => {
  const frame = previewFrame(Buffer.from('1a0d120b42091a0722050d0000c03f','hex'));
  assert.equal(frame.g_load_raw,1.5);
  const maxOnly = previewFrame(Buffer.from('1a0d120b42091a072205150000c03f','hex'));
  assert.equal(maxOnly.g_load_raw,0);
});

test('keeps coupled mode availability separate from an omitted or explicit active flag', () => {
  const enabledOnly = previewFrame(Buffer.from('1a0a1208420612040a020801','hex'));
  assert.equal(enabledOnly.coupled_enabled,true);
  assert.equal(enabledOnly.coupled_active,null);
  const inactive = previewFrame(Buffer.from('1a0c120a420812060a0408011000','hex'));
  assert.equal(inactive.coupled_active,false);
});

test('reads crew, events, warning lights, shield faces, travel and diagnostics together', () => {
  // Small wire messages keep fixture field numbers independent of the preview projection.
  const msg = (tag, ...parts) => {
    const body = Buffer.concat(parts);
    return Buffer.concat([Buffer.from([tag * 8 + 2,body.length]),body]);
  };
  const data = hex => Buffer.from(hex,'hex');
  const frame = previewFrame(Buffer.concat([
    msg(6,msg(2,data('10031a03454e472803'))),
    msg(5,msg(1,data('0806'))),
    msg(3,msg(2,msg(2,Buffer.from('Test')),msg(3,Buffer.from('Maker')),msg(7,data('0803')),
      msg(8,msg(1,data('10031801')),msg(3,data('350000c842'))),
      msg(10,msg(2,data('000000000000803f'))),msg(12,data('0802')),msg(13,data('0804150000003f')))),
    msg(9,msg(5,data('0d00007042'),msg(7,data('0d00002042')),msg(8,data('0d0000f041'))))
  ]));
  assert.deepEqual([frame.crew_role,frame.seat,frame.operator_mode],['crew','ENG','combat']);
  assert.deepEqual([frame.ship_model,frame.manufacturer,frame.master_mode],['Test','Maker','scm']);
  assert.deepEqual([frame.landing_gear,frame.vtol,frame.altitude_raw],['deployed','retracted',100]);
  assert.deepEqual(frame.shield_faces_raw,[0,1]);
  assert.deepEqual(frame.annunciators,{power:'minor_flashing'});
  assert.deepEqual(frame.actor_events,['downed']);
  assert.equal(frame.quantum_travel.state,'traveling');
  assert.equal(frame.quantum_travel.spool_raw,0.5);
  assert.deepEqual([frame.client_fps,frame.server_fps,frame.ping_ms],[null,30,null]);
});

test('shows place display names in game order and omits ID-only entries', () => {
  const names = Buffer.from('3215121332110a031201410a030a01490a051203487562','hex');
  assert.deepEqual(previewFrame(names).location_names,['A','Hub']);
  const extended=Buffer.from('321e121c321a0a031201410a030a01490a051203487562120512034c61771801','hex');
  const shared=JSON.parse(encodeCockpitSnapshot(previewFrame(extended),1));
  assert.equal(shared.location_path,'A \u203a Hub');
  const result=escapePipeJson(JSON.stringify({...shared,location_jurisdiction:'Port Étoile'}));
  assert.equal(Buffer.from(result,'utf8').equals(Buffer.from(result,'ascii')),true);
  assert.equal(JSON.parse(result).location_path,shared.location_path);
  assert.equal(JSON.parse(result).location_jurisdiction,'Port Étoile');
  assert.equal(shared.location_jurisdiction,'Law');
  assert.equal(shared.location_armistice,true);
  assert.equal(Object.hasOwn(shared,'location_names'),false);
  const idOnly = Buffer.from('3209120732050a030a0149','hex');
  assert.equal(previewFrame(idOnly).location_names,null);
  assert.equal(JSON.parse(encodeCockpitSnapshot(previewFrame(idOnly),1)).location_path,null);
});

test('shares a mining base name containing a hash for both location and quantum travel', async()=>{
  const {trackQuantum}=await import('../preview/snapshot.mjs');
  const message=(tag,body)=>Buffer.concat([Buffer.from([tag*8+2,body.length]),body]);
  const name='Mining Base #5U5-TLC';
  const namedPlace=label=>message(2,Buffer.from(label,'utf8'));
  const hierarchy=Buffer.concat([message(1,namedPlace('Stanton')),message(1,namedPlace(name))]);
  const actor=message(6,message(2,message(6,hierarchy)));
  const jump=message(3,message(2,message(13,Buffer.concat([Buffer.from([8,4]),message(4,namedPlace(name))]))));
  const frame=previewFrame(Buffer.concat([actor,jump]));
  assert.equal(frame.location_path,'Stanton › '+name);
  const quantum=trackQuantum({},frame,0);
  const shared=JSON.parse(encodeCockpitSnapshot({...frame,...quantum.reading},1));
  assert.equal(shared.quantum_destination,name);
  assert.equal(shared.location_path,'Stanton › '+name);
});

test('quantum log fallback accepts fresh names or raw IDs and rejects mismatched targets',async()=>{
  const {travelFromLog,quantumDestinationFromLog}=await import('../preview/location-log.mjs');
  const time=Date.parse('2026-12-18T22:33:38.640Z');
  const line=(target)=>'<2026-12-18T22:33:38.640Z> [Notice] <Player Selected Quantum Target - Local> [ItemNavigation][CL][1] | NOT AUTH | TestShip_42[42]|CSCItemNavigation::OnPlayerSelectedQuantumTarget|Player has selected point '+target+' as their destination, routing locally ';
  const known=travelFromLog([line('RR_HUR_L1')],time-10000,'TestShip',time);
  assert.equal(quantumDestinationFromLog(known,time+1000),'HUR-L1 Green Glade Station');
  assert.equal(quantumDestinationFromLog(known,time+40000),null);
  const numeric=travelFromLog([line('901754228571')],time-10000,'TestShip',time);
  assert.equal(quantumDestinationFromLog(numeric,time),'901754228571');
  assert.equal(quantumDestinationFromLog(numeric,time,'other_point'),null);
  assert.equal(quantumDestinationFromLog(known,time,'RR_HUR_L1'),'HUR-L1 Green Glade Station');
  assert.equal(quantumDestinationFromLog(known,null),null);
});

test('SDK GameDebugInfo exposes only valid shard labels and clears both on disconnect',()=>{
  const message=(tag,...parts)=>{
    const buf=Buffer.concat(parts);
    return Buffer.concat([Buffer.from([tag*8+2,buf.length]),buf]);
  };
  const debug=(id,name)=>previewFrame(message(9,message(5,message(10,Buffer.from(id)),message(11,Buffer.from(name)))));
  const upload=frame=>JSON.parse(encodeCockpitSnapshot(frame,1));
  const current=upload(debug('abc-123','pub_use1b_13165446_380'));
  assert.equal(current.shard_id,'abc-123');
  assert.equal(current.shard_name,'pub_use1b_13165446_380');
  assert.equal(upload(debug('abc-123','')).shard_id,'abc-123');
  for(const frame of [debug('a\nb','<invalid>'),previewFrame(Buffer.alloc(0)),{...current,source_state:'unavailable'}]){
    const sample=upload(frame);
    assert.equal(sample.shard_name,null);
    assert.equal(sample.shard_id,null);
  }
});

import {createInterface} from 'node:readline';
import {encodeGameSnapshot,encodeCockpitSnapshot,ratioToPercent,escapePipeJson,createCockpitCadence,queueCasualtyFrame,trackQuantum} from './snapshot.mjs';
import grpc from '@grpc/grpc-js';
import {previewFrame} from './frame.mjs';
import {withLogLocation,quantumDestinationFromLog} from './location-log.mjs';

const client = new grpc.Client('127.0.0.1:2942',grpc.credentials.createInsecure(),{
  'grpc.enable_http_proxy': 0,
  'grpc.max_receive_message_length': 256 * 1024,
  'grpc.enable_retries': 0
});
let passphrase = '';
const stdinPassphrase = process.argv[2] === '--passphrase-stdin';
if (stdinPassphrase) process.argv.splice(2,1);
const requests = stdinPassphrase || process.argv[2] === '--stream-cockpit'
  ? createInterface({input:process.stdin}) : null;
const lines = requests?.[Symbol.asyncIterator]();

function isAuthError(error) {
  return error?.code === grpc.status.UNAUTHENTICATED || error?.code === grpc.status.PERMISSION_DENIED;
}

function subscribe(deadline, decode = bytes => previewFrame(bytes,false,Boolean(passphrase))) {
  const metadata = new grpc.Metadata();
  if (passphrase) metadata.set('authorization','Bearer '+passphrase);
  return client.makeServerStreamRequest(
    '/sc.game.telemetry.v1.GameTelemetryService/TelemetryStream',
    () => Buffer.alloc(0), decode, {}, metadata, {deadline}
  );
}

function readFrame() {
  return new Promise(resolve => {
    const stream = subscribe(Date.now()+5000);
    stream.once('data', frame => {
      resolve(frame);
      stream.cancel();
    });
    stream.once('end', () => resolve({source_state:'unavailable',reason:'stream_ended'}));
    stream.on('error', error => {
      const reason = error.code === grpc.status.UNAVAILABLE ? 'feed_unavailable'
        : error.code === grpc.status.DEADLINE_EXCEEDED ? 'no_frame_within_5_seconds'
        : isAuthError(error) ? 'game_passphrase_required_or_rejected' : 'could_not_read_frame';
      resolve({source_state:'unavailable',reason});
    });
  });
}

// Every received frame is inspected. Only the baseline, changes and actor events are printed.
async function watchDamage(seconds) {
  const stream = subscribe(Date.now()+seconds*1000);
  let previous, frames=0, hullFrames=0;
  try {
    for await (const frame of stream) {
      frames++;
      if (frame.vehicle_health_raw !== null) hullFrames++;
      const current = {
        ship:frame.ship_model, hull_raw:frame.vehicle_health_raw,
        shield_raw:frame.shield_level_raw, shield_faces_raw:frame.shield_faces_raw
      };
      for (const key of ['hit','thrust','power','weapons','shields','cooling','quantum','radar','missile']) {
        current['warning_'+key] = frame.annunciators?.[key] ?? null;
      }
      const changes = previous ? Object.fromEntries(Object.entries(current)
        .filter(([key,value]) => JSON.stringify(value)!==JSON.stringify(previous[key]))) : current;
      const events = frame.actor_events ?? [];
      if (Object.keys(changes).length || events.length) {
        console.log(JSON.stringify({time:new Date().toISOString(),type:previous?'update':'baseline',...changes,
          ...(events.length ? {actor_events:events} : {})}));
      }
      previous = current;
    }
  } catch (error) {
    if (error.code !== grpc.status.DEADLINE_EXCEEDED) {
      console.error('Damage watch ended:',grpc.status[error.code] ?? 'read_error');
      process.exitCode=1;
    }
  } finally {
    stream.cancel();
    console.log(JSON.stringify({type:'summary',frames,hull_frames:hullFrames}));
    if (!frames) { console.error('No game telemetry frames received.'); process.exitCode=1; }
  }
}

async function checkLocation(seconds) {
  const counts = {frames:0, no_actor_state:0, no_location:0, empty_hierarchy:0, unrecognized:0, resolved:0};
  const observations = new Map();
  const stream = subscribe(Date.now()+seconds*1000, bytes => previewFrame(bytes,true,Boolean(passphrase)));
  let ended = 'sample_complete';
  try {
    for await (const frame of stream) {
      counts.frames++;
      const details = frame.location_details;
      if (!details.actor_state_present) counts.no_actor_state++;
      else if (!details.location_present) counts.no_location++;
      else if (!details.places.length) counts.empty_hierarchy++;
      else {
        counts[frame.location_label ? 'resolved' : 'unrecognized']++;
        const item = {label:frame.location_label,places:details.places};
        const key = JSON.stringify(item);
        if (observations.size < 12 && !observations.has(key)) observations.set(key,item);
      }
    }
  } catch(error) {
    if (error.code !== grpc.status.DEADLINE_EXCEEDED) ended = grpc.status[error.code] ?? 'read_error';
  }
  console.log(JSON.stringify({counts,ended,observations:[...observations.values()]},null,2));
}

function localTravel(frame) {
  const quantum = frame.quantum_travel;
  return quantum && quantum.state && quantum.state !== 'off' ? {
    ...frame.local_travel, state:quantum.state,
    target:frame.local_quantum_destination ?? frame.local_travel?.target ?? null,
    spool_pct:ratioToPercent(quantum.spool_raw),
    calibration_pct:ratioToPercent(quantum.calibration_raw),
    eta_seconds:quantum.eta_seconds
  } : frame.local_travel ?? null;
}

async function serveCockpit(includeLocalPreview) {
  let stream, retry, latest, received, onFirstFrame, authRejected;
  let casualty={}, quantum={};
  const cadence=createCockpitCadence();
  const firstFrame=new Promise(resolve=>{onFirstFrame=resolve;});
  function reset() { latest=null; casualty={}; quantum={}; }
  function connect() {
    stream=subscribe(Infinity);
    stream.on('data',frame=>{
      const now=performance.now();
      if (now-received>6000) reset();
      received=now;
      const wasTraveling=Boolean(quantum.reading);
      quantum=trackQuantum(quantum,frame,now);
      latest={...frame,...quantum.reading,local_quantum_started_at:quantum.startedAt,local_quantum_target_id:quantum.destinationId};
      casualty=queueCasualtyFrame(casualty,latest,now,cadence);
      if (wasTraveling!==Boolean(quantum.reading)) {
        cadence.enqueue({...latest,actor_status:casualty.signal?.state ?? null});
      }
      onFirstFrame();
    });
    let ended=false;
    function disconnected(error) {
      if (ended) return;
      ended=true; reset();
      authRejected=isAuthError(error);
      if (authRejected) onFirstFrame();
      else retry=setTimeout(connect,1000);
    }
    stream.once('error',disconnected);
    stream.once('end',disconnected);
  }
  connect();
  try {
    for await (const line of { [Symbol.asyncIterator]: () => lines }) {
      if (!/^[1-9][0-9]{0,15}$/.test(line)) break;
      if (line==='1' && !latest) await Promise.race([firstFrame,new Promise(resolve=>setTimeout(resolve,750))]);
      const urgent=await cadence.next();
      if (authRejected) {
        console.log('!game-passphrase');
        break;
      }
      const now=performance.now();
      const fresh=latest && now-received<6000;
      const frame=urgent ?? (fresh?{...latest,actor_status:casualty.signal && now-casualty.signal.at<60000 ? casualty.signal.state : null}:{source_state:'unavailable'});
      const missingDestination=frame.quantum_state==='traveling' && !frame.quantum_destination;
      const readTravelLog=missingDestination && Number.isFinite(frame.local_quantum_started_at);
      const located=await withLogLocation(frame,process.env,includeLocalPreview || readTravelLog);
      if (missingDestination) {
        const fromLog=readTravelLog ? quantumDestinationFromLog(located.local_travel,
          performance.timeOrigin+frame.local_quantum_started_at,frame.local_quantum_target_id) : null;
        located.quantum_destination=fromLog ?? frame.local_quantum_target_id ?? null;
      }
      const payload=encodeCockpitSnapshot(located,Number(line)).toString('utf8');
      const message=includeLocalPreview ? JSON.stringify({reading:JSON.parse(payload),travel:localTravel(located)}) : payload;
      console.log(escapePipeJson(message));
    }
  } finally {
    stream.removeAllListeners('end');
    stream.removeAllListeners('error');
    stream.on('error',()=>{});
    clearTimeout(retry);
    stream.cancel();
  }
}

function reading(value, unit) {
  return Number.isFinite(value) ? value.toFixed(1) + unit : '--';
}

function instrumentLine(frame) {
  if (frame.source_state !== 'available') return 'Game feed unavailable (' + frame.reason + ')';
  return [
    frame.movement_state ?? '--',
    'Speed ' + reading(frame.ship_speed_raw, ' m/s'),
    'Heading ' + reading(frame.heading_raw, ' deg'),
    'H2 ' + reading(frame.hydrogen_fuel_pct, '%'),
    'Boost ' + reading(frame.boost_reserve_pct, '%'),
    'Health ' + reading(frame.player_health_pct, '%')
  ].join(' | ');
}

try {
  if (stdinPassphrase) {
    passphrase=(await lines.next()).value ?? '';
    if (passphrase && (!/^[ -~]{1,128}$/.test(passphrase) || passphrase !== passphrase.trim())) {
      throw new Error('Invalid game telemetry passphrase format.');
    }
  }
  if (process.argv.length === 2) {
    console.log(JSON.stringify(await readFrame(),null,2));
  } else if ([3,4].includes(process.argv.length) && process.argv[2] === '--check-location') {
    const seconds = Number(process.argv[3] ?? 15);
    if (!Number.isInteger(seconds) || seconds < 1 || seconds > 60) throw new Error('Choose a duration from 1 to 60 seconds.');
    await checkLocation(seconds);
  } else if (process.argv[2] === '--stream-cockpit') {
    await serveCockpit(process.argv[3] === '--desktop');
  } else if (process.argv.length === 3 && process.argv[2] === '--snapshot') {
    console.log(encodeGameSnapshot(await readFrame(),1).toString('utf8'));
  } else if (process.argv.length === 3 && ['--desktop-preview','--desktop-preview-faces'].includes(process.argv[2])) {
    const frame = await withLogLocation(await readFrame(),process.env,true);
    const reading = JSON.parse(encodeCockpitSnapshot(frame,1));
    const travel=localTravel(frame);
    const shield_faces=reading.shield_faces_pct;
    delete reading.client_fps;
    delete reading.ping_ms;
    if (process.argv[2] === '--desktop-preview') delete reading.shield_faces_pct;
    reading.ship_model = frame.ship_model ?? null;
    console.log(escapePipeJson(JSON.stringify({reading,reason:frame.reason ?? null,travel,shield_faces})));
  } else if ([3,4].includes(process.argv.length) && process.argv[2] === '--cockpit') {
    const frame=await readFrame();
    if (stdinPassphrase && frame.reason === 'game_passphrase_required_or_rejected') console.log('!game-passphrase');
    else console.log(escapePipeJson(encodeCockpitSnapshot(await withLogLocation(frame),Number(process.argv[3] ?? 1)).toString('utf8')));
  } else if ([3,4].includes(process.argv.length) && process.argv[2] === '--watch-damage') {
    const seconds = Number(process.argv[3] ?? 60);
    if (!Number.isInteger(seconds) || seconds < 1 || seconds > 3600) throw new Error('Choose a duration from 1 to 3600 seconds.');
    await watchDamage(seconds);
  } else if (process.argv.length === 3 && process.argv[2] === '--watch') {
    console.log('Live local instruments (Ctrl+C to stop)');
    while (true) {
      const line = instrumentLine(await readFrame());
      if (process.stdout.isTTY) {
        process.stdout.cursorTo(0);
        process.stdout.clearLine(0);
        process.stdout.write(line);
      } else {
        console.log(line);
      }
      await new Promise(resolve => setTimeout(resolve,1000));
    }
  } else {
    console.error('Usage: node preview/game.mjs [--check-location [seconds] | --watch | --watch-damage [seconds] | --snapshot | --cockpit]');
    process.exitCode = 2;
  }
} finally {
  requests?.close();
  client.close();
}

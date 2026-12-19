import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {randomUUID} from 'node:crypto';
import {once} from 'node:events';
import {createServer} from 'node:http';
import {fileURLToPath} from 'node:url';
import {MAX_UPLOAD_BYTES, parseReceipt, parseSnapshot} from '../protocol/snapshot.mjs';

// One disposable receiver per rehearsal. It accepts only this process's local requests.
if (process.argv[2] !== '--passphrase-stdin' || process.stdin.isTTY) throw new Error('Pipe the game passphrase via --passphrase-stdin.');
const payload = execFileSync(process.execPath,[fileURLToPath(new URL('./game.mjs',import.meta.url)), '--passphrase-stdin', '--snapshot'],{stdio:['inherit','pipe','inherit']});
const snapshot = parseSnapshot(payload);
const secret = randomUUID();
let started = false;
let stopped = false;
let stored = null;
let receipt = null;
const server = createServer(async (req,res) => {
  function reply(status, body) {
    res.writeHead(status,{'Content-Type':'application/json','Cache-Control':'no-store'});
    res.end(body === undefined ? undefined : JSON.stringify(body));
  }
  if (req.headers.authorization !== 'Bearer ' + secret) return reply(403);
  if (req.method !== 'POST') return reply(405);
  if (req.url === '/start' && !stopped) {
    started = true;
    return reply(200,{generation:1});
  }
  if (!started || stopped) return reply(409);
  if (req.url === '/stop') {
    stopped = true;
    stored = null;
    receipt = null;
    return reply(204);
  }
  if (req.url !== '/snapshot') return reply(404);
  try {
    const chunks = [];
    let length = 0;
    for await (const chunk of req) {
      length += chunk.length;
      if (length > MAX_UPLOAD_BYTES) return reply(413);
      chunks.push(chunk);
    }
    const bytes = Buffer.concat(chunks);
    const reading = parseSnapshot(bytes);
    if (stopped || (stored && !stored.equals(bytes))) return reply(409);
    if (!stored) {
      stored = bytes;
      receipt = {lease_generation:1,sequence:reading.sequence,received_at:new Date().toISOString()};
    }
    return reply(200,receipt);
  } catch { return reply(400); }
});
server.listen(0,'127.0.0.1');
await once(server,'listening');
try {
  const base = 'http://127.0.0.1:' + server.address().port;
  const post = (path,body) => fetch(base+path,{method:'POST',redirect:'error',body,
    signal:AbortSignal.timeout(5000),headers:{authorization:'Bearer '+secret,'content-type':'application/json'}});
  const start = await post('/start');
  assert.equal(start.status,200);
  const {generation} = await start.json();
  async function upload() {
    const response = await post('/snapshot',payload);
    assert.equal(response.status,200);
    return parseReceipt(new Uint8Array(await response.arrayBuffer()),{leaseGeneration:generation,sequence:snapshot.sequence});
  }
  const accepted = await upload();
  assert.deepEqual(await upload(),accepted);
  assert.deepEqual(parseSnapshot(stored),snapshot);
  assert.equal((await post('/stop')).status,204);
  assert.equal(stored,null);
  assert.equal((await post('/snapshot',payload)).status,409);
  console.log(JSON.stringify({snapshot,receipt:accepted,retry:'original receipt',stop:'cleared',late_upload:'rejected'},null,2));
} finally {
  await new Promise(resolve=>server.close(resolve));
}

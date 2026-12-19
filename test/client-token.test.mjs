import {test} from 'node:test';
import {copyFileSync,mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import assert from 'node:assert/strict';
import {generateKeyPairSync,randomBytes,sign} from 'node:crypto';
import {spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';
import {verifiedRoutes,verifiedLegacyRoutes} from '../protocol/client-token.cjs';

const {privateKey,publicKey}=generateKeyPairSync('ed25519');
const key=publicKey.export({type:'spki',format:'der'}).toString('base64');
const origin='https://feed.example.test';
const verifiedOrigin=(token,pin)=>verifiedRoutes(token,pin)?.upload ?? null;
test('only a separately signed HTTPS website can supply the personal link',()=>{
  const member='https://account.example.test';
  const encode=s=>Buffer.from(s).toString('base64url');
  function signed(site){
    const body=['wvn3',encode(origin),encode(site),randomBytes(32).toString('base64url')].join('.');
    return body+'.'+sign(null,Buffer.from(body),privateKey).toString('base64url');
  }
  const token=signed(member);
  assert.deepEqual(verifiedRoutes(token,key),{upload:origin,website:member});
  assert.equal(verifiedRoutes(token.replace(encode(member),encode(origin)),key),null);
  for(const site of [member+'/redirect',member+'?token=x','http://account.example.test','https://user@account.example.test','']) {
    assert.equal(verifiedRoutes(signed(site),key),null);
  }
  assert.deepEqual(verifiedRoutes(issue(),key),{upload:origin,website:null});
});
function issue(host=origin, version='wvn2') {
  const body=[version,Buffer.from(host).toString('base64url'),randomBytes(32).toString('base64url')].join('.');
  return body+'.'+sign(null,Buffer.from(body),privateKey).toString('base64url');
}

test('token binds the server, version and credential to one trusted signature',()=>{
  const token=issue();
  assert.equal(verifiedOrigin(token,key),origin);
  assert.equal(verifiedOrigin(token),null);
  for(const [index,value] of ['wvn3',Buffer.from('https://other.example.test').toString('base64url'),
      randomBytes(32).toString('base64url'),randomBytes(64).toString('base64url')].entries()){
    const parts=token.split('.');
    parts[index]=value;
    assert.equal(verifiedOrigin(parts.join('.'),key),null);
  }
  for (const invalid of [issue(origin,'wvn3'),token+'x','',null,token+'\n','a'.repeat(513)]) {
    assert.equal(verifiedOrigin(invalid,key),null);
  }
});
test('only canonical HTTPS origins are accepted, even when signed',()=>{
  for(const host of ['http://feed.example.test','https://localhost','https://127.0.0.1',
      'https://user@feed.example.test',origin+'/path',origin+'?x',origin+'#fragment',
      origin+':443',origin+':444',origin+'/','https://-host.example.test']) {
    assert.equal(verifiedOrigin(issue(host),key),null);
  }
});
test('production verifier ignores caller keys and prints nothing on rejection',()=>{
  const file=fileURLToPath(new URL('../protocol/client-token.cjs',import.meta.url));
  const result=spawnSync(process.execPath,[file,key],{input:issue()+'\r\n',encoding:'utf8'});
  assert.equal(result.status,25);
  assert.equal(result.stdout+result.stderr,'');
});
test('compatibility profile is signed separately from client credentials',()=>{
  const website='https://member.example.test';
  const encode=s=>Buffer.from(s).toString('base64url');
  const body=['wvn-route-v1',encode(origin),encode(website)].join('.');
  const profile=body+'.'+sign(null,Buffer.from(body),privateKey).toString('base64url');
  assert.deepEqual(verifiedLegacyRoutes(profile,key),{upload:origin,website});
  assert.equal(verifiedLegacyRoutes(profile),null);
  assert.equal(verifiedLegacyRoutes(profile.replace(encode(origin),encode(website)),key),null);
  assert.equal(verifiedLegacyRoutes(issue(),key),null);
  assert.equal(verifiedRoutes(profile,key),null);
});
test('Windows rejects legacy and untrusted tokens before any connection', {skip:process.platform!=='win32'},()=>{
  // Never run the rejection fixture against a configured development profile.
  const src=fileURLToPath(new URL('../windows/',import.meta.url));
  const dir=mkdtempSync(join(tmpdir(),'wyvern-no-profile-'));
  const file=join(dir,'Client-Token.ps1');
  try {
  for (const name of ['Client-Token.ps1','ShipLoss.ps1']) copyFileSync(join(src,name),join(dir,name));
  for(const [value,code] of [[issue(),25],['wvn_client_'+randomBytes(32).toString('base64url'),26]]){
    const result=spawnSync('powershell.exe',['-NoProfile','-NonInteractive','-File',file,
      '-Action','Connect','-DesktopParentId',String(process.pid)],{input:value+'\r\n',encoding:'utf8'});
    assert.equal(result.status,code);
    assert.equal((result.stdout+result.stderr).includes(value),false);
  }
  } finally { rmSync(dir,{recursive:true,force:true}); }
});

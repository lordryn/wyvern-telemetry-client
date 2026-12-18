'use strict';
const {createPublicKey,verify}=require('node:crypto');
const pinnedKey = 'MCowBQYDK2VwAyEAMCt6vj0yCZu7rahVivpjJHcdOky7gH7t1UsXjk1nK78=';
function validOrigin(value) {
  if (typeof value !== 'string' || value.length > 261 ||
      !/^https:\/\/(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]{2,63}$/.test(value)) return false;
  try { return new URL(value).origin === value; } catch { return false; }
}

function verifiedOrigin(token, publicKey=pinnedKey) {
  if (typeof token!=='string' || token.length>512 ||
      !/^wvn2\.[A-Za-z0-9_-]{1,348}\.[A-Za-z0-9_-]{43}\.[A-Za-z0-9_-]{86}$/.test(token)) return null;
  const [version,address,secret,sig]=token.split('.');
  const canonical=s=>Buffer.from(s,'base64url').toString('base64url')===s;
  if (![address,secret,sig].every(canonical)) return null;
  const key=createPublicKey({key:Buffer.from(publicKey,'base64'),type:'spki',format:'der'});
  if (!verify(null,Buffer.from([version,address,secret].join('.')),key,Buffer.from(sig,'base64url'))) return null;
  const origin=Buffer.from(address,'base64url').toString('utf8');
  return validOrigin(origin) ? origin : null;
}
module.exports={verifiedOrigin};

// Read the token through stdin only. Never print a credential or accept a key from the caller.
if (require.main===module) {
  try {
    const raw=require('node:fs').readFileSync(0,'utf8');
    const origin=verifiedOrigin(raw.replace(/\r?\n$/,''));
    if (!origin) process.exitCode=25;
    else process.stdout.write(origin+'\n');
  } catch { process.exitCode=25; }
}

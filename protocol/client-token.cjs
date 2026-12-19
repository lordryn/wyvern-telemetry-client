'use strict';
const {createPublicKey,verify}=require('node:crypto');
const pinnedKey = 'MCowBQYDK2VwAyEAMCt6vj0yCZu7rahVivpjJHcdOky7gH7t1UsXjk1nK78=';
function validOrigin(value) {
  if (typeof value !== 'string' || value.length > 261 ||
      !/^https:\/\/(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]{2,63}$/.test(value)) return false;
  try { return new URL(value).origin === value; } catch { return false; }
}

function verifiedRoutes(token, publicKey=pinnedKey) {
  if (typeof token!=='string' || token.length>1024) return null;
  const parts=token.split('.');
  const version=parts.shift(), sig=parts.pop(), secret=parts.pop();
  if (!((version==='wvn2' && parts.length===1) || (version==='wvn3' && parts.length===2))) return null;
  const canonical=s=>Buffer.from(s,'base64url').toString('base64url')===s;
  if (sig.length!==86 || secret.length!==43 || !canonical(sig) || !canonical(secret) ||
      parts.some(s=>!s || s.length>348 || !canonical(s))) return null;
  const key=createPublicKey({key:Buffer.from(publicKey,'base64'),type:'spki',format:'der'});
  const body=[version,...parts,secret].join('.');
  if (!verify(null,Buffer.from(body),key,Buffer.from(sig,'base64url'))) return null;
  const origins=parts.map(s=>Buffer.from(s,'base64url').toString('utf8'));
  if (!origins.every(validOrigin)) return null;
  return {upload:origins[0],website:origins[1] ?? null};
}
module.exports={verifiedRoutes};

// Only verified origins can reach stdout. Never pass a credential in a browser URL.
if (require.main===module) {
  try {
    const raw=require('node:fs').readFileSync(0,'utf8');
    const routes=verifiedRoutes(raw.replace(/\r?\n$/,''));
    if (!routes) process.exitCode=25;
    else process.stdout.write(JSON.stringify(routes)+'\n');
  } catch { process.exitCode=25; }
}

import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {existsSync,mkdirSync,mkdtempSync,rmSync,writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {dirname,join} from 'node:path';
import {test} from 'node:test';
import {fileURLToPath} from 'node:url';

test('Windows release integrity refuses changed, missing, or unexpected files', {skip:process.platform !== 'win32'}, () => {
  const compiler=join(process.env.WINDIR,'Microsoft.NET','Framework64','v4.0.30319','csc.exe');
  assert.ok(existsSync(compiler),'Windows .NET Framework compiler');
  const dir=mkdtempSync(join(tmpdir(),'wyvern-integrity-test-'));
  try {
    const packageRoot=join(dir,'release');
    const names=['runtime/node.exe','windows/Client-Token.ps1','windows/ShipLoss.ps1','preview/game.mjs',
      'protocol/cockpit.cjs','protocol/client-token.cjs','node_modules/example/index.js','package.json','package-lock.json','Wyvern Telemetry.exe.config'];
    const manifest=join(dir,'manifest.txt');
    const executable=join(dir,'verify.exe');
    const entry=join(dir,'Verify.cs');
    writeFileSync(entry,`using System;
using System.IO;
class Entry {
  static int Main(string[] args) {
    try { ReleaseIntegrity.Verify(args[0],File.OpenRead(args[1])); return 0; }
    catch (Exception e) { Console.Error.WriteLine(e.Message); return 1; }
  }
}`);
    for(const name of names){
      const file=join(packageRoot,name);
      mkdirSync(dirname(file),{recursive:true});
      writeFileSync(file,name);
    }
    writeFileSync(manifest,names.map(name=>createHash('sha256').update(name).digest('hex')+'|'+name).join('\n'));
    const compiled=spawnSync(compiler,['/nologo','/out:'+executable,entry,
      fileURLToPath(new URL('../windows/ReleaseIntegrity.cs',import.meta.url))],{encoding:'utf8'});
    assert.equal(compiled.status,0,compiled.stdout+compiled.stderr);
    const verify=()=>spawnSync(executable,[packageRoot,manifest],{encoding:'utf8'});
    assert.equal(verify().status,0);
    const module=join(packageRoot,'node_modules/example/index.js');
    writeFileSync(module,'modified fixture');
    assert.match(verify().stderr,/has changed/);
    rmSync(module);
    assert.match(verify().stderr,/missing/);
    writeFileSync(module,'node_modules/example/index.js');
    writeFileSync(join(packageRoot,'preview/unexpected.js'),'unexpected fixture');
    assert.match(verify().stderr,/Unexpected release file/);
  } finally {
    rmSync(dir,{recursive:true,force:true});
  }
});

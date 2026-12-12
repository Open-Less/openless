#!/usr/bin/env node
// Production ArkTS controller with explicit AudioKit/permission/N-API OS fixtures.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const ts = require(process.argv[2] || 'typescript');
const file = path.join(__dirname, '../entry/src/main/ets/imeactor/HarmonyRemoteMicrophone.ets');
const manifest = JSON.parse(fs.readFileSync(path.join(__dirname,'../entry/src/main/module.json5'),'utf8').replace(/^\s*\/\/.*$/gm, ''));
const microphone = manifest.module.requestPermissions.find(permission=>permission.name==='ohos.permission.MICROPHONE');
assert.ok(microphone.usedScene.abilities.includes('ImeSystemDataAbility'),'remote native page ability must be declared in microphone usedScene');
assert.equal(microphone.usedScene.when,'inuse');
const source = fs.readFileSync(file, 'utf8');
const compiled = ts.transpileModule(source, {compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2020}}).outputText;
function fixture() {
  const calls = [], events = [], states = [];
  let grant = true, read, interval, failed = false;
  const waits = new Map();
  function delay(action) {
    let resume;
    waits.set(action, new Promise(resolve=>{resume=resolve;}));
    return () => { waits.delete(action); resume(); };
  }
  const capture = {on:(_,cb)=>{read=cb;},off:()=>{events.push('off');},start:async()=>events.push('start'),stop:async()=>events.push('stop'),release:async()=>events.push('release')};
  const audio = {createAudioCapturer:async options=>{assert.equal(options.streamInfo.samplingRate,16000);assert.equal(options.streamInfo.channels,1);events.push('create');return capture;},AudioSamplingRate:{SAMPLE_RATE_16000:16000},AudioChannel:{CHANNEL_1:1},AudioSampleFormat:{SAMPLE_FORMAT_S16LE:1},AudioEncodingType:{ENCODING_TYPE_RAW:0},SourceType:{SOURCE_TYPE_MIC:0}};
  let state = 'WAIT_PEER',epoch = 0;
  const native = {invokeAsync:async(command,raw)=>{
    assert.equal(command,'remote_microphone');const request=JSON.parse(raw);calls.push(request);events.push(request.action);
    if(waits.has(request.action)) await waits.get(request.action);
    if(request.action==='unbind'){state='UNBOUND';epoch++;}
    else if(request.action==='pair'){state='BOUND';epoch++;}
    else if(request.action==='connect')state='CONNECTED';
    else if(request.action==='pcm' && failed){state='DISCONNECTED';epoch++;return JSON.stringify({ok:false,error:'injected network failure'});}
    return JSON.stringify({ok:true,value:{state,epoch}});
  }};
  const exports={};
  vm.runInNewContext(compiled,{exports,require:name=>{
    if(name==='@kit.AudioKit')return {audio};
    if(name==='@kit.AbilityKit')return {abilityAccessCtrl:{GrantStatus:{PERMISSION_GRANTED:0},createAtManager:()=>({requestPermissionsFromUser:async()=>({authResults:[grant?0:-1]})})}};
    if(name==='@kit.ArkTS')return {util:{Base64Helper:class{encodeToStringSync(bytes){return Buffer.from(bytes).toString('base64');}}}};
    if(name==='libopenless_harmony.so')return {default:native};
    throw Error('unexpected dependency '+name);
  },setInterval:cb=>{interval=cb;return 1;},clearInterval:()=>{interval=undefined;},Promise,Uint8Array,Error});
  return {delay,hasTimer:()=>!!interval,sender:new exports.HarmonyRemoteMicrophone({},value=>states.push(value)),calls,events,states,emit:bytes=>read(Uint8Array.from(bytes).buffer),tick:async()=>{interval?.();await flush();},deny:()=>{grant=false;},fail:()=>{failed=true;}};
}
async function flush(){for(let i=0;i<20;i++)await Promise.resolve();}
(async()=>{
  const pairing={endpoint:'192.168.1.2:9443',pair_code:'123456',cert_sha256:'ab'.repeat(32)};
  let f=fixture();assert.equal(f.calls.length,0);
  await f.sender.pair(pairing);assert.deepEqual(f.states,['PAIRING','BOUND','CONNECTED']);
  await f.sender.start();f.emit([1,0,2,0]);await flush();
  assert.equal(f.calls.find(c=>c.action==='pcm').pcm,'AQACAA==');
  assert.equal(f.calls.find(c=>c.action==='pcm').epoch,1);
  await f.sender.stop(true);
  const before=f.calls.length;f.emit([3,0,4,0]);await flush();assert.equal(f.calls.length,before,'stale callback sends nothing');
  assert.ok(f.events.indexOf('off')<f.events.indexOf('unbind'),'stop microphone admission before revocation I/O');
  assert.ok(f.events.includes('release'));
  console.log('Harmony production sender: PCM, epoch, native unbind and stale capture rejection passed');
  f=fixture();f.deny();await f.sender.pair(pairing);await f.sender.start();assert.ok(!f.events.includes('create'));assert.ok(f.calls.some(c=>c.action==='unbind'));
  console.log('Harmony production sender: permission denial never captures passed');
  f=fixture();await f.sender.pair(pairing);await f.sender.start();f.fail();f.emit([1,0,2,0]);await flush();assert.ok(f.events.includes('stop'));assert.ok(f.events.includes('release'));
  await f.tick();assert.ok(f.calls.filter(c=>c.action==='connect').length===2);assert.equal(f.calls.filter(c=>c.action==='start').length,1,'reconnect cannot restart recording');
  await f.sender.stop(true);
  console.log('Harmony production sender: network failure stops/releases AudioKit and reconnect never restarts recording passed');
  f=fixture();await f.sender.pair(pairing);await f.tick();assert.ok(f.calls.some(c=>c.action==='heartbeat'));await f.sender.stop(true);const count=f.calls.length;await f.tick();assert.equal(f.calls.length,count);
  console.log('Harmony production sender: bounded foreground heartbeat removed on unbind passed');
  f=fixture();const finishPair=f.delay('pair');const stale=f.sender.pair(pairing);
  const revoke=f.sender.stop(true);await flush();assert.equal(f.calls.at(-1).action,'unbind');
  finishPair();await stale;await revoke;
  assert.deepEqual(f.calls.map(c=>c.action),['pair','unbind','unbind']);
  assert.equal(f.sender.current(),'UNBOUND');assert.equal(f.hasTimer(),false);
  for(const action of ['connect','status','start']) {
    f=fixture();const resume=f.delay(action);
    const pair=f.sender.pair(pairing);await flush();
    if(action==='status')await f.tick();
    if(action==='start') {f.sender.start();await flush();}
    assert.ok(f.events.includes(action));
    await f.sender.stop(true);resume();await pair;await flush();
    assert.equal(f.sender.current(),'UNBOUND');assert.equal(f.hasTimer(),false);
    assert.ok(!f.events.includes('create'));assert.ok(!f.events.includes('heartbeat'));
  }
  for(const cancel of [false,true]) {
    f=fixture();await f.sender.pair(pairing);await f.sender.start();
    await f.sender.pair(pairing);assert.equal(f.calls.filter(c=>c.action==='pair').length,1);
    const resume=f.delay('pcm'); f.emit([1,0]);f.emit([2,0]);await flush();
    const stopping=f.sender.stop(false);f.emit([3,0]);await flush();
    await f.sender.pair(pairing);assert.equal(f.sender.current(),'STOPPING');
    assert.ok(!f.calls.some(c=>c.action==='stop'));
    if(cancel)await f.sender.stop(true);
    resume();await stopping;await flush();
    assert.deepEqual(f.calls.filter(c=>c.action==='pcm').map(c=>c.pcm),cancel?['AQA=']:['AQA=','AgA=']);
    assert.equal(f.calls.at(-1).action,cancel?'unbind':'stop');
    assert.equal(f.events.filter(event=>event==='release').length,1);
    await f.sender.stop(true);assert.equal(f.hasTimer(),false);
  }
  console.log('Harmony sender: delayed connect/status/start, repeated pair, drain vs immediate revoke passed');
  for (const overflow of [true,false]) {
    f=fixture();await f.sender.pair(pairing);await f.sender.start();
    if(overflow){for(let i=0;i<26;i++)f.emit([1,0,2,0]);}else f.emit([1]);
    await flush();assert.ok(f.events.includes('release'));assert.ok(f.calls.some(c=>c.action==='unbind'));assert.ok(!f.calls.some(c=>c.action==='stop'),'corrupt or overrun audio must cancel rather than finalize');
  }
  console.log('Harmony production sender: bounded queue overflow and malformed PCM cancel instead of finalize passed');
})().catch(error=>{console.error(error);process.exitCode=1;});

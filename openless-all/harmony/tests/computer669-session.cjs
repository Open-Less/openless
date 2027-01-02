const assert = require('node:assert/strict');
const { stripTypeScriptTypes } = require('node:module');
const src = require('node:fs').readFileSync(__dirname+'/../entry/src/main/ets/inputmethod/InputSession.ets','utf8');
const body = src.slice(src.indexOf('  private computerEpoch:'),src.indexOf('  private cardInput:'));
const values = new Map([['editorVerified',true],['password',false],['voicePhase','idle']]);
const writes = []; let check = async()=>true, fail=false;
const state = (input='',commit='')=>({input,commit,session:'native:isolated',revision:input.length,preedit:input,candidates:input?['你']:[]});
const env = {imeStorage:{get:k=>values.get(k),setOrCreate:(k,v)=>values.set(k,v)},
  disconnectComputer:async()=>{}, computerConnected:async()=>check(), validComputerDraft:t=>t.length<32, validComputerText:t=>!!t&&t.length<32,
  sendComputerText:async(t,e,f)=>{assert.equal(e,'device');assert.equal(f,'fingerprint');writes.push(t);if(fail)throw Error('missing_ack')},
  prepareNativeLexicon:async()=>'assets',createNativePinyin:async(_,learning)=>{assert.equal(learning,false);return state()},
  rimeRequest:async(op,id,arg)=>{assert.equal(id,'native:isolated');if(op==='key')return state('n');if(op==='select_absolute'){assert.equal(arg,'0@1');return state('n','你')}return state()}};
const Session = new Function(...Object.keys(env),'return '+stripTypeScriptTypes('class Session { '+body+' }'))(...Object.values(env));
const s = Object.assign(new Session(),{generation:1,maybeStartLive:()=>{},client:{insertText:()=>assert.fail('local write')},context:{},fullAccess:()=>true,privacyRestricted:()=>false});
const start=live=>assert.equal(s.beginComputerInput('device','fingerprint',live),true);
async function keys(...list){for(const key of list)s.computerKey(key); await s.computerQueue}
(async()=>{
 start(false); await keys('n');await keys('pick:0','literal:a','backspace'); assert.equal(values.get('computerDraft'),'你');assert.deepEqual(writes,[]);
 await keys('send','send'); assert.deepEqual(writes,['你']);await keys('exit');
 start(true);await keys('literal:a','literal:b');assert.deepEqual(writes,['你','a','b']);
 fail=true;await keys('literal:c','literal:d');assert.deepEqual(writes,['你','a','b','c']);assert.equal(values.get('computerPaused'),true);assert.equal(values.get('computerDraft'),'c');
 await keys('exit');start(true);fail=false;check=async()=>{s.endComputerInput();return true};await keys('literal:x');assert.equal(writes.length,4);
 start(true);values.set('password',true);await keys('literal:p');assert.equal(writes.length,4);assert.equal(values.get('computerTarget'),'');
 console.log('computer input isolation, ack and cancellation passed');
})().catch(e=>{console.error(e);process.exitCode=1});
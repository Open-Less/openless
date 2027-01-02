const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const ts=require(process.argv[2]||'typescript');
const source=fs.readFileSync(path.resolve(__dirname,'../entry/src/main/ets/inputmethod/VoiceClient.ets'),'utf8');
const compiled=ts.transpileModule(source,{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2020}}).outputText;
const routeExports={};vm.runInNewContext(ts.transpileModule(fs.readFileSync(path.resolve(__dirname,'../entry/src/main/ets/common/DictationRoute.ts'),'utf8'),{compilerOptions:{module:ts.ModuleKind.CommonJS}}).outputText,{exports:routeExports});
const pcmExports={};vm.runInNewContext(ts.transpileModule(fs.readFileSync(path.resolve(__dirname,'../entry/src/main/ets/common/SpeechPcm.ts'),'utf8'),{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2020}}).outputText,{exports:pcmExports});
async function flush(){for(let i=0;i<80;i++)await Promise.resolve();}
function fixture(local=false,result='本机识别',timers){
 let full=true,allowed=true,read,systemChange;const levels=[],calls=[],events=[];
 const native={initBackend:()=>JSON.stringify({ok:true}),invokeAsync:async(op)=>{calls.push(op);let value={};if(op==='get_settings')value={microphoneDeviceName:'',harmonySystemSpeechEnabled:local};if(op==='start_dictation')value='session';if(op==='complete_external_transcription')value={rawText:'本机识别',polishedText:'Core 后处理'};if(op==='get_credentials')value={pipelineMode:'traditional',asrConfigured:true,omniConfigured:false};return JSON.stringify({ok:true,value});},feedPcm:async()=>{calls.push('feedPcm');return JSON.stringify({ok:true});}};
 const capture={state:1,on:(_,cb)=>{read=cb;},off:()=>events.push('off'),start:async()=>events.push('start'),stop:async()=>events.push('stop'),release:async()=>events.push('release')};
 const audio={createAudioCapturer:async()=>capture,AudioSamplingRate:{SAMPLE_RATE_16000:16000},AudioChannel:{CHANNEL_1:1},AudioSampleFormat:{SAMPLE_FORMAT_S16LE:1},AudioEncodingType:{ENCODING_TYPE_RAW:0},SourceType:{SOURCE_TYPE_MIC:0},AudioState:{STATE_RUNNING:1}};
 const exports={};vm.runInNewContext(compiled,{exports,setTimeout:timers?((fn,ms)=>timers.push({fn,ms})):setTimeout,clearTimeout:timers?(id=>{if(timers[id-1])timers[id-1].cleared=true}):clearTimeout,console:{info(){},warn(){}},require:id=>{
  if(id==='@kit.IMEKit')return {inputMethodEngine:{SecurityMode:{FULL:1},getInputMethodAbility:()=>({getSecurityMode:()=>full?1:0})}};
  if(id==='@kit.AudioKit')return {audio};
  if(id==='@kit.AbilityKit')return {abilityAccessCtrl:{GrantStatus:{PERMISSION_GRANTED:0},createAtManager:()=>({checkAccessTokenSync:()=>0})}};
  if(id==='libopenless_harmony.so')return {default:native};
  if(id==='../CredentialVault')return {restoreHarmonyCredentials:async()=>true};
  if(id==='../VoiceConfiguration')return {restoreVoiceConfiguration:async()=>{}};
  if(id==='../common/DictationRoute')return routeExports;
  if(id==='../common/SpeechPcm')return pcmExports;
  if(id==='../common/SystemSpeech')return {SystemSpeech:class {
   constructor(change){systemChange=change;events.complete=()=>this.finish();}
   async start(ctx,external){assert.equal(external,true);events.push('system-start');}
   pcmWriter(){return frame=>{assert.equal(frame.length,640);events.push('frame');return true;};}
   takeCompletion(){const text=this.result;this.result=undefined;return text;}
   finish(){if(this.done)return;this.done=true;events.push('finish');this.result=result;systemChange({phase:'done',text:'本机识别',error:''});}
   dispose(){events.push('system-dispose');}
  }};
  return {};
 },Promise,Int16Array,ArrayBuffer,Error});
 const voice=new exports.VoiceClient(true);return {capture,audio,silence:()=>read(new ArrayBuffer(640)),levels,samples:()=>read(new Int16Array(321).fill(4096).buffer),voice,calls,events,systemResult:()=>systemChange({phase:'done',text:'不得写入',error:''}),restrict:()=>{full=false;},revoke:()=>{allowed=false;},emit:()=>read(new Int16Array([1,2]).buffer),partial:()=>systemChange({phase:"listening",text:"临时"}),start:(preview)=>voice.start({filesDir:'/test',cacheDir:'/cache',applicationInfo:{accessTokenId:1}},v=>levels.push(v),()=>events.push('failed'),undefined,1,()=>allowed,preview)};
}
(async()=>{
 {
  // Reuse one client: late creation, a pending start, then a successful third take.
  const timers=[],released=[],readers=[],created=Promise.withResolvers(),starting=Promise.withResolvers();
  const t=fixture(true,undefined,timers);
  const mics=[0,1,2].map(i=>({...t.capture,
   on:(_,cb)=>{readers[i]=cb;},start:()=>i===1?starting.promise:Promise.resolve(),
   release:async()=>{released.push(i);}
  }));
  let n=0;
  t.audio.createAudioCapturer=()=>n++===0?created.promise:Promise.resolve(mics[n-1]);
  await t.start();t.partial();await flush();
  const first=t.voice.cancel();const second=t.start();await flush();
  assert.equal(t.events.filter(e=>e==='system-start').length,2);await Promise.all([first,second]);
  t.partial();await flush();assert.equal(typeof readers[1],"function");
  const cancel=t.voice.cancel();const third=t.start();await flush();
  assert.equal(t.events.filter(e=>e==='system-start').length,3);await Promise.all([cancel,third]);
  t.partial();await flush();assert.deepEqual(released,[1]);
  created.resolve(mics[0]);starting.reject(Error('late mic error'));await flush();
  timers[0].fn();timers[1].fn();readers[1](new ArrayBuffer(640));await flush();
  assert.deepEqual(released,[1,0]);assert.equal(readers[0],undefined);
  assert.deepEqual(t.levels,[]);assert.ok(!t.events.includes('failed'));
  readers[2](new Int16Array(320).fill(4096).buffer);assert.deepEqual(t.levels,[0.5]);
  assert.equal((await t.voice.stop()).rawText,'本机识别');
  assert.deepEqual(released,[1,0,2]);
  assert.equal(t.calls.filter(op=>op==='complete_external_transcription').length,1);
 }
 for(const stage of ['create','start','silent','cancel','no-data']){
  const timers=[];const t=fixture(true,undefined,timers);const gate=Promise.withResolvers();
  if(stage==='create')t.audio.createAudioCapturer=()=>gate.promise;
  if(stage==='start'||stage==='cancel')t.capture.start=()=>gate.promise;
  await t.start();t.partial();await flush();
  if(stage==='silent'){t.silence();assert.equal(timers[0].cleared,true);}
  if(stage==='cancel'){t.voice.cancel();await flush();assert.equal(timers[0].cleared,true);}
  assert.equal(timers[0].ms,5000);timers[0].fn();await flush();
  assert.equal(t.events.filter(e=>e==='failed').length,['silent','cancel'].includes(stage)?0:1);
  if(stage==='silent')await t.voice.cancel();
  let ready=false;t.voice.cleanup.then(()=>{ready=true});await flush();
  assert.ok(ready,'unfinished mic operation must not block the next take');
  gate.resolve(t.capture);await flush();
  assert.equal(t.events.filter(e=>e==='release').length,1);
  if(stage==='create')assert.ok(!t.events.includes('start'));
 }
 for(const stage of ['before-ready','before-frame','cancelled-tail']){
  const t=fixture(true);await t.start();
  if(stage!=='before-ready'){t.partial();await flush();}
  if(stage==='cancelled-tail'){t.emit();await t.voice.cancel();}
  else await assert.rejects(t.voice.stop('polish','formal'),/尚未收到音频/);
  t.partial();await flush();
  assert.ok(!t.events.includes('frame'));assert.ok(!t.events.includes('finish'));
  assert.equal(t.events.filter(e=>e==='release').length,stage==='before-ready'?0:1);
  assert.ok(!t.calls.includes('repolish')&&!t.calls.includes('complete_external_transcription'));
 }
 const tail=fixture(true);await tail.start();tail.partial();await flush();tail.emit();await tail.voice.stop();
 assert.equal(tail.events.filter(e=>e==='frame').length,1);
 for(const via of ['samples','partial']) {
  const t=fixture(true);await t.start();t.partial();await flush();t.revoke();
  t[via]();await flush();t.samples();t.partial();await flush();
  assert.equal(t.events.filter(e=>e==='failed').length,1,via+' must notify the UI exactly once');
  assert.equal(t.events.filter(e=>e==='release').length,1);
  assert.ok(!t.events.includes('frame')&&!t.calls.includes('complete_external_transcription'));
 }
 for(const end of ['cancel','stop','natural','revoke']){
  const t=fixture(true);await t.start();t.partial();t.partial();await flush();
  assert.equal(t.events.filter(e=>e==='start').length,1);
  t.samples();assert.deepEqual(t.levels,[0.5]);
  if(end==='revoke'){t.restrict();t.samples();} else if(end==='natural')t.events.complete();
  if(end==='stop')await t.voice.stop();else {await flush();await t.voice.cancel();}
  await flush();t.samples();assert.equal(t.events.filter(e=>e==='release').length,1);
  assert.equal(t.events.filter(e=>e==='frame').length,end==='stop'?2:1);
  assert.ok(!t.calls.includes('feedPcm')&&!t.calls.includes('start_dictation'));
 }
 const late=fixture(true);await late.start();late.partial();late.events.complete();await flush();
 assert.ok(!late.events.includes('start'));assert.equal(late.events.filter(e=>e==='release').length,1);await late.voice.cancel();
 let local=fixture(true);await local.start();local.partial();await flush();local.samples();assert.ok(local.events.includes('system-start'));assert.ok(!local.calls.includes('start_dictation'));assert.equal((await local.voice.stop()).polishedText,'Core 后处理');assert.equal(local.calls.filter(op=>op==='complete_external_transcription').length,1);
 local=fixture(true);await local.start();local.events.complete();await Promise.resolve();
 assert.ok(!local.calls.includes('complete_external_transcription'),'natural completion must wait for release');
 await local.voice.cancel();assert.ok(!local.calls.includes('complete_external_transcription'));
 local=fixture(true);await local.start();local.partial();await flush();local.samples();local.events.complete();await local.voice.stop();
 assert.equal(local.calls.filter(op=>op==='complete_external_transcription').length,1);
 local=fixture(true,'   ');const drafts=[];await local.start(text=>drafts.push(text));local.partial();await flush();local.samples();assert.deepEqual(drafts,['临时']);
 await assert.rejects(local.voice.stop(),/未识别/);assert.ok(!local.calls.includes('complete_external_transcription'));
 drafts.length=0; local=fixture(true);await local.start(text=>drafts.push(text));local.revoke();local.partial();assert.deepEqual(drafts,[]);
 local=fixture(true);await local.start();local.restrict();local.systemResult();await assert.rejects(local.voice.stop());assert.ok(local.events.includes('system-dispose'));assert.ok(!local.calls.includes('stop_dictation'));assert.ok(!local.calls.includes('complete_external_transcription'),'revoked field cannot enter Core post-processing/history');
 let f=fixture();f.restrict();await assert.rejects(f.start());assert.deepEqual(f.calls,[]);
 f=fixture();f.revoke();await assert.rejects(f.start());assert.deepEqual(f.calls,[]);
 for(const restriction of ['restrict','revoke']){
  const direct=fixture();await direct.start();direct[restriction]();direct.emit();direct.emit();await flush();
  assert.equal(direct.events.filter(e=>e==='failed').length,1);
  assert.equal(direct.events.filter(e=>e==='release').length,1);
  assert.ok(!direct.calls.includes('feedPcm'));
  f=fixture();await f.start();assert.ok(f.events.includes('start'));
  f.emit();f[restriction]();await flush(); // queued PCM must recheck, not just capture callback
  assert.ok(!f.calls.includes('feedPcm'));assert.ok(f.calls.includes('cancel_dictation'));assert.ok(f.events.includes('release'));
  assert.ok(!f.calls.includes('stop_dictation'),'privacy change cannot finalize/polish');
 }
 f=fixture();await f.start();f.restrict();await assert.rejects(f.voice.stop());assert.ok(!f.calls.includes('stop_dictation'));assert.ok(!f.calls.includes('ime_speech_polish'));
 console.log('Production Harmony VoiceClient: private start, per-delivery permission/security change, cancellation/release and final-polish denial PASS');
})().catch(e=>{console.error(e);process.exitCode=1;});

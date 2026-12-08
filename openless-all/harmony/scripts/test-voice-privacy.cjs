const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const ts=require(process.argv[2]||'typescript');
const source=fs.readFileSync(path.resolve(__dirname,'../entry/src/main/ets/inputmethod/VoiceClient.ets'),'utf8');
const compiled=ts.transpileModule(source,{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2020}}).outputText;
const routeExports={};vm.runInNewContext(ts.transpileModule(fs.readFileSync(path.resolve(__dirname,'../entry/src/main/ets/common/DictationRoute.ts'),'utf8'),{compilerOptions:{module:ts.ModuleKind.CommonJS}}).outputText,{exports:routeExports});
async function flush(){for(let i=0;i<80;i++)await Promise.resolve();}
function fixture(local=false){
 let full=true,allowed=true,read,systemChange;const calls=[],events=[];
 const native={initBackend:()=>JSON.stringify({ok:true}),invokeAsync:async(op)=>{calls.push(op);let value={};if(op==='get_settings')value={microphoneDeviceName:'',harmonySystemSpeechEnabled:local};if(op==='start_dictation')value='session';if(op==='complete_external_transcription')value={rawText:'本机识别',polishedText:'Core 后处理'};if(op==='get_credentials')value={pipelineMode:'traditional',asrConfigured:true,omniConfigured:false};return JSON.stringify({ok:true,value});},feedPcm:async()=>{calls.push('feedPcm');return JSON.stringify({ok:true});}};
 const capture={state:1,on:(_,cb)=>{read=cb;},off:()=>events.push('off'),start:async()=>events.push('start'),stop:async()=>events.push('stop'),release:async()=>events.push('release')};
 const audio={createAudioCapturer:async()=>capture,AudioSamplingRate:{SAMPLE_RATE_16000:16000},AudioChannel:{CHANNEL_1:1},AudioSampleFormat:{SAMPLE_FORMAT_S16LE:1},AudioEncodingType:{ENCODING_TYPE_RAW:0},SourceType:{SOURCE_TYPE_MIC:0},AudioState:{STATE_RUNNING:1}};
 const exports={};vm.runInNewContext(compiled,{exports,console:{info(){},warn(){}},require:id=>{
  if(id==='@kit.IMEKit')return {inputMethodEngine:{SecurityMode:{FULL:1},getInputMethodAbility:()=>({getSecurityMode:()=>full?1:0})}};
  if(id==='@kit.AudioKit')return {audio};
  if(id==='@kit.AbilityKit')return {abilityAccessCtrl:{GrantStatus:{PERMISSION_GRANTED:0},createAtManager:()=>({checkAccessTokenSync:()=>0})}};
  if(id==='libopenless_harmony.so')return {default:native};
  if(id==='../CredentialVault')return {restoreHarmonyCredentials:async()=>true};
  if(id==='../VoiceConfiguration')return {restoreVoiceConfiguration:async()=>{}};
  if(id==='../common/DictationRoute')return routeExports;
  if(id==='../common/SystemSpeech')return {SystemSpeech:class {
   constructor(change){systemChange=change;}
   async start(){events.push('system-start');}
   takeCompletion(){const text=this.result;this.result=undefined;return text;}
   finish(){this.result='本机识别';systemChange({phase:'done',text:'本机识别',error:''});}
   dispose(){events.push('system-dispose');}
  }};
  return {};
 },Promise,Int16Array,ArrayBuffer,Error});
 const voice=new exports.VoiceClient(true);return {voice,calls,events,systemResult:()=>systemChange({phase:'done',text:'不得写入',error:''}),restrict:()=>{full=false;},revoke:()=>{allowed=false;},emit:()=>read(new Int16Array([1,2]).buffer),start:()=>voice.start({filesDir:'/test',cacheDir:'/cache',applicationInfo:{accessTokenId:1}},()=>{},()=>{},undefined,1,()=>allowed)};
}
(async()=>{
 let local=fixture(true);await local.start();assert.ok(local.events.includes('system-start'));assert.ok(!local.calls.includes('start_dictation'));assert.equal((await local.voice.stop()).polishedText,'Core 后处理');assert.equal(local.calls.filter(op=>op==='complete_external_transcription').length,1);
 local=fixture(true);await local.start();local.restrict();local.systemResult();await assert.rejects(local.voice.stop());assert.ok(local.events.includes('system-dispose'));assert.ok(!local.calls.includes('stop_dictation'));assert.ok(!local.calls.includes('complete_external_transcription'),'revoked field cannot enter Core post-processing/history');
 let f=fixture();f.restrict();await assert.rejects(f.start());assert.deepEqual(f.calls,[]);
 f=fixture();f.revoke();await assert.rejects(f.start());assert.deepEqual(f.calls,[]);
 for(const restriction of ['restrict','revoke']){
  f=fixture();await f.start();assert.ok(f.events.includes('start'));
  f.emit();f[restriction]();await flush(); // queued PCM must recheck, not just capture callback
  assert.ok(!f.calls.includes('feedPcm'));assert.ok(f.calls.includes('cancel_dictation'));assert.ok(f.events.includes('release'));
  assert.ok(!f.calls.includes('stop_dictation'),'privacy change cannot finalize/polish');
 }
 f=fixture();await f.start();f.restrict();await assert.rejects(f.voice.stop());assert.ok(!f.calls.includes('stop_dictation'));assert.ok(!f.calls.includes('ime_speech_polish'));
 console.log('Production Harmony VoiceClient: private start, per-delivery permission/security change, cancellation/release and final-polish denial PASS');
})().catch(e=>{console.error(e);process.exitCode=1;});

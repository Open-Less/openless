// Behavioral tests execute production ArkTS, not copies of its admission predicates.
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const ts=require(process.argv[2]||'typescript');
const root=path.resolve(__dirname,'../entry/src/main/ets');
const flush=async()=>{for(let i=0;i<50;i++)await Promise.resolve();};
function fixture(){
 let security=1,reads=0,writes=0,network=0,clipReads=0,doc='base',cursor=4,lose=false,readbackMissing=false,timer;
 class Storage{constructor(initial){Object.assign(this,initial);}get(k){return this[k];}setOrCreate(k,v){this[k]=v;}}
 class Empty{cancel(){return Promise.resolve();}revokeDraft(){}close(){} }
 class Port{constructor(client,editor,alive,normal){this.alive=alive;this.normal=normal;}readNow(){if(readbackMissing||!this.alive()||!this.normal())return undefined;reads++;return {state:{document:doc,selection:{start:cursor,end:cursor}}};}}
 const native={invoke(){network++;throw Error('Web reached native');},invokeAsync(){network++;throw Error('Web reached native');}};
 const mocks={
  '@kit.BasicServicesKit':{pasteboard:{getSystemPasteboard:()=>({getData:async()=>({getTag:()=> 'sensitive',getPrimaryText:()=>{clipReads++;return 'must-not-read';}})})}},
  '@kit.IMEKit':{inputMethodEngine:{SecurityMode:{FULL:1},getInputMethodAbility:()=>({getSecurityMode:()=>security})}},
  './VoiceClient':{VoiceClient:Empty},'./inputmethod/VoiceClient':{VoiceClient:Empty},'./KeySound':{KeySound:Empty},
  '../imeactor/HarmonyImeLivePort':{HarmonyImeLivePort:Port},'libopenless_harmony.so':{default:native}
 };
 function load(file){const exports={};const source=fs.readFileSync(path.join(root,file),'utf8');const wire=ts.transpileModule(source,{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2020}}).outputText;
 vm.runInNewContext(wire,{exports,require:id=>mocks[id]||{},LocalStorage:Storage,console:{info(){},warn(){},error(){}},setTimeout:cb=>{timer=cb;return 1;},clearTimeout(){},Array,Promise,JSON,Error});return exports;}
 const {inputSession:s,imeStorage:store}=load('inputmethod/InputSession.ets');
 s.client={insertText:()=>{writes++;doc+='voice';cursor=doc.length;if(lose)return new Promise(()=>{});return Promise.resolve(true);}};
 s.context={};s.generation=1;s.selectionBegin=4;s.selectionEnd=4;s.observedText='base';
 store.setOrCreate('editorVerified',true);store.setOrCreate('voicePhase','review');store.setOrCreate('voiceText','voice');
 return {s,store,load,lose:()=>{lose=true;},missing:()=>{readbackMissing=true;},restrict:()=>{security=0;},timeout:()=>timer?.(),counts:()=>({reads,writes,network,clipReads}),doc:()=>doc};
}
(async()=>{
 // Host has applied the insert but never resolves the Promise / sends a notice.
 let f=fixture();f.lose();f.s.confirmVoice();f.s.confirmVoice();await flush();assert.equal(f.counts().writes,1);f.timeout();await flush();
 assert.equal(f.doc(),'basevoice'); // complete independent readback can establish success
 assert.equal(f.store.get('voicePhase'),'idle');
 f.store.setOrCreate('voicePhase','review');f.store.setOrCreate('voiceText','voice');f.s.confirmVoice();await flush();assert.equal(f.counts().writes,1,'same result never reauthorized');
 // A stale/missing observation must quarantine, rather than restore review.
 f=fixture();f.lose();f.s.confirmVoice();await flush();let queuedWrites=0;f.s.perform('queued legacy write',async()=>{queuedWrites++;return true;});f.missing();f.timeout();await flush();
 assert.equal(f.store.get('voicePhase'),'outcome_unknown');assert.equal(f.s.liveQuarantined,true);assert.equal(queuedWrites,0);assert.equal(f.s.queueEpoch,1);
 f.s.cancelVoice();f.store.setOrCreate('voicePhase','review');f.s.confirmVoice();await flush();assert.equal(f.counts().writes,1);
 for(const mode of ['security','password','unknown']){
  f=fixture();if(mode==='security')f.restrict();else f.store.setOrCreate(mode==='password'?'password':'editorVerified',mode==='password');
  await f.s.startVoice();f.s.confirmVoice();await flush();assert.equal(f.counts().writes,0);assert.equal(f.counts().reads,0);
 }
 f=fixture();let cancelled=0;f.s.voice.cancel=()=>{cancelled++;return Promise.resolve();};f.store.setOrCreate('voicePhase','recording');f.restrict();f.s.privacyChanged();await flush();assert.equal(cancelled,1);assert.equal(f.store.get('voiceText'),'');assert.equal(f.store.get('voicePhase'),'idle');
 f=fixture();let suggestions=0;f.s.live={blocked:false,hasDraft:()=>false,offerSuggestions:()=>suggestions++,showClipboard:()=>suggestions++};f.s.livePort={readNow:()=>true};f.s.actorProConfig=()=>({clipboard:true});
 f.s.requestActorSuggestions();f.s.importActorClipboard();await flush();assert.equal(suggestions,0);assert.equal(f.counts().clipReads,0,'sensitive source tag checked before text extraction');
 f=fixture();const {HarmonyApi}=f.load('HarmonyApi.ets');const api=new HarmonyApi();
 for(const action of ['status','stop','unbind','pcm','connect']){
  assert.equal(JSON.parse(api.invoke('remote_microphone',JSON.stringify({action}))).ok,false);
  assert.equal(JSON.parse(await api.invokeAsync('remote_microphone',JSON.stringify({action}))).ok,false);
 }
 assert.equal(f.counts().network,0,'neither Web entry can reach shared native microphone');
 console.log('Harmony P1 negative behaviors: lost insert receipt, one-shot/Unknown, private fields/security revocation and sync/async Web microphone denial PASS');
})().catch(e=>{console.error(e);process.exitCode=1;});

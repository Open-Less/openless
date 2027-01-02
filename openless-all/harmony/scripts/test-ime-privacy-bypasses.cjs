// Behavioral tests execute production ArkTS, not copies of its admission predicates.
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const ts=require(process.argv[2]||'typescript');
const root=path.resolve(__dirname,'../entry/src/main/ets');
const flush=async()=>{for(let i=0;i<50;i++)await Promise.resolve();};
function fixture(inferenceError){
 let security=1,reads=0,writes=0,network=0,clipReads=0,doc='base',cursor=4,lose=false,readbackMissing=false,timer;
 class Storage{constructor(initial){Object.assign(this,initial);}get(k){return this[k];}setOrCreate(k,v){this[k]=v;}}
 class Empty{cancel(){return Promise.resolve();}revokeDraft(){}close(){} }
 class Port{constructor(client,editor,alive,normal){this.alive=alive;this.normal=normal;}readNow(){if(readbackMissing||!this.alive()||!this.normal())return undefined;reads++;return {state:{document:doc,selection:{start:cursor,end:cursor}}};}}
 const native={invoke(){network++;throw Error('Web reached native');},invokeAsync(){network++;throw Error('Web reached native');}};
 const mocks={
  '../data/ImeIdiomThuocl.ets':{initIdiomCache(){}},
  '../data/ImeMedicalThuocl.ets':{initMedicalCache(){},medicalFirstWordSync:()=>''},
  '@kit.BasicServicesKit':{pasteboard:{getSystemPasteboard:()=>({getData:async()=>({getTag:()=> 'sensitive',getPrimaryText:()=>{clipReads++;return 'must-not-read';}})})}},
  '@kit.IMEKit':{inputMethodEngine:{PATTERN_TEXT:1,SecurityMode:{FULL:1},getInputMethodAbility:()=>({getSecurityMode:()=>security})}},
  './VoiceClient':{VoiceClient:Empty},'./inputmethod/VoiceClient':{VoiceClient:Empty},'./KeySound':{KeySound:Empty},
  '../imeactor/HarmonyImeLocalInference':{HarmonyImeLocalInference:class{constructor(){if(inferenceError)throw inferenceError;}async handwriting(){return [];}async rerank(_before,rows){return rows;}}},
  '../imeactor/HarmonyImeLivePort':{HarmonyImeLivePort:Port},'libopenless_harmony.so':{default:native}
 };
 function load(file){const exports={};const source=fs.readFileSync(path.join(root,file),'utf8');const wire=ts.transpileModule(source,{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2020}}).outputText;
 vm.runInNewContext(wire,{exports,require:id=>mocks[id]||{},LocalStorage:Storage,console:{info(){},warn(){},error(){}},setTimeout:cb=>{timer=cb;return 1;},clearTimeout(){},Array,Promise,JSON,Error});return exports;}
 mocks['../data/ImeVocabulary']=load('data/ImeVocabulary.ets');
 mocks['../common/ImeSharing']={IME_CLIPBOARD_EPOCH_KEY:'epoch',IME_CLIPBOARD_HISTORY_KEY:'hist',imeGroupDir:async()=>'',imeVocabularyDir:async()=>'',openImePreferences:async()=>({get:async()=>undefined,put:async()=>{}})};
 mocks['./FrontendPolicy']=load('inputmethod/FrontendPolicy.ts');
 mocks['./ImeSecurityPolicy']=load('inputmethod/ImeSecurityPolicy.ets');
 mocks['./ImeInkTemplates']=load('inputmethod/ImeInkTemplates.ets');
 mocks['../imeactor/ImeWriterOwner']=load('imeactor/ImeWriterOwner.ts');
 const {inputSession:s,imeStorage:store}=load('inputmethod/InputSession.ets');
 s.setSecurityMode(1);
 s.client={getEditorAttributeSync:()=>({inputPattern:1,bundleName:'editor'}),getTextIndexAtCursorSync:()=>readbackMissing?-1:cursor,insertText:()=>{writes++;doc+='voice';cursor=doc.length;if(lose)return new Promise(()=>{});return Promise.resolve(true);}};
  s.context={};s.generation=1;s.selectionBegin=4;s.selectionEnd=4;s.observedText='base';
  store.setOrCreate('connected',true);
 s.plainBundle='editor';s.voiceGrant=s.restrictedGrant();s.voiceCaret=4;
 store.setOrCreate('editorVerified',true);store.setOrCreate('voicePhase','review');store.setOrCreate('voiceText','voice');
 return {s,store,load,native,lose:()=>{lose=true;},missing:()=>{readbackMissing=true;},restrict:()=>{security=0;},timeout:()=>timer?.(),counts:()=>({reads,writes,network,clipReads}),doc:()=>doc};
}
(async()=>{
 // Neither recognizer may wait for its peer to finish before starting.
 {
  const {s,native}=fixture();
  let releaseLocal,releaseNative;
  const ink=[[{x:0,y:0},{x:1,y:1}]];
  s.localInference={handwriting:()=>new Promise(resolve=>{releaseLocal=resolve;})};
  native.imeActorLiveCall=op=>{assert.equal(op,'ink_candidates');return new Promise(resolve=>{releaseNative=resolve;});};
  const pending=s.inkReader(ink);
  assert.equal(typeof releaseLocal,'function');assert.equal(typeof releaseNative,'function');
  releaseNative('["八","人"]');releaseLocal(['人']);
  assert.deepEqual([...await pending],['人','八']);
  const fallback=fixture(new Error('model unavailable'));
  fallback.native.imeActorLiveCall=async()=>'["人","八"]';
  assert.deepEqual([...await fallback.s.inkCandidates({strokes:ink})],['人','八']);
  native.imeActorLiveCall=async()=>{throw new Error('native unavailable');};
  s.localInference={handwriting:async()=>['人']};
  assert.deepEqual([...await s.inkReader(ink)],['人']);
 }
// Ordinary editors have no semantic proof provider and must still support local handwriting.
 {
  const {s,store,native}=fixture();
  store.setOrCreate('voicePhase','idle');
  let doc='base',cursor=4,start=4,choices=[];
  native.imeActorLiveCall=async op=>{assert.equal(op,'ink_candidates');return '["人","八"]';};
  Object.assign(s.client,{
   getTextIndexAtCursorSync:()=>cursor,getForwardSync:n=>doc.slice(cursor-n,cursor),
   selectByRangeSync:range=>{assert.equal(range.end,cursor);start=range.start;},
   insertTextSync:text=>{doc=doc.slice(0,start)+text+doc.slice(cursor);cursor=start+=text.length;},
   insertText:async text=>{s.client.insertTextSync(text);return true;}
  });
  const write=()=>s.commitInk([[{x:0,y:0},{x:1,y:1}]],()=>true,rows=>{choices=rows;});
  write();await s.queue;assert.equal(doc,'base人');assert.deepEqual([...choices],['人','八']);
  s.replaceInk('八');await s.queue;assert.equal(doc,'base八');
  write();await s.queue;assert.equal(doc,'base八人');
  cursor=5;s.replaceInk('八');await s.queue;assert.equal(doc,'base八人');
  store.setOrCreate('password',true);write();await s.queue;assert.equal(doc,'base八人');
  const keys=[];s.rimeOperation=(op,arg)=>keys.push([op,arg]);s.playKeySound=()=>{};
  store.setOrCreate('chinese',true);store.setOrCreate('password',false);
  cursor=doc.length;start=cursor;
  for(const digit of '123456789')s.actorLiteral(digit);
  await s.queue;assert.equal(doc,'base八人123456789');assert.deepEqual(keys,[]);
  // A ready Rime session must not turn number keys into candidate shortcuts.
  s.rimeSession='fixture-session';
  for(const digit of '123456789')s.actorLiteral(digit);
  await s.queue;assert.equal(doc,'base八人123456789123456789');assert.deepEqual(keys,[]);
  s.t9Key('2');assert.deepEqual(keys.at(-1),['t9','2']);
  console.log('Ordinary editor handwriting, stale caret, password and 1–9 literal input PASS');
 }
 // Hide/show cannot admit either writer until old actor has drained. Late Unknown
 // persists without its renderer, even if attachment changes while closing.
 for(const unknown of [false,true]){
  const f=fixture();let release;let closed=0;let starts=0;let decoderClosed=0;
  const old={blocked:false,closeAndWait:()=>{closed++;return new Promise(r=>{release=r;});}};
  f.s.live=old;f.s.liveDecoder={close:()=>decoderClosed++};
  // Preserve admission predicate while avoiding native setup in this injected lifecycle.
  f.s.maybeStartLive=()=>{if(!f.s.actorSuspended&&!f.s.liveQuarantined)starts++;};
  f.s.suspendActor();assert.equal(closed,1);assert.equal(f.s.liveQuarantined,true);
  f.s.resumeActor();assert.equal(starts,0);assert.equal(decoderClosed,0);
  await assert.rejects(f.s.writeText(f.s.client,'legacy'),/事务/);
  f.s.liveQuarantined=false;assert.equal(f.s.liveQuarantined,true,'new attachment cannot erase closing');
  if(unknown){old.blocked=true;f.s.writerOwner.quarantine();}
  release();await flush();assert.equal(decoderClosed,1);
  assert.equal(f.s.liveQuarantined,unknown);assert.equal(starts,unknown?0:1);
  if(unknown){f.s.resumeActor();assert.equal(starts,0);f.s.liveQuarantined=false;assert.equal(f.s.liveQuarantined,false);}
 }
 // Keep constructor faults visible; unavailable inference is modeled in the mock.
 {
  const constructorFault=new Error('inference constructor failed');const f=fixture(constructorFault);
  assert.throws(()=>f.s.localLane(),error=>error===constructorFault);
 }
 // A known selection must never be replaced, including an unknown recording caret
 // or a selection that appears after confirmation while the write is queued.
 let f;
 for(const voiceCaret of [4,-1])for(const queued of [false,true]){
  f=fixture();f.s.voiceCaret=voiceCaret;
  if(queued)f.s.confirmVoice();
  f.s.selectionBegin=0;f.s.selectionEnd=4;
  if(!queued)f.s.confirmVoice();
  await flush();
  assert.equal(f.counts().writes,0);assert.equal(f.doc(),'base');assert.equal(f.store.get('voicePhase'),'preview_only');assert.equal(f.store.get('voiceText'),'voice');assert.equal(f.s.liveQuarantined,false);
 }
  for(const queued of [false,true])for(const reason of ['commitNeedsConfirmation','connected','writeInFlight','pendingCommit','client','mode','permission']){
   f=fixture();
   if(queued)f.s.confirmVoice();
   if(reason==='client')f.s.client={};
   else if(reason==='mode')f.s.modeEpoch++;
   else if(reason==='permission')f.restrict();
   else f.store.setOrCreate(reason,reason!=='connected');
   if(!queued)f.s.confirmVoice();
   await flush();
   assert.equal(f.counts().writes,0,`${reason} queued=${queued}`);
   assert.equal(f.doc(),'base');
   assert.equal(f.s.pendingEdits,0);
  }
  // The ordinary grant does not require or synthesize transactional readback.
 f=fixture();f.missing();f.s.voiceCaret=-1;f.s.selectionBegin=-1;f.s.selectionEnd=-1;
 f.s.confirmVoice();f.s.confirmVoice();await flush();assert.equal(f.counts().writes,1);
 assert.equal(f.doc(),'basevoice');assert.equal(f.counts().reads,0);
 assert.equal(f.store.get('voicePhase'),'idle');
 f.store.setOrCreate('voicePhase','review');f.store.setOrCreate('voiceText','voice');f.s.confirmVoice();await flush();assert.equal(f.counts().writes,1,'same result never reauthorized');
 // Even if the editor applied the text, lost ACK must quarantine and retain the draft.
 f=fixture();f.lose();f.s.confirmVoice();await flush();let queuedWrites=0;f.s.perform('queued legacy write',async()=>{queuedWrites++;return true;});f.missing();f.timeout();await flush();
 assert.equal(f.store.get('voicePhase'),'outcome_unknown');assert.equal(f.store.get('voiceText'),'voice');assert.equal(f.s.liveQuarantined,true);assert.equal(queuedWrites,0);assert.equal(f.s.queueEpoch,1);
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

// Execute the production API-23 port, with an injected InputClient (not a phone test).
const assert=require('node:assert/strict');
const fs=require('node:fs');const path=require('node:path');const vm=require('node:vm');
const ts=require(process.argv[2]);const root=path.resolve(__dirname,'../entry/src/main/ets/imeactor');
function load(name,extra={}){
 const source=fs.readFileSync(path.join(root,name),'utf8');
 const code=ts.transpileModule(source,{compilerOptions:{target:ts.ScriptTarget.ES2020,module:ts.ModuleKind.CommonJS}}).outputText;
 const exports={};vm.runInNewContext(code,{exports,require:key=>{if(key in extra)return extra[key];throw Error(key);},setTimeout,clearTimeout,console,Date,Promise},{filename:name});return exports;
}
const backend=load('ImeBackendExecutor.ts');
const {HarmonyImeLivePort}=load('HarmonyImeLivePort.ets',{'./ImeBackendExecutor':backend,'./HarmonySpeechPreedit':{},'@kit.BasicServicesKit':{systemDateTime:{TimeType:{STARTUP:0},getUptime:()=>Date.now()}},'@kit.IMEKit':{inputMethodEngine:{PATTERN_PASSWORD:1,PATTERN_PASSWORD_NUMBER:2,PATTERN_PASSWORD_SCREEN_LOCK:3,PATTERN_NEW_PASSWORD:4}}});
async function test(selected,deliver=true){
 let doc='甲🙂旧乙',begin=1,end=selected?4:1,cursor=end;
 let observation={begin,end,text:doc};let port;let commits=0;
 function emit(){const event={begin,end,text:doc};setTimeout(()=>{observation=event;port.observeMetadata(event.begin,event.end,event.text);},0);}
 const client={getEditorAttributeSync:()=>({bundleName:'test.editor',windowId:1,inputPattern:0}),getTextIndexAtCursorSync:()=>cursor,getForwardSync:()=>doc.slice(0,cursor),getBackwardSync:()=>doc.slice(cursor),selectByRangeSync:range=>{begin=range.start;end=range.end;cursor=end;if(deliver)emit();},insertTextSync:text=>{doc=doc.slice(0,begin)+text+doc.slice(end);begin+=text.length;end=begin;cursor=end;commits++;emit();}};
 // Explicit semantic evidence fixture: this is NOT provided by API 23 strings.
 const semantic=()=>({editor:'10',document:doc,begin,end,plainText:true,composingRegion:false,revision:'semantic-v1'});
 for(const evidence of [undefined,()=>undefined,()=>({...semantic(),plainText:false}),()=>({...semantic(),composingRegion:true}),()=>({...semantic(),document:'stale'}),()=>({...semantic(),revision:''})]){
  const denied=new HarmonyImeLivePort(client,'10',()=>true,()=>true,()=>observation,evidence);
  assert.equal(denied.readNow(),undefined);assert.equal(commits,0);
 }
 port=new HarmonyImeLivePort(client,'10',()=>true,()=>true,()=>observation,semantic);
 function grant(snapshot,kind,text,range,expected,selection,transaction){return {scope:{session:'1',generation:'1',revision:String(transaction)},token:{session:'1',transaction:String(transaction),attempt:'1'},expected:snapshot.state,replace:range,text,kind,consume_end:0,expected_inserted:expected,selection_after:selection};}
 const before=port.readNow();assert.ok(before);
 // Capability revoked between claim and the actual editor operation: zero mutation.
 let revokedEvidence=false;
 const revoked=new HarmonyImeLivePort(client,'10',()=>true,()=>true,()=>observation,()=>revokedEvidence?undefined:semantic());
 const denied=await revoked.execute(grant(before,'delete','',{start:0,end:4},doc,undefined,99),async()=>{revokedEvidence=true;return true;});
 assert.equal(denied.outcome,'not_applied');assert.equal(commits,0);assert.equal(doc,'甲🙂旧乙');
 const deleted=await port.execute(grant(before,'delete','',selected?{start:1,end:3}:{start:0,end:4},selected?'🙂旧':'甲🙂旧乙',undefined,1),async()=>true);
 assert.equal(deleted.outcome,'applied');assert.equal(doc,selected?'甲乙':'');
 const snapshot=deleted.snapshot;await new Promise(resolve=>setTimeout(resolve,0));
 const restored=await port.execute(grant(snapshot,'suggestion',selected?'🙂旧':'甲🙂旧乙',snapshot.state.selection,'',{start:1,end:selected?3:1},2),async()=>true);
 assert.equal(restored.outcome,selected&&!deliver?'outcome_unknown':'applied');assert.equal(doc,'甲🙂旧乙');assert.equal(commits,2);
 if(deliver){assert.equal(begin,1);assert.equal(end,selected?4:1);assert.equal(restored.snapshot.state.selection.end,selected?3:1);}
}
(async()=>{await test(false);await test(true);await test(true,false);console.log('Production Harmony InputClient port: clear suffix, selection restore, missing selection receipt -> Unknown: 3 passed');})().catch(error=>{console.error(error);process.exitCode=1;});

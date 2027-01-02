// Real Rust C ABI + real TS integration coordinator; only OS document/client and decoder mocked.
const assert=require('node:assert/strict');
const {spawn}=require('node:child_process');
const readline=require('node:readline');
const path=require('node:path');
const {ImeLiveController}=require(process.argv[2]);
const {ImeWriterOwner}=require(path.join(path.dirname(process.argv[2]),'ImeWriterOwner.js'));
const runner=spawn('python3',[path.resolve(__dirname,'../tests/ime-actor/live_cabi_runner.py')],{env:process.env,stdio:['pipe','pipe','inherit']});
const waiting=[];
readline.createInterface({input:runner.stdout}).on('line',line=>{if(process.env.IME_LIVE_TRACE)console.error('FIXTURE_NATIVE',line);const next=waiting.shift();if(next)next.resolve(line);});
runner.on('error',error=>{while(waiting.length)waiting.shift().reject(error);});
runner.on('exit',()=>{while(waiting.length)waiting.shift().reject(Error('native runner exited'));});
function native(operation,handle,payload){if(operation==='dispatch'){const body=JSON.parse(payload).command;if(body.command==='native_glide_decode')assert.equal(body.dictionary,undefined);if(body.command==='predict_next')assert.ok((body.dictionary||[]).length<=16);}return new Promise((resolve,reject)=>{waiting.push({resolve,reject});runner.stdin.write(JSON.stringify({operation,handle,payload})+'\n');});}
function deferred(){let resolve;const promise=new Promise(r=>resolve=r);return {promise,resolve};}
function bounded(promise){let timer;return Promise.race([promise,new Promise((_,reject)=>{timer=setTimeout(()=>reject(Error('provider admission timeout')),10000);})]).finally(()=>clearTimeout(timer));}
class Editor{
 constructor(){this.text='';this.caret=0;this.selectionEnd=undefined;this.version=1;this.editor='10';this.writes=0;this.deletes=0;this.unknown=false;this.gate=undefined;this.entered=deferred();}
 async capture(){const chars=Array.from(this.text);return {state:{editor:this.editor,document_revision:String(this.version),selection:{start:this.caret,end:this.selectionEnd===undefined?this.caret:this.selectionEnd},field:'normal',verified:true,composing_region:false,document:this.text},before:chars.slice(0,this.caret).join(''),after:chars.slice(this.selectionEnd===undefined?this.caret:this.selectionEnd).join('')};}
 async execute(grant,claim){this.entered.resolve();if(this.gate)await this.gate.promise;const before=await this.capture();if(!await claim(before))return {outcome:'not_applied',snapshot:before,replaced:''};
  const chars=Array.from(this.text),a=grant.replace.start,b=grant.replace.end;const replaced=chars.slice(a,b).join('');if(grant.kind!=='cursor')this.text=chars.slice(0,a).join('')+grant.text+chars.slice(b).join('');this.caret=grant.selection_after?.start??a+Array.from(grant.text).length;this.selectionEnd=grant.selection_after&&grant.selection_after.end!==grant.selection_after.start?grant.selection_after.end:undefined;this.version++;this.writes++;
  if(this.receiptGate){this.receiptReady.resolve();await this.receiptGate.promise;}
  return {outcome:this.unknown?'outcome_unknown':'applied',snapshot:await this.capture(),replaced};}
 async backspace(){this.deletes++;}
}
function harness(english=false,editor=new Editor(),pro={},cloud=undefined,ai=undefined,history=()=>[],personalization=true,decodeFixture=undefined){ const owner=new ImeWriterOwner();const decoded=[]; const frames=[];const awaiting=[];const studios=[];const studioAwaiting=[];
 const model=new ImeLiveController(native,editor,async raw=>{decoded.push(raw);if(decodeFixture)return decodeFixture(raw);return !english&&['nihao',"ni'hao"].includes(raw)?['你好']:raw==='zong'?['总']:raw==='zhong'?['中']:raw==='hanyu'?['汉语']:raw==='ning'?['宁']:raw==='wqiy'?['你']:raw==='zhang'?['张','张三']:!english&&raw==='hello'?['喝咯']:raw==='page'?Array.from({length:12},(_,i)=>`候选${i+1}`):[];},(raw,rows,hint)=>{
  const frame={raw,rows,hint};if(process.env.IME_LIVE_TRACE)console.error('FIXTURE_RENDER',frame);frames.push(frame);for(let i=awaiting.length-1;i>=0;i--)if(awaiting[i].predicate(frame)){const [entry]=awaiting.splice(i,1);clearTimeout(entry.timer);entry.resolve(frame);}
 },()=>{},personalization,false,english,pro,state=>{studios.push(state);for(let i=studioAwaiting.length-1;i>=0;i--)if(studioAwaiting[i].predicate(state)){const [e]=studioAwaiting.splice(i,1);clearTimeout(e.timer);e.resolve(state);}},cloud,async before=>before==='你好'?['世界']:before==='hello '?['world']:[],ai,history,()=>owner.quarantine());
 const wait=predicate=>{const old=frames.find(predicate);if(old)return Promise.resolve(old);return new Promise((resolve,reject)=>{const entry={predicate,resolve,timer:setTimeout(()=>reject(Error('render timeout')),10000)};awaiting.push(entry);});};
 const waitStudio=predicate=>{const old=studios.find(predicate);if(old)return Promise.resolve(old);return new Promise((resolve,reject)=>{const e={predicate,resolve,timer:setTimeout(()=>reject(Error('studio timeout')),10000)};studioAwaiting.push(e);});};
 model.start('{"dataset":"101","replica":"auto"}');return {editor,model,owner,wait,frames,decoded,studios,waitStudio};
}
(async()=>{
 if(process.argv.includes('--explicit-send')) {
   const ai=async(handle,frame)=>{
     const reply=JSON.parse(await native('dispatch',handle,frame));
     assert.ok(JSON.parse(reply.response).events.some(e=>e.event==='ai_work'));
     return JSON.stringify({ok:true,value:'润色结果'});
   };
   for(const mode of ['draft','selection','cancel','edit','focus','language','expired']) {
     const editor=new Editor();
     if(mode==='selection'){editor.text='前原文后';editor.caret=1;editor.selectionEnd=3;}
     const h=harness(false,editor,{ai_panel:true},undefined,ai);
     await h.wait(f=>f.raw==='');
     if(mode!=='selection'){h.model.input('原文');await h.wait(f=>f.raw==='原文');}
     editor.gate=deferred();h.model.generateAi('polish',true);await bounded(editor.entered.promise);
     const now=Date.now;
     if(mode==='cancel')h.model.cancelAi();
     if(mode==='edit')h.model.input('新');
     if(mode==='focus')h.model.observe();
     if(mode==='language')h.model.setTranslationLanguage('ja');
     if(mode==='expired')Date.now=()=>now()+61000;
     editor.gate.resolve();await h.model.tail;Date.now=now;
     h.model.applyAi(false);await h.model.tail;
     assert.equal(editor.writes,['draft','selection'].includes(mode)?1:0,mode);
     if(editor.writes)assert.equal(editor.text,mode==='selection'?'前润色结果后':'润色结果');
     await h.model.closeAndWait();
   }
   for(const mode of ['send','preview','cancel','language','edit']) {
     const h=harness(false,new Editor(),{translation:true});
     await h.wait(f=>f.raw==='');h.model.input('nihao');
     await h.wait(f=>f.rows.some(r=>r.text==='你好'));
     if(mode==='preview'){
       h.model.adoptTranslationSource();await h.waitStudio(s=>s.preview==='hello');
     }else{
       h.editor.gate=deferred();h.model.adoptTranslationSource(true);await bounded(h.editor.entered.promise);
       if(mode==='cancel')h.model.cancelTranslation();
       if(mode==='language')h.model.setTranslationLanguage('ja');
       if(mode==='edit')h.model.input('新');
       h.editor.gate.resolve();await h.model.tail;h.model.commitTranslation();await h.model.tail;
     }
     assert.equal(h.editor.writes,mode==='send'?1:0,mode);
     if(mode==='send')assert.equal(h.editor.text,'hello');
     await h.model.closeAndWait();
   }
   console.log('Explicit AI and translation sends: 12 scenarios PASS');runner.stdin.end();return;
 }
 // Exercise the published actor rows and the later local segment refresh together.
 if(process.argv.includes('--sentence-groups')) {
   const source='woxiangqubeijing';
   const sentences=['我想去北京','我想去背景','我想去北景'];
   const test=harness(false,new Editor(),{},undefined,undefined,()=>[],true,raw=>raw===source?sentences:[]);
   await test.wait(f=>f.raw==='');
   test.model.pinyinComplete=part=>['wo','xiang','qu','bei','jing'].includes(part);

   test.model.segmentDecoder=async raw=>raw===source?new Map([
     ...sentences.map(text=>[text,'']),['我想','qubeijing'],['我想去','beijing']
   ]):new Map();
   test.model.input(source);
   const frame=await test.wait(f=>f.raw===source&&f.rows.some(r=>r.id.startsWith('segment:')&&r.text==='我想'));
   const labels=frame.rows.filter(r=>r.id!=='0').map(r=>r.text);
   assert.deepEqual(labels,[...sentences,'我想去','我想']);
   const prefix=frame.rows.find(r=>r.text==='我想');
   test.model.choose(prefix);
   await test.wait(f=>f.raw==='我想qubeijing');
   assert.equal(test.editor.writes,0);
   assert.equal(test.editor.text,'');
   await test.model.closeAndWait();
   console.log('PASS live sentence order, partial selection and zero editor writes');
   runner.stdin.end(); return;
 }
 // Continuous handwriting uses confirmed writes and only replaces the last matching commit.
 const ink=harness(false,new Editor(),{handwriting:true});
 await ink.wait(f=>f.raw==='');
 const person=[[{x:0.55,y:0.1},{x:0.4,y:0.6},{x:0.1,y:0.9}],
   [{x:0.5,y:0.4},{x:0.7,y:0.7},{x:0.9,y:0.9}]];
 const localChoices=JSON.parse(await native('ink_candidates','',JSON.stringify({strokes:person})));
 assert.equal(localChoices[0],'人');
 assert.ok(localChoices.includes('八'));
 assert.deepEqual(JSON.parse(await native('ink_candidates','','{}')),[]);
 assert.ok(JSON.parse(await native('t9_queries','','64426')).includes("ni'hao"));
 assert.deepEqual(JSON.parse(await native('t9_queries','','10')),[]);
 let alternatives=[];
 ink.model.commitInk(person,()=>true,choices=>{alternatives=choices;});
 await ink.wait(()=>ink.editor.writes===1 && alternatives.length>0);
 assert.equal(ink.editor.text,'人');
 assert.equal(alternatives[0],'人');
 assert.ok(alternatives.includes('八'));
 ink.frames.length=0;
 ink.model.replaceInk('八');
 await ink.wait(()=>ink.editor.writes===3);
 assert.equal(ink.editor.text,'八');
 ink.frames.length=0;
 ink.model.commitInk(person,()=>true,()=>{});
 await ink.wait(()=>ink.editor.writes===4);
 assert.equal(ink.editor.text,'八人');
 ink.editor.caret=0;
 ink.editor.version++;
 ink.model.replaceInk('八');
 ink.model.insertLiteral('7');
 await ink.wait(()=>ink.editor.writes===5);
 assert.equal(ink.editor.text,'7八人');
 await ink.model.closeAndWait();
 console.log('Continuous ink, alternate, next character, stale caret and literal digit PASS');
 // Actual C ABI transaction: write dispatched, hide closes actor, then late Unknown.
 // No renderer delivery is needed to persist owner-level quarantine.
 for(const failure of ['discard-render','state','ack']){
  const delayed=new Editor();delayed.unknown=true;delayed.receiptGate=deferred();delayed.receiptReady=deferred();
  const closing=harness(false,delayed);await closing.wait(f=>f.raw==='');
  closing.model.insertLiteral('迟到');await bounded(delayed.receiptReady.promise);
  closing.model.native=(op,handle,payload)=>{
   if(failure==='state'&&op==='state')return Promise.reject(Error('lost state receipt'));
   if(failure==='ack'&&op==='dispatch_revoked'&&JSON.parse(payload).command.command==='ack_host_write')return Promise.reject(Error('lost ack'));
   return native(op,handle,payload);
  };
  const drain=closing.owner.retire(()=>closing.model.closeAndWait(),()=>closing.model.blocked);
  assert.equal(closing.owner.blocked,true);closing.owner.newEditor();assert.equal(closing.owner.blocked,true);
  closing.model.render=()=>{}; // Old UI discards every callback, as InputSession does.
  delayed.receiptGate.resolve();await bounded(drain);
  assert.equal(closing.owner.blocked,true);assert.equal(delayed.writes,1);
  closing.model.insertLiteral('重复');assert.equal(delayed.writes,1);
 }
 console.log('Late Unknown after close: production controller/C ABI persists session-owner barrier without renderer PASS');
 let local=harness(false,new Editor(),{},undefined,undefined,()=>[],false);await local.wait(f=>f.raw==='');local.model.input('zhang');let named=await local.wait(f=>f.rows.some(r=>r.text==='张三'));assert.equal(local.editor.writes,0);local.frames.length=0;local.model.choose(named.rows.find(r=>r.text==='张三'));await local.wait(()=>local.editor.writes===1);assert.equal(local.editor.text,'张三');local.frames.length=0;local.model.backspace();await local.wait(f=>f.raw==='zhang'&&local.editor.writes===2&&local.editor.text==='');await local.model.closeAndWait();
 console.log('Phase twenty D local contact name: zero-write preview, explicit candidate transaction/ack and Undo with learning disabled C ABI PASS');
 let h=harness();await h.wait(f=>f.raw==='');
 for(const c of 'nihao')h.model.input(c);
 let rows=await h.wait(f=>f.raw==='nihao'&&f.rows.some(r=>r.text==='你好'));
 h.model.choose(rows.rows.find(r=>r.text==='你好'));
 await h.wait(f=>f.rows.some(r=>r.id==='prediction'&&r.text==='世界'));
 assert.equal(h.editor.text,'你好');assert.equal(h.editor.writes,1);
 h.frames.length=0;h.model.backspace();await h.wait(f=>f.raw==='nihao'&&f.rows.some(r=>r.text==='你好'));
 assert.equal(h.editor.text,'');assert.equal(h.editor.writes,2);assert.equal(h.editor.deletes,0);await h.model.closeAndWait();

 h=harness();await h.wait(f=>f.raw==='');h.editor.unknown=true;h.model.input('nihao');
 rows=await h.wait(f=>f.rows.some(r=>r.text==='你好'));h.model.choose(rows.rows.find(r=>r.text==='你好'));
 await h.wait(()=>h.model.blocked);assert.equal(h.model.canHandoff(),false);h.model.input('x');h.model.backspace();assert.equal(h.editor.writes,1);assert.equal(h.editor.deletes,0);await h.model.closeAndWait();

 h=harness();await h.wait(f=>f.raw==='');h.model.input('nihao');rows=await h.wait(f=>f.rows.some(r=>r.text==='你好'));
 h.editor.gate=deferred();h.model.choose(rows.rows.find(r=>r.text==='你好'));await h.editor.entered.promise;
 h.frames.length=0;h.editor.editor='20';h.editor.text='new';h.editor.caret=3;h.editor.version++;h.model.observe();h.editor.gate.resolve();
 await h.wait(f=>f.raw==='');assert.equal(h.editor.writes,0);assert.equal(h.editor.text,'new');await h.model.closeAndWait();

 h=harness();await h.wait(f=>f.raw==='');const emoji='👩🏽‍💻';h.model.input(emoji);rows=await h.wait(f=>f.raw===emoji&&f.rows.some(r=>r.id==='0'));
 h.frames.length=0;h.model.choose(rows.rows.find(r=>r.id==='0'));await h.wait(f=>h.editor.writes===1&&f.raw==='');assert.equal(h.editor.text,emoji);
 h.frames.length=0;h.model.backspace();await h.wait(f=>f.raw===emoji);assert.equal(h.editor.text,'');assert.equal(h.editor.writes,2);await h.model.closeAndWait();
 h=harness(true);await h.wait(f=>f.raw==='');h.model.input('hello');await h.wait(f=>f.raw==='hello');h.model.space();
 rows=await h.wait(f=>f.rows.some(r=>r.id==='prediction'&&r.text==='world'));assert.equal(h.editor.text,'hello ');assert.equal(h.editor.writes,1);
 h.frames.length=0;h.model.adopt(rows.rows.find(r=>r.id==='prediction'&&r.text==='world'),true);await h.wait(f=>h.editor.writes===2&&f.raw==='');assert.equal(h.editor.text,'hello world');await h.model.closeAndWait();
 h=harness(true);await h.wait(f=>f.raw==='');h.model.input('hello');await h.wait(f=>f.raw==='hello');h.model.space();
 rows=await h.wait(f=>f.rows.some(r=>r.id==='prediction'));const oldPrediction=rows.rows.find(r=>r.id==='prediction');
 h.frames.length=0;h.editor.caret=0;h.editor.version++;h.model.observe();await h.wait(f=>f.raw==='');
 h.model.adopt(oldPrediction,true);h.model.input('x');await h.wait(f=>f.raw==='x');assert.equal(h.editor.text,'hello ');assert.equal(h.editor.writes,1);await h.model.closeAndWait();
 const selected=new Editor();selected.text='甲🙂旧乙';selected.caret=1;selected.selectionEnd=3;
 h=harness(false,selected);await h.wait(f=>f.raw==='');h.model.input('nihao');rows=await h.wait(f=>f.rows.some(r=>r.text==='你好'));
 h.frames.length=0;h.model.choose(rows.rows.find(r=>r.text==='你好'));await h.wait(f=>h.editor.writes===1&&f.raw==='');assert.equal(h.editor.text,'甲你好乙');
 h.frames.length=0;h.model.backspace();await h.wait(f=>f.raw==='nihao');assert.equal(h.editor.text,'甲🙂旧乙');assert.equal(h.editor.writes,2);await h.model.closeAndWait();
 const deleting=new Editor();deleting.text='甲👩🏽‍💻乙';deleting.caret=5;h=harness(false,deleting);await h.wait(f=>f.raw==='');
 h.frames.length=0;h.model.backspace();await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,'甲乙');
 h.frames.length=0;h.model.backspace();await h.wait(()=>h.editor.writes===2);assert.equal(h.editor.text,'乙');assert.equal(h.editor.deletes,0);await h.model.closeAndWait();
 h=harness(true);await h.wait(f=>f.raw==='');h.model.glide([{x:0.60,y:0.50},{x:0.25,y:0.17},{x:0.90,y:0.50},{x:0.85,y:0.17}]);
 rows=await h.wait(f=>f.rows.some(r=>r.id==='glide'&&r.text==='hello'));h.frames.length=0;h.model.adopt(rows.rows.find(r=>r.text==='hello'));await h.wait(f=>h.editor.writes===1&&f.raw==='');assert.equal(h.editor.text,'hello');
 h.frames.length=0;h.model.backspace();await h.wait(f=>f.raw==='hello');assert.equal(h.editor.text,'');assert.equal(h.decoded.includes('hello'),false);await h.model.closeAndWait();
 h=harness();await h.wait(f=>f.raw==='');h.frames.length=0;h.model.glide([{x:.70,y:.83},{x:.75,y:.17},{x:.60,y:.50},{x:.10,y:.50},{x:.85,y:.17}]);
 rows=await h.wait(f=>f.rows.some(r=>r.id==='glide'&&r.text==='你好'));assert.ok(h.decoded.includes('nihao'));assert.ok(!rows.rows.some(r=>r.text==='nihao'));h.model.adopt(rows.rows.find(r=>r.text==='你好'));await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,'你好');await h.model.closeAndWait();
 for(const raw of ['nh','nhao','nih']){h=harness();await h.wait(f=>f.raw==='');h.model.input(raw);rows=await h.wait(f=>f.rows.some(r=>r.text==='你好'));assert.ok(h.decoded.includes('nihao'));h.model.choose(rows.rows.find(r=>r.text==='你好'));await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,'你好');await h.model.closeAndWait();}
 h=harness();await h.wait(f=>f.raw==='');h.model.input('nihao');await h.wait(f=>f.rows.some(r=>r.text==='你好'));h.frames.length=0;h.model.clearField();await h.wait(f=>f.rows.some(r=>r.id==='clear_recall'));assert.equal(h.editor.writes,0);h.frames.length=0;h.model.clearField(true);await h.wait(f=>f.raw==='nihao'&&f.rows.some(r=>r.text==='你好'));assert.equal(h.editor.writes,0);await h.model.closeAndWait();
 for(const selected of [false,true]){
  const editor=new Editor();editor.text='甲🙂旧乙';editor.caret=1;editor.selectionEnd=selected?3:undefined;
  h=harness(false,editor);await h.wait(f=>f.raw==='');h.frames.length=0;
  h.model.clearField();await h.wait(f=>f.rows.some(r=>r.id==='clear_recall'));assert.equal(editor.text,selected?'甲乙':'');assert.equal(editor.writes,1);
  h.frames.length=0;h.model.clearField(true);await h.wait(()=>editor.writes===2);assert.equal(editor.text,'甲🙂旧乙');assert.equal(editor.caret,1);assert.equal(editor.selectionEnd,selected?3:undefined);await h.model.closeAndWait();
 }
 for(const unknown of [false,true]){
  const editor=new Editor();editor.text='before suffix';editor.caret=3;editor.unknown=unknown;h=harness(false,editor);await h.wait(f=>f.raw==='');h.frames.length=0;
  h.model.clearField();await h.wait(f=>unknown?h.model.blocked:f.rows.some(r=>r.id==='clear_recall'));
  if(!unknown){editor.text='external';editor.caret=8;editor.version++;h.model.observe();}
  h.model.clearField(true);h.model.input('z');if(!unknown)await h.wait(f=>f.raw==='z');assert.equal(editor.writes,1);await h.model.closeAndWait();
 }
 h=harness(true);await h.wait(f=>f.raw==='');h.model.symbolInput('page','@');
 let symbolPage=await bounded(new Promise(resolve=>h.model.symbolLayout('page',resolve)));assert.equal(symbolPage[4],'@');
 let symbolSidebar=await bounded(new Promise(resolve=>h.model.symbolLayout('sidebar',resolve)));assert.equal(symbolSidebar[4],'、');assert.equal(h.editor.text,'@');h.model.symbolInput('page','……');await bounded(new Promise(resolve=>h.model.symbolLayout('page',resolve)));assert.equal(h.editor.text,'@……');assert.equal(h.editor.writes,2);await h.model.closeAndWait();
 const gestureEditor=new Editor();gestureEditor.text='hello world!';gestureEditor.caret=11;h=harness(false,gestureEditor);await h.wait(f=>f.raw==='');
 for(const [steps,text,writes] of [[1,'hello !',1],[2,'!',2],[1,'hello !',3]]){h.frames.length=0;h.model.deleteGesture(steps);await h.wait(f=>f.rows.some(r=>r.id==='delete_recall')&&h.editor.writes===writes);assert.equal(h.editor.text,text);}
 h.frames.length=0;h.model.deleteGesture(1,true);await h.wait(f=>f.rows.some(r=>r.id==='delete_recall'));h.frames.length=0;h.model.deleteGesture(0,true,true);await h.wait(()=>h.editor.writes===4);assert.equal(h.editor.text,'hello world!');
 h.frames.length=0;h.model.deleteGesture(1,true);await h.wait(()=>h.editor.writes===5);h.editor.text='changed';h.editor.caret=7;h.editor.version++;h.model.observe();await h.wait(f=>f.raw==='');h.model.deleteGesture(0,true,true);h.model.input('z');await h.wait(f=>f.raw==='z');assert.equal(h.editor.writes,5);assert.equal(h.editor.text,'changed');await h.model.closeAndWait();
 h=harness();await h.wait(f=>f.raw==='');h.frames.length=0;h.model.input('(');await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,'（）');assert.equal(h.editor.caret,1);
 h.frames.length=0;h.model.input(')');await h.wait(()=>h.editor.writes===2);assert.equal(h.editor.text,'（）');assert.equal(h.editor.caret,2);
 h.frames.length=0;h.model.moveCursor(-1);await h.wait(()=>h.editor.writes===3);assert.equal(h.editor.caret,1);assert.equal(h.editor.text,'（）');await h.model.closeAndWait();
 h=harness();await h.wait(f=>f.raw==='');h.model.offerSuggestions('验证码 123456');rows=await h.wait(f=>f.rows.some(r=>r.id.startsWith('suggestion:')));const chip=rows.rows[0];h.frames.length=0;h.model.chooseSuggestion(chip);await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,'123456');h.frames.length=0;h.model.chooseSuggestion(chip);h.model.input('x');await h.wait(f=>f.raw==='x');assert.equal(h.editor.writes,1);await h.model.closeAndWait();
 h=harness();await h.wait(f=>f.raw==='');h.model.input('nihao');rows=await h.wait(f=>f.rows.some(r=>r.text==='你好'));const rejected=rows.rows.find(r=>r.text==='你好');h.frames.length=0;h.model.candidateAction(rejected,'block');await h.wait(f=>f.raw==='nihao'&&!f.rows.some(r=>r.text==='你好'));h.model.choose(rejected);h.model.input('x');await h.wait(f=>f.raw==='nihaox');assert.equal(h.editor.writes,0);await h.model.closeAndWait();
 h=harness();await h.wait(f=>f.raw==='');h.model.input('page');await h.wait(f=>f.rows.some(r=>r.id==='page:1'));h.frames.length=0;h.model.showPage(1);rows=await h.wait(f=>f.rows.some(r=>r.text==='候选7'));h.frames.length=0;h.model.choose(rows.rows.find(r=>r.text==='候选7'));await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,'候选7');await h.model.closeAndWait();
 for(const scheme of ['wubi86','wubi98']){
  h=harness(false,new Editor(),{scheme,fuzzy:1023,t9:true});await h.wait(f=>f.raw==='');h.model.input('wqiy');rows=await h.wait(f=>f.raw==='wqiy'&&f.rows.some(r=>r.text==='你'));assert.equal(h.editor.writes,0);assert.ok(h.decoded.includes('wqiy'));assert.ok(!h.decoded.includes('ni'));h.frames.length=0;h.model.choose(rows.rows.find(r=>r.text==='你'));await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,'你');h.frames.length=0;h.model.backspace();await h.wait(f=>f.raw==='wqiy');assert.equal(h.editor.text,'');await h.model.closeAndWait();
 }
 console.log('Phase twenty C Wubi: 2 schemes, opaque table queries, preview with zero writes, explicit transaction commit/ack and Undo C ABI PASS');
 for(const [scheme,code]of [['flypy','nihc'],['natural','nihk'],['microsoft','nihk'],['sogou','nihk'],['abc','nihk'],['pyjj','nihd'],['ziguang','nihd']]){
  h=harness(false,new Editor(),{scheme});await h.wait(f=>f.raw==='');h.model.input(code);rows=await h.wait(f=>f.raw===code&&f.rows.some(r=>r.text==='你好'));h.frames.length=0;h.model.choose(rows.rows.find(r=>r.text==='你好'));await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,'你好');h.frames.length=0;h.model.backspace();await h.wait(f=>f.raw===code&&f.rows.some(r=>r.text==='你好'));assert.equal(h.editor.text,'');await h.model.closeAndWait();
 }
 for(const [penalty,present]of [[800,true],[5000,false]]){
  h=harness(false,new Editor(),{fuzzy:1,penalty});await h.wait(f=>f.raw==='');h.model.input('zong');rows=await h.wait(f=>f.rows.some(r=>r.text==='总'));assert.equal(rows.rows[0].text,'总');assert.equal(rows.rows.some(r=>r.text==='中'),present);await h.model.closeAndWait();
 }
 h=harness(false,new Editor(),{emoji:true});await h.wait(f=>f.raw==='');h.model.input('nihao');rows=await h.wait(f=>f.rows.some(r=>r.text==='👋'));assert.equal(rows.rows[0].text,'你好');h.frames.length=0;h.model.choose(rows.rows.find(r=>r.text==='👋'));await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,'👋');await h.model.closeAndWait();
 h=harness(false,new Editor(),{snippet_prefix:true,snippets:[{trigger:'a',template:'你好，普通问候',category:'问候'},{trigger:'b',template:'你好，置顶问候',category:'问候',pinned:true}]});await h.wait(f=>f.raw==='');h.model.input('nihao');rows=await h.wait(f=>f.rows.some(r=>r.text==='你好，置顶问候'));assert.equal(rows.rows[0].text,'你好');assert.ok(rows.rows.findIndex(r=>r.text==='你好，置顶问候')<rows.rows.findIndex(r=>r.text==='你好，普通问候'));assert.equal(h.editor.writes,0);h.frames.length=0;h.model.choose(rows.rows.find(r=>r.text==='你好，置顶问候'));await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,'你好，置顶问候');h.frames.length=0;h.model.backspace();await h.wait(f=>f.raw==='nihao');assert.equal(h.editor.text,'');await h.model.closeAndWait();
 h=harness(true,new Editor(),{templates:true,snippets:[{trigger:'addr',template:'地址 {date} {time}'}]});await h.wait(f=>f.raw==='');h.model.input('addr');rows=await h.wait(f=>f.rows.some(r=>r.text.startsWith('地址 ')));assert.match(rows.rows[0].text,/^地址 \d{4}-\d{2}-\d{2} \d{2}:\d{2}$/);h.frames.length=0;h.model.choose(rows.rows[0]);await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,rows.rows[0].text);h.frames.length=0;h.model.backspace();await h.wait(f=>f.raw==='addr');assert.equal(h.editor.text,'');await h.model.closeAndWait();
 h=harness(false,new Editor(),{scheme:'microsoft'});await h.wait(f=>f.raw==='');h.model.input('n');h.model.input(';');rows=await h.wait(f=>f.raw==='n;'&&f.rows.some(r=>r.text==='宁'));assert.equal(h.editor.writes,0);h.frames.length=0;h.model.choose(rows.rows.find(r=>r.text==='宁'));await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,'宁');await h.model.closeAndWait();
 h=harness(false,new Editor(),{t9:true});await h.wait(f=>f.raw==='');h.model.input('64426');rows=await h.wait(f=>f.rows.some(r=>r.id==='t9:ni'));h.frames.length=0;h.model.selectT9(rows.rows.find(r=>r.id==='t9:ni'));rows=await h.wait(f=>f.rows.some(r=>r.id==='t9:ni')&&f.rows.some(r=>r.text==='你好'));h.frames.length=0;h.model.choose(rows.rows.find(r=>r.text==='你好'));await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,'你好');h.frames.length=0;h.model.backspace();await h.wait(f=>f.raw==='64426');assert.equal(h.editor.text,'');await h.model.closeAndWait();
 h=harness();await h.wait(f=>f.raw==='');h.model.input('hanyu');rows=await h.wait(f=>f.rows.some(r=>r.text==='汉语'));const oldScript=rows.rows.find(r=>r.text==='汉语');h.frames.length=0;h.model.toggleScript();await h.wait(f=>f.raw==='hanyu'&&f.rows.some(r=>r.text==='漢語'));h.frames.length=0;h.model.choose(oldScript);h.model.toggleScript();rows=await h.wait(f=>f.rows.some(r=>r.text==='汉语'&&r.revision!==oldScript.revision));assert.equal(h.editor.writes,0);h.frames.length=0;h.model.choose(rows.rows.find(r=>r.text==='汉语'));await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,'汉语');await h.model.closeAndWait();
 h=harness(false,new Editor(),{clipboard:true});await h.wait(f=>f.raw==='');h.model.showClipboard('hello🙂',false);rows=await h.wait(f=>f.rows.some(r=>r.id.startsWith('clip:')));h.frames.length=0;h.model.showClipboard('hello🙂',false);rows=await h.wait(f=>f.rows.filter(r=>r.id.startsWith('clip:')).length===1);h.frames.length=0;h.model.clipboardAction(rows.rows.find(r=>r.id.startsWith('clip_pin:')));rows=await h.wait(f=>f.rows.some(r=>r.text.startsWith('★')));h.frames.length=0;h.model.clipboardAction(rows.rows.find(r=>r.id.startsWith('clip:')));await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,'hello🙂');h.frames.length=0;h.model.showClipboard();rows=await h.wait(f=>f.rows.some(r=>r.id.startsWith('clip:')));h.frames.length=0;h.model.clipboardAction(rows.rows.find(r=>r.id.startsWith('clip_delete:')));rows=await h.wait(f=>f.rows.length===1&&f.rows[0].id==='clip_clear');h.frames.length=0;h.model.clipboardAction(rows.rows[0]);await h.wait(f=>f.rows.length===1&&f.rows[0].id==='clip_clear');await h.model.closeAndWait();
 h=harness(false,new Editor(),{translation:true});await h.wait(f=>f.raw==='');h.model.input('你');h.model.input('好');let preview=await h.waitStudio(s=>s.preview==='hello');assert.equal(preview.raw,'你好');assert.equal(h.editor.writes,0);h.frames.length=0;h.model.commitTranslation();await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,'hello');h.frames.length=0;h.model.backspace();await h.wait(f=>f.raw==='你好');assert.equal(h.editor.text,'');await h.model.closeAndWait();
 h=harness(false,new Editor(),{translation:true});await h.wait(f=>f.raw==='');h.model.input('unknown');h.model.space();h.model.input('source');h.model.input('!');preview=await h.waitStudio(s=>s.status.includes('翻译不可用'));assert.equal(preview.raw,'unknown source!');assert.equal(h.editor.writes,0);await h.model.closeAndWait();
 h=harness(false,new Editor(),{translation:true});await h.wait(f=>f.raw==='');h.model.input('你好');await h.waitStudio(s=>s.preview==='hello');h.model.cancelTranslation();await h.waitStudio(s=>s.status.startsWith('已取消'));h.model.commitTranslation();h.model.input('x');await h.wait(f=>f.raw==='你好x');assert.equal(h.editor.writes,0);await h.model.closeAndWait();
 const cancelGate=deferred();const cancelEntered=deferred();let cancelCalls=0;h=harness(false,new Editor(),{translation:true,translation_cloud:true},async(handle,frame)=>{const r=JSON.parse(await native('dispatch',handle,frame));assert.ok(JSON.parse(r.response).events.some(e=>e.event==='translation_work'));cancelCalls++;cancelEntered.resolve();await cancelGate.promise;return JSON.stringify({ok:true,value:'hello'});});await h.wait(f=>f.raw==='');h.model.input('你好');await bounded(cancelEntered.promise);h.model.cancelTranslation();await h.waitStudio(s=>s.status.startsWith('已取消'));cancelGate.resolve();await new Promise(resolve=>setTimeout(resolve,650));h.model.commitTranslation();h.frames.length=0;h.model.moveCursor(1);await h.wait(f=>f.raw==='你好');assert.equal(cancelCalls,1);assert.equal(h.editor.writes,0);await h.model.closeAndWait();
 const translationGate=deferred();const translationEntered=deferred();h=harness(false,new Editor(),{translation:true,translation_cloud:true},async(handle,frame)=>{const r=JSON.parse(await native('dispatch',handle,frame));assert.equal(r.ok,true);assert.ok(JSON.parse(r.response).events.some(e=>e.event==='translation_work'));translationEntered.resolve();await translationGate.promise;return JSON.stringify({ok:true,value:'late'});});await h.wait(f=>f.raw==='');h.model.input('你好');await bounded(translationEntered.promise);h.frames.length=0;h.editor.editor='20';h.editor.version++;h.model.observe();await h.wait(f=>f.raw==='');translationGate.resolve();h.model.input('x');await h.wait(f=>f.raw==='x');assert.equal(h.editor.writes,0);await h.model.closeAndWait();
 h=harness(false,new Editor(),{handwriting:true});await h.wait(f=>f.raw==='');const first=[{x:0.2,y:0.3},{x:0.8,y:0.3}],second=[{x:0.1,y:0.7},{x:0.9,y:0.7}];h.model.recognizeInk([first]);await h.wait(f=>f.rows.some(r=>r.text==='一'));h.frames.length=0;h.model.recognizeInk([first,second]);rows=await h.wait(f=>f.rows.some(r=>r.text==='二'));h.frames.length=0;h.model.choose(rows.rows.find(r=>r.text==='二'));await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,'二');h.frames.length=0;h.model.backspace();await h.wait(f=>f.raw==='二');assert.equal(h.editor.text,'');await h.waitStudio(s=>s.ink.length===2);h.frames.length=0;h.model.recognizeInk([]);await h.wait(f=>f.raw==='');assert.equal(h.editor.writes,2);await h.model.closeAndWait();
 h=harness(false,new Editor(),{handwriting:true});await h.wait(f=>f.raw==='');
 const star=[[.5,0],[.8,1],[0,.38],[1,.38],[.2,1],[.5,0]].map(([x,y])=>({x,y}));
 h.model.recognizeInk([star]);rows=await h.wait(f=>f.rows.some(r=>r.text==='⭐'&&r.id!=='0'));assert.equal(h.editor.writes,0);h.frames.length=0;
 h.model.choose(rows.rows.find(r=>r.text==='⭐'&&r.id!=='0'));await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,'⭐');h.frames.length=0;
 h.model.backspace();await h.wait(()=>h.editor.writes===2);assert.equal(h.editor.text,'');await h.waitStudio(s=>s.ink.length===1);await h.model.closeAndWait();
 let providerProbe;h=harness(false,new Editor(),{translation:true,translation_cloud:true},async(handle,frame)=>{const wire=await native('ime_translate_invoke',handle,frame);providerProbe=JSON.parse(wire);return wire;});await h.wait(f=>f.raw==='');h.model.input('你好');preview=await h.waitStudio(s=>s.status.includes('翻译不可用'));assert.equal(providerProbe.backend_initialized,true);assert.equal(providerProbe.error,'IME translation failed');assert.equal(preview.raw,'你好');assert.equal(h.editor.writes,0);await h.model.closeAndWait();
 // Phase eighteen: use the production coordinator against the real native mailbox.
 h=harness();await h.wait(f=>f.raw==='');h.frames.length=0;
 for(const c of ['1','2','5','*','(','8','+','0','。','0',')','='])h.model.input(c);
 rows=await h.wait(f=>f.rows.some(r=>r.text==='1000'));assert.equal(h.editor.writes,0);h.frames.length=0;
 h.model.choose(rows.rows.find(r=>r.text==='1000'));await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,'1000');await h.model.closeAndWait();
 h=harness();await h.wait(f=>f.raw==='');h.model.input('nihao');rows=await h.wait(f=>f.rows.some(r=>r.text==='你好'));const beforeEdit=rows.rows.find(r=>r.text==='你好');h.frames.length=0;
 h.model.setDraftCursor(2);h.model.input('x');await h.wait(f=>f.raw==='nixhao');h.model.choose(beforeEdit);h.frames.length=0;h.model.backspace();rows=await h.wait(f=>f.raw==='nihao'&&f.rows.some(r=>r.text==='你好'&&r.revision!==beforeEdit.revision));assert.equal(h.editor.writes,0);h.frames.length=0;
 h.model.choose(rows.rows.find(r=>r.text==='你好'));await h.wait(()=>h.editor.writes===1);h.model.input('z');await h.wait(f=>f.raw==='z');assert.equal(h.model.draftCursor,-1);await h.model.closeAndWait();
 for(const value of ['hello','1.2','https://example.com','a@b.com']){
   h=harness(true);await h.wait(f=>f.raw==='');h.model.configureUx(true,false,false);h.model.input(value);await h.wait(f=>f.raw===value);h.frames.length=0;h.model.space();h.model.space();await h.wait(()=>h.editor.writes===2);assert.equal(h.editor.text,value==='hello'?'hello. ':value+'  ');await h.model.closeAndWait();
 }
 h=harness();await h.wait(f=>f.raw==='');h.frames.length=0;h.model.insertLiteral('(ﾉ◕ヮ◕)ﾉ*:･ﾟ✧');await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,'(ﾉ◕ヮ◕)ﾉ*:･ﾟ✧');h.model.input('ni');await h.wait(f=>f.raw==='ni');h.model.insertLiteral('(＾▽＾)');h.model.input('x');await h.wait(f=>f.raw==='nix');assert.equal(h.editor.writes,1);await h.model.closeAndWait();
 h=harness();await h.wait(f=>f.raw==='');h.model.configureUx(false,true,false);h.model.input('中文abc中文123');rows=await h.wait(f=>f.raw==='中文abc中文123'&&f.rows.some(r=>r.id==='0'));h.frames.length=0;h.model.choose(rows.rows.find(r=>r.id==='0'));await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,'中文 abc 中文123');await h.model.closeAndWait();
 h=harness();await h.wait(f=>f.raw==='');h.model.input('nihao');await h.wait(f=>f.rows.some(r=>r.text==='你好'));h.frames.length=0;h.model.moveCursor(-1);h.model.moveCursor(-1);h.model.input('x');await h.wait(f=>f.raw==='nihxao');h.frames.length=0;h.editor.version++;h.model.observe();await h.wait(f=>f.raw==='');assert.equal(h.model.draftCursor,-1);assert.equal(h.editor.writes,0);await h.model.closeAndWait();
 h=harness();await h.wait(f=>f.raw==='');h.model.configureUx(true,false,false);h.model.input('nihao');await h.wait(f=>f.rows.some(r=>r.text==='你好'));h.frames.length=0;h.model.space();h.model.space();await h.wait(()=>h.editor.writes===2);assert.equal(h.editor.text,'你好。');await h.model.closeAndWait();
 h=harness();await h.wait(f=>f.raw==='');h.editor.unknown=true;h.frames.length=0;h.model.insertLiteral('(＾▽＾)');await h.wait(()=>h.model.blocked);h.model.insertLiteral('(＾▽＾)');h.model.backspace();assert.equal(h.editor.writes,1);await h.model.closeAndWait();
 let formulaProviderCalls=0;h=harness(false,new Editor(),{translation:true,translation_cloud:true},async()=>{formulaProviderCalls++;return '{}';});await h.wait(f=>f.raw==='');h.frames.length=0;h.model.input('125*8=');rows=await h.wait(f=>f.rows.some(r=>r.text==='1000'));await new Promise(resolve=>setTimeout(resolve,600));assert.equal(formulaProviderCalls,0);assert.equal(h.editor.writes,0);await h.model.closeAndWait();
 const aiProvider=async(handle,frame)=>{const outer=JSON.parse(await native('dispatch',handle,frame));const response=JSON.parse(outer.response);const work=response.events.find(e=>e.event==='ai_work');assert.ok(work.request.text);return JSON.stringify({ok:true,value:'AI结果'});};
 for(const operation of ['ask','polish','expand','outline']){
   h=harness(false,new Editor(),{ai_panel:true},undefined,aiProvider);await h.wait(f=>f.raw==='');h.model.input('草稿');await h.wait(f=>f.raw==='草稿');h.model.generateAi(operation);const preview=await h.waitStudio(s=>s.aiPreview==='AI结果');assert.equal(preview.aiSource,'草稿');assert.equal(h.editor.writes,0);h.frames.length=0;h.model.applyAi(true);h.model.applyAi(false);await h.wait(f=>h.editor.writes===1&&f.raw==='');assert.equal(h.editor.text,'AI结果');h.frames.length=0;h.model.backspace();await h.wait(f=>f.raw==='草稿');assert.equal(h.editor.text,'');await h.model.closeAndWait();
 }
 for(const replace of [false,true]){
   const editor=new Editor();editor.text='前😀源文后';editor.caret=2;editor.selectionEnd=4;h=harness(false,editor,{ai_panel:true},undefined,aiProvider);await h.wait(f=>f.raw==='');h.model.generateAi('polish');const preview=await h.waitStudio(s=>s.aiPreview==='AI结果');assert.equal(preview.aiSource,'源文');assert.equal(preview.aiSelection,true);assert.equal(editor.writes,0);h.frames.length=0;h.model.applyAi(replace);await h.wait(()=>editor.writes===1);assert.equal(editor.text,replace?'前😀AI结果后':'前😀源文AI结果后');await h.model.closeAndWait();
 }
 h=harness(false,new Editor(),{clipboard:true,clipboard_auto:true},undefined,undefined,()=>[{text:'本地历史内容',age_ms:1,pinned:false}]);rows=await h.wait(f=>f.rows.some(r=>r.id.startsWith('suggestion:')));const automatic=rows.rows.find(r=>r.id.startsWith('suggestion:'));assert.equal(h.editor.writes,0);h.frames.length=0;h.model.chooseSuggestion(automatic);await h.wait(()=>h.editor.writes===1);assert.equal(h.editor.text,'本地历史内容');h.model.chooseSuggestion(automatic);h.frames.length=0;h.model.input('x');await h.wait(f=>f.raw==='x');assert.equal(h.editor.writes,1);await h.model.closeAndWait();
 const aiEntered=deferred(),aiRelease=deferred();h=harness(false,new Editor(),{ai_panel:true},undefined,async(handle,frame)=>{const value=await aiProvider(handle,frame);aiEntered.resolve();await aiRelease.promise;return value;});await h.wait(f=>f.raw==='');h.model.input('草稿');await h.wait(f=>f.raw==='草稿');h.model.generateAi('ask');await bounded(aiEntered.promise);h.studios.length=0;h.model.cancelAi();await h.waitStudio(s=>!s.aiBusy&&!s.aiSource);aiRelease.resolve();h.frames.length=0;h.model.input('x');await h.wait(f=>f.raw==='草稿x');h.model.applyAi(false);h.frames.length=0;h.model.input('y');await h.wait(f=>f.raw==='草稿xy');assert.equal(h.editor.writes,0);await h.model.closeAndWait();
 const unknownAi=new Editor();unknownAi.unknown=true;h=harness(false,unknownAi,{ai_panel:true},undefined,aiProvider);await h.wait(f=>f.raw==='');h.model.input('草稿');await h.wait(f=>f.raw==='草稿');h.model.generateAi('ask');await h.waitStudio(s=>s.aiPreview==='AI结果');h.frames.length=0;h.model.applyAi(false);await h.wait(()=>h.model.blocked);h.model.applyAi(false);h.model.backspace();assert.equal(unknownAi.writes,1);await h.model.closeAndWait();
 console.log('Phase twenty B: four AI operations, selection insert/replace, draft Undo, cancel/late result, Unknown no retry and automatic persistent history C ABI scenarios PASS');
 console.log('Phase twenty phrase prefix: native C ABI coordinator PASS (decoder-first, pinned order, preview without write, explicit commit and Undo)');
 console.log('Phase nineteen: 9 native C ABI coordinator scenarios PASS (mixed initials, clear selection/suffix, Unknown/external edit, isolated symbol lanes)');
 console.log('Phase eighteen: 12 native C ABI coordinator scenarios PASS');
 console.log('IME live TS + Rust C ABI: PASS (13 original + 9 pro + 3 phase fourteen + 7 phase fifteen + 2 phase seventeen scenarios); original coverage: PASS (rapid typing, candidates/rerank, prediction, real grant claim, commit/Undo, Unicode, focus cancel, Unknown no fallback)');
 runner.stdin.end();
})().catch(error=>{console.error(error);runner.kill();process.exitCode=1;});

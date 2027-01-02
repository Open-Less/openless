import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';
import { frontendPolicy } from './harmony-frontend-fixture.mjs';
const { FractionalDrag, PresentationBatch, GestureFeedback, appendExposed } = frontendPolicy;
const root = new URL('../../harmony/entry/src/main/', import.meta.url);
const panel = readFileSync(new URL('ets/pages/InputMethodPanel.ets', root), 'utf8');
function method(name, source = panel, visibility = 'private ') {
  const start = source.indexOf(`  ${visibility}${name}(`);
  assert.ok(start >= 0, name);
  const brace = source.indexOf('{', start);
  let depth = 1, end = brace + 1;
  for (; depth; end++) {
    if (source[end] === '{') depth++;
    if (source[end] === '}') depth--;
  }
  return source.slice(start, end);
}
test('exposure leases only append, never silently insert or reorder', () => {
  assert.deepEqual(Array.from(appendExposed(['A','B'], ['cloud','B','A','tail'])), ['A','B','cloud','tail']);
  assert.deepEqual(Array.from(appendExposed([], ['同词','同词'])), ['同词','同词'],'same text never collapses distinct local tokens');
});
test('fractional movement preserves slow steps, reversals and resets', () => {
  const drag = new FractionalDrag(); let total = 0;
  for(let i=0;i<100;i++) total += drag.consume(0.5,14);
  assert.equal(total,3);
  assert.equal(drag.consume(-8,14),0);
  assert.equal(drag.consume(-14,14),-1);
  drag.reset(); assert.equal(drag.consume(13,14),0);
  assert.equal(drag.consume(NaN,14),0);
  assert.equal(drag.consume(1,14),1);
});
test('presentation mailbox coalesces bursts, cancels and supports reentrant offers', async () => {
  const batch = new PresentationBatch(); const values=[];
  batch.offer(()=>values.push(1)); batch.offer(()=>values.push(2));
  await Promise.resolve(); assert.deepEqual(values,[2]);
  batch.offer(()=>values.push(3)); batch.cancel(); await Promise.resolve(); assert.deepEqual(values,[2]);
  batch.offer(()=>{values.push(4);batch.offer(()=>values.push(5));});
  await Promise.resolve(); await Promise.resolve(); assert.deepEqual(values,[2,4,5]);
});
test('native frame mailbox gates work across microtasks and fences old callbacks after cancellation', async () => {
  const batch = new PresentationBatch(); const frames=[]; const values=[];
  batch.setScheduler(apply=>frames.push(apply));
  batch.offer(()=>values.push('obsolete'));
  await Promise.resolve();
  batch.offer(()=>values.push('latest'));
  assert.equal(frames.length,1); assert.deepEqual(values,[]);
  frames.shift()(); assert.deepEqual(values,['latest']);
  batch.offer(()=>values.push('hidden')); const old=frames.shift();
  batch.cancel(); batch.offer(()=>values.push('new owner'));
  old(); assert.deepEqual(values,['latest']);
  frames.shift()(); assert.deepEqual(values,['latest','new owner']);
});

test('feedback is once per semantic event and resets between gestures', () => {
  const feedback = new GestureFeedback();
  assert.equal(feedback.once('tap'),true); assert.equal(feedback.once('tap'),false);
  assert.equal(feedback.once('cursor'),true); feedback.reset(); assert.equal(feedback.once('tap'),true);
});
for(const live of [false,true]) test(`candidate UP uses DOWN identity; rejected touch cannot become a late click, live=${live}`,()=>{
  for(const reason of ['tap','scroll','multi','cancel']) {
    const {p,calls,send,offset,clock}=candidateProbe(live);
    send(0);
    if(reason==='scroll') {offset.xOffset=23;p.scrollMoved();}
    if(reason==='multi') send(2,7,[7,8]);
    if(reason==='cancel') send(3);
    send(1); clock.now+=900; p.chooseFromClick(0,'你',2);
    assert.deepEqual(calls,reason==='tap'?[live?'1':'你']:[],reason);
  }
});
for (const scenario of ['cancel','replace','disabled','dismiss','epoch','unmount','lateClick','pin','unpin','lower','block'])
test(`actor long-press consumes tap and validates DOWN row: ${scenario}`, async () => {
  const {p,calls,send,session,clock}=candidateProbe(true);
  const original=p.rows[0]; let menu,resolve,reject;
  session.canActOnCandidate=()=>scenario!=='disabled';
  session.actorCandidateAction=(row,action)=>calls.push([row,action]);
  p.getUIContext=()=>({getPromptAction:()=>({showActionMenu:options=>{
    menu=options; return new Promise((yes,no)=>{resolve=yes;reject=no});
  }})});
  send(0); p.downAt-=501; send(1); p.chooseFromClick(0,'你');
  assert.deepEqual(calls,[]);
  if(scenario==='disabled') return assert.equal(menu,undefined);
  assert.equal(menu.title,'你');
  assert.deepEqual(Array.from(menu.buttons,b=>b.text),['置顶','取消置顶','降低排序','屏蔽']);
  if(scenario==='cancel') send(3,null,[]);
  if(scenario==='replace') p.rows[0]={...original};
  if(scenario==='epoch') clock.epoch++;
  if(scenario==='unmount') p.aboutToDisappear();
  if(scenario==='lateClick') { clock.now+=900; p.chooseFromClick(0,'你'); }
  const index=['pin','unpin','lower','block'].indexOf(scenario);
  if(['dismiss','lateClick'].includes(scenario)) reject(new Error('dismissed')); else resolve({index:Math.max(0,index)});
  await new Promise(done=>setImmediate(done));
  if(scenario==='lateClick') p.chooseFromClick(0,'你');
  assert.deepEqual(calls,index<0?[]:[[original,scenario]]);
});
for (const live of [false,true]) for (const sign of [-1,1]) {
  test(`space drag anchors on recognition and preserves fractional motion: live=${live}, sign=${sign}`,()=>{
    const {cap,effects,session,timers}=fixture('空格');
    cap.live=live;
    session.moveCursor=step=>effects.push(['cursor',step]);
    const send=(type,dx)=>cap.touch(keyEvent(type,1,20+sign*dx));
    send(TouchType.Down,0);
    const stale=[...timers.values()][0].fn;
    send(TouchType.Move,20);
    assert.equal(cap.sliding,true);
    assert.equal(timers.size,0);
    stale(); assert.deepEqual(effects,[]);
    for(let i=1;i<=27;i++) send(TouchType.Move,20+i*0.5);
    assert.deepEqual(effects,[]);
    send(TouchType.Move,34);
    const step=d=>live?['actorMoveCursor',d]:['cursor',d<0?3:4];
    assert.deepEqual(effects,[step(sign)]);
    send(TouchType.Move,20);
    send(TouchType.Up,20); send(TouchType.Move,100);
    assert.equal(cap.pointer,-1); assert.equal(cap.sliding,false);
    assert.deepEqual(effects,[step(sign),step(-sign)]);
    send(TouchType.Down,0); send(TouchType.Move,20); send(TouchType.Cancel,20);
    send(TouchType.Move,100); send(TouchType.Up,100);
    assert.deepEqual(effects,[step(sign),step(-sign)]);
  });
}
import { TouchType, event as keyEvent, fixture } from './harmony-ime-key-fixture.mjs';
test('current: delete CANCEL and late repeat/UP never finalize a deletion', () => {
  const {cap,timers,effects}=fixture('⌫');
  cap.touch(keyEvent(TouchType.Down));
  const stale=[...timers.values()][0].fn;
  cap.touch(keyEvent(TouchType.Move,1,-50));
  cap.touch(keyEvent(TouchType.Cancel)); stale(); cap.touch(keyEvent(TouchType.Up,1,-50));
  assert.deepEqual(effects,[['beginDeletePress'],['endDeletePress']]);
});
for (const [dx,dy] of [[-70,0],[0,-70],[70,0],[0,70]]) {
  test(`current: unverified delete movement ${dx},${dy} never edits`,()=>{
    for(const phase of [TouchType.Move,TouchType.Up]) {
      const {cap,timers,effects,sandbox}=fixture('⌫');
      sandbox.stateFlags.set('editorVerified',false);
      cap.touch(keyEvent(TouchType.Down)); const stale=[...timers.values()][0].fn;
      cap.touch(keyEvent(phase,1,20+dx,20+dy)); stale(); cap.touch(keyEvent(TouchType.Up,1,20+dx,20+dy));
      assert.deepEqual(effects,[['beginDeletePress'],['endDeletePress']]);
    }
  });
}
test('current: movement stops repeat and a foreign pointer cannot inherit delete',()=>{
  const {cap,timers,effects,fire}=fixture('⌫');
  cap.touch(keyEvent(TouchType.Down)); fire(); const repeat=[...timers.values()][0].fn;
  cap.touch(keyEvent(TouchType.Move,1,-50)); repeat(); cap.touch(keyEvent(TouchType.Up,1,-50));
  cap.touch(keyEvent(TouchType.Down)); const stale=[...timers.values()][0].fn;
  cap.touch(keyEvent(TouchType.Move,8)); stale(); cap.touch(keyEvent(TouchType.Up));
  assert.deepEqual(effects,[['beginDeletePress'],['backspace',true],['endDeletePress'],['beginDeletePress'],['endDeletePress']]);
});

for(const live of [false,true]) test(`touch click needs DOWN; non-touch activation checks current label, live=${live}`,()=>{
  const {p,calls}=candidateProbe(live);
  p.chooseFromClick(0,'你',2);
  p.chooseFromClick(0,'旧',0);
  assert.deepEqual(calls,[]);
  assert.equal(p.accessibleChoice(2,0,'你'),0);
  assert.deepEqual(calls,[]);
  assert.equal(p.accessibleChoice(1,0,'你'),1);
  assert.deepEqual(calls,[live?'1':'你']);
});
function candidateProbe(live) {
  const header=imeComponent('ImeHeaderBar'), calls=[], exports={};
  const methods=['baseLabels','clearPressIdentity','choose','removeActive','touch','trackTouch','scrollMoved','chooseFromClick','accessibleChoice'];
  const source=`export class Chips { menuGeneration=0; ${method('aboutToDisappear',header,'')} ${method('candidateMenu',header,'private async ')} ${methods.map(name=>method(name,header)).join('\n')} }`;
  const clock={now:10000,epoch:4};
  const session={actorCandidateLabel:r=>r.text,selectActorCandidate:r=>calls.push(r.id),selectCandidate:(_i,t)=>calls.push(t)};
  const rows=[{id:'1',text:'你'}], offset={xOffset:0,yOffset:0};
  vm.runInNewContext(ts.transpileModule(source,{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}}).outputText,
    {exports,session,AccessibilityAction:{ACCESSIBILITY_CLICK:1},AccessibilityActionInterceptResult:{ACTION_CONTINUE:0,ACTION_INTERCEPT:1},
      SourceType:{TouchScreen:2},Date:{now:()=>clock.now},imeStorage:{get:key=>({actorRows:rows,touchEpoch:clock.epoch,connected:true,voicePhase:'idle'})[key]},TouchType:{Down:0,Up:1,Move:2,Cancel:3}});
  const p=Object.assign(new exports.Chips(),{live,chinese:true,rows,words:['你'],activeIds:[],downId:-1,
    chosenAt:0,suppressedClickAt:0,stripScroller:{currentOffset:()=>offset}});
  const send=(type,id=7,ids=[id])=>{
    const point=id=>({id,x:1,y:1});
    const e={type,changedTouches:id===null?[]:[point(id)],touches:ids.map(point)};
    p.touch(e,0,'你'); p.trackTouch(e);
  };
  return {p,calls,send,offset,session,clock};
}
for(const live of [true,false]) test(`candidate ignores UP after editor epoch changes, live=${live}`,()=>{
  const {p,calls,send,clock}=candidateProbe(live);
  send(0); clock.epoch++; send(1); p.chooseFromClick(0,'你');
  assert.deepEqual(calls,[]);
  send(0); send(1); assert.deepEqual(calls,[live?'1':'你']);
});
for(const live of [false,true]) for(const [reason,args] of [
  ['foreign up',[1,8]],['foreign move',[2,8]],['empty cancel',[3,null,[]]],['second contact',[2,7,[7,8]]]
]) test(`candidate owner loss: ${reason}, live=${live}`,()=>{
  const {p,calls,send}=candidateProbe(live);
  send(0); send(...args); send(1); p.chooseFromClick(0,'你');
  assert.deepEqual(calls,[]);
  send(0,9); send(1,9); p.chooseFromClick(0,'你');
  assert.deepEqual(calls,[live?'1':'你']);
});
for(const live of [false,true]) test(`current candidate rejects replacement before UP, live=${live}`,()=>{
  const {p,calls,send}=candidateProbe(live);
  send(0);
  if(live) p.rows[0]={id:'2',text:'你'};
  else p.words=['妳'];
  send(1); p.chooseFromClick(0,'你');
  assert.deepEqual(calls,[]);
  p.words=['你']; send(0); send(1); p.chooseFromClick(0,'你');
  assert.deepEqual(calls,[live?'2':'你']);
});
for(const live of [false,true]) test(`candidate rejects same label after source switch, live=${live}`,()=>{
  const {p,calls,send}=candidateProbe(live);
  send(0); p.live=!live; send(1); p.chooseFromClick(0,'你');
  assert.deepEqual(calls,[]);
  send(0); send(1); p.chooseFromClick(0,'你');
  assert.deepEqual(calls,[live?'你':'1']);
});
test('appending live candidates preserves the pressed row',()=>{
  const {p,calls,send}=candidateProbe(true);
  send(0); p.rows.push({id:'2',text:'你'}); send(1); p.chooseFromClick(0,'你');
  assert.deepEqual(calls,['1']);
});
test('current chip scroll takeover suppresses its synthesized click',()=>{
  const {p,calls,send,offset}=candidateProbe(false);
  send(0); offset.xOffset=25; p.scrollMoved(); send(1); p.chooseFromClick(0,'你');
  assert.deepEqual(calls,[]);
});
test('candidate chips bind click and touch to the same item',()=>{
  const header=imeComponent('ImeHeaderBar');
  assert.equal((header.match(/\.onTouch\(\(e: TouchEvent\) => this\.touch\(e, item\.index, item\.text\)\)/g)??[]).length,3);
  assert.equal((header.match(/\.onClick\(\(e: ClickEvent\) => this\.chooseFromClick\(item\.index, item\.text, e\.source\)\)/g)??[]).length,3);
});
test('memory trim executes cache release while preserving exposure and the current decoder', () => {
  const session=readFileSync(new URL('ets/inputmethod/InputSession.ets',root),'utf8');
  const exports={}, values=new Map([['touchEpoch',5]]), cleared=[];
  const source=`export class TrimProbe {
    presentation=new PresentationBatch(); actorPresentation=new PresentationBatch();
    cloudChoices=['cloud']; cloudEpoch=2; cloudTimer=10; candidateTimer=11;
    live={}; actorSuspended=false; exposedCandidates=['A','B']; exposedLiveRows=[{}];
    ${method('trimFrontendMemory',session,'')}
  }`;
  vm.runInNewContext(ts.transpileModule(source, {compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}}).outputText,
    {exports, PresentationBatch, clearTimeout:id=>cleared.push(id), imeStorage:{get:key=>values.get(key),setOrCreate:(key,value)=>values.set(key,value)}});
  const p=new exports.TrimProbe(), decoder=p.live, exposure=p.exposedCandidates, actorExposure=p.exposedLiveRows;
  p.trimFrontendMemory();
  assert.equal(p.live,decoder); assert.equal(p.exposedCandidates,exposure); assert.equal(p.exposedLiveRows,actorExposure);
  assert.equal(p.cloudChoices.length,0); assert.equal(p.cloudEpoch,3); assert.equal(values.get('touchEpoch'),6);
  assert.deepEqual(cleared,[10,11]);
});
test('memory pressure is wired to bounded frontend release without retiring the core editor', () => {
  const ability=readFileSync(new URL('ets/inputmethod/OpenLessInputMethod.ets',root),'utf8');
  const session=readFileSync(new URL('ets/inputmethod/InputSession.ets',root),'utf8');
  assert.match(ability,/onMemoryLevel\(_level: AbilityConstant.MemoryLevel\)/);
  assert.ok(ability.includes('inputSession.trimFrontendMemory()'));
  const trim=session.slice(session.indexOf('  trimFrontendMemory()'),session.indexOf('  cancelFrontend()'));
  assert.ok(trim.includes('this.presentation.cancel()'));
  assert.ok(trim.includes("imeStorage.setOrCreate('touchEpoch'"));
  assert.ok(!/detach\(|stopLive\(|resetCandidates\(|this.exposedCandidates =|this.exposedLiveRows =/.test(trim));
  assert.ok(panel.includes('context.postFrameCallback(new ImePresentationFrame(apply))'));
  assert.ok(panel.includes('inputSession.unbindPresentationFrame()'));
});
test('semantic theme resolves every native token exactly once in both appearances', () => {
  const theme=readFileSync(new URL('ets/inputmethod/ImeTheme.ets',root),'utf8');
  const names=[...theme.matchAll(/\$r\('app\.color\.([^']+)'\)/g)].map(m=>m[1]);
  assert.ok(names.length >= 24);
  assert.equal(new Set(names).size,names.length);
  assert.equal(names.length,theme.match(/static readonly \w+: Resource/g).length);
  for(const mode of ['base','dark']) {
    const colors=JSON.parse(readFileSync(new URL(`resources/${mode}/element/color.json`,root),'utf8')).color;
    for(const name of names) assert.equal(colors.filter(c=>c.name===name).length,1,`${mode}:${name}`);
  }
});
const imeComponent = name => readFileSync(new URL(`ets/components/ime/${name}.ets`,root),'utf8');
test('handwriting owns its canvas and clears timers and strokes on unmount', () => {
  const ink=imeComponent('ImeInk'), letters=imeComponent('ImeQwertyKeyboard');
  assert.doesNotMatch(panel+letters+imeComponent('ImeFunctionPanels'),/new CanvasRenderingContext2D/);
  assert.match(panel,/this.keyboard === '手写' && this.zh\)\) \{\s*ImeFunctionPanels\(/);
  assert.match(imeComponent('ImeFunctionPanels'),/else \{ ImeInk\(/);
  assert.equal((letters.match(/'OverlayHandwriting' && this.pro && session.actorProConfig\(\).handwriting\) \{\s*ImeInk\(/g)??[]).length,2);
  assert.match(ink,/private ctx: CanvasRenderingContext2D = new CanvasRenderingContext2D/);
  assert.match(ink,/aboutToDisappear\(\): void \{\s*this.alive = false\s*this.clear\(\)\s*this.releaseStroke\(\)/);
  assert.match(ink,/private clear\(\): void \{\s*clearTimeout\(this.timer\)\s*this.clearInk\(\)/);
  assert.match(ink,/private clearInk\(\)[^}]*clearTimeout\(this.fadeTimer\)[^}]*this.ctx.clearRect[^}]*this.strokes = \[\]/);
});
test('candidate strip and expanded panel use distinct native scroll controllers', () => {
  const header=imeComponent('ImeHeaderBar');
  assert.ok(header.includes('Scroll(this.expanded ? this.scroller : this.stripScroller)'));
  assert.ok(header.includes('.onDidScroll(() => this.scrollMoved())'));
  assert.ok(header.includes('this.stripScroller.scrollTo({ xOffset: 0, yOffset: 0 })'));
});

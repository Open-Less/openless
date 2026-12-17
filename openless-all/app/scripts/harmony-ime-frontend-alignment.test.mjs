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
function probe() {
  const calls = [];
  const exports = {};
  const source = `export class Probe {
    spaceOwner=-1; spaceSliding=false; spaceX=0; spaceY=0; frontendEpoch=0;
    spaceDrag=new FractionalDrag(); feedback=new GestureFeedback();
    candidateScroller={fling:(_speed)=>{}};
    candidateCancelled=false; candidatePress; candidateX=0; candidateY=0;
    actorCandidateCancelled=false; actorCandidatePress; actorBlocked=false;
    actorActive=false; actorEnabled=true; voiceHolding=false; deleteCancelled=false;
    deleteSliding=false; deleteRepeated=false; deleteClearing=false;
    invalidateKeyHold(){ calls.push(['invalidate']); }
    cancelLetterPointer(){} stopInk(){}
    handleKeyTouch(key,event){ calls.push(['hold',event.type]); }
    ${['candidateTouch','chooseCandidate','candidateAccessibility','actorCandidateTouch','chooseActorCandidate','actorCandidateActions','spaceTouch','cancelFrontendTouch','deleteTouch','deleteClick'].map(name => method(name)).join('\n')}
  }`;
  vm.runInNewContext(ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText, { exports, calls, ...frontendPolicy,
    TouchType: { Down:0, Move:1, Up:2, Cancel:3 },
    AccessibilityAction: { ACCESSIBILITY_CLICK:1 },
    AccessibilityActionInterceptResult: { ACTION_CONTINUE:0, ACTION_INTERCEPT:1 },
    ActionSheet: { show: options => calls.push(['menu',options]) },
    inputSession: {
      beginDeletePress() {}, endDeletePress() {},
      selectActorCandidate: row => calls.push(['actorSelect',row]),
      actorCandidateAction: (row,action) => calls.push(['actorAction',row,action]),
      selectCandidateHandle: handle => calls.push(['select',handle]),
      moveCursor: step => calls.push(['cursor',step]),
      actorMoveCursor: step => calls.push(['actorCursor',step]),
      actorDeleteGesture: (...args) => calls.push(['delete',...args]),
      actorClearField: () => calls.push(['clear']),
      backspace: () => calls.push(['backspace']),
    },
  });
  return { p:new exports.Probe(), calls };
}
const event = (type,x=0,y=0,id=7) => ({type,touches:type===2||type===3?[]:[{id,x,y}],changedTouches:[{id,x,y}]});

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
test('candidate UP uses DOWN handle, scroll/multitouch/Cancel cannot turn into taps', () => {
  const {p,calls}=probe(); const a={token:'A'}, b={token:'B'};
  p.candidateTouch(a,event(0)); p.chooseCandidate(b);
  assert.equal(calls.find(c=>c[0]==='select')[1],a);
  p.chooseCandidate(b); assert.equal(calls.filter(c=>c[0]==='select').length,1);
  p.candidateTouch(a,event(0)); p.candidateTouch(a,event(1,12)); p.chooseCandidate(b);
  p.candidateTouch(a,event(0)); p.candidateTouch(a,event(3)); p.chooseCandidate(b);
  p.candidateTouch(a,event(0)); p.candidateTouch(a,{type:1,touches:[{id:7},{id:8}]}); p.chooseCandidate(b);
  assert.equal(calls.filter(c=>c[0]==='select').length,1);
  assert.equal(p.candidateAccessibility(b,1),1);
  assert.equal(calls.filter(c=>c[0]==='select').length,2,'explicit accessible action does not depend on a physical DOWN');
});
test('actor click and long-press menu retain DOWN row and reject cancelled menu callbacks', () => {
  const {p,calls}=probe(); const a={id:'1',text:'A',revision:'1'}, b={id:'2',text:'B',revision:'1'};
  p.actorCandidateTouch(a,event(0)); p.chooseActorCandidate(b);
  assert.equal(calls.find(c=>c[0]==='actorSelect')[1],a);
  p.actorCandidateTouch(a,event(0)); p.actorCandidateActions(b);
  const menu=calls.find(c=>c[0]==='menu')[1];
  assert.equal(menu.title,'A'); p.chooseActorCandidate(b);
  assert.equal(calls.filter(c=>c[0]==='actorSelect').length,1,'long press consumes tap');
  p.cancelFrontendTouch(); menu.sheets[0].action();
  assert.equal(calls.some(c=>c[0]==='actorAction'),false);
});
test('space drag anchors on recognition and retains fractional motion without an extra tap', () => {
  const {p,calls}=probe();
  p.spaceTouch('space:main',event(0)); p.spaceTouch('space:main',event(1,20));
  assert.equal(calls.filter(c=>c[0]==='cursor').length,0);
  for(let i=1;i<=28;i++)p.spaceTouch('space:main',event(1,20+i*0.5));
  assert.deepEqual(calls.filter(c=>c[0]==='cursor'),[['cursor',4]]);
  p.spaceTouch('space:main',event(2,34)); assert.equal(p.spaceSliding,true);
  p.cancelFrontendTouch(); p.spaceTouch('space:main',event(1,100));
  assert.equal(calls.filter(c=>c[0]==='cursor').length,1);
  assert.equal(p.spaceOwner,-1); assert.equal(p.inkContext,undefined);
});
test('delete CANCEL and late repeat/UP never finalize a deletion', () => {
  const {p,calls}=probe();
  p.deleteTouch(event(0)); p.deleteTouch(event(1,-70)); p.deleteTouch(event(3));
  p.deleteClick(true); p.deleteTouch(event(2,-70));
  assert.equal(calls.some(c=>c[0]==='delete'&&c[2]===true),false);
  assert.equal(calls.some(c=>c[0]==='backspace'),false);
});
test('unverified destructive gestures consume intent, including repeat and owner loss, without range edits', () => {
  for (const [x,y] of [[-70,0],[0,-70],[70,0],[0,70]]) {
    const {p,calls}=probe();
    p.deleteTouch(event(0)); p.deleteTouch(event(1,x,y)); p.deleteTouch(event(2,x,y));
    p.deleteClick(); p.deleteClick(true);
    assert.equal(calls.some(c=>['delete','clear','backspace'].includes(c[0])),false);
  }
  const {p,calls}=probe();
  p.deleteTouch(event(0)); p.deleteClick(true);
  p.deleteTouch(event(1,-70)); p.deleteClick(true);
  assert.equal(calls.filter(c=>c[0]==='backspace').length,1,'movement stops future repeats');
  p.deleteTouch(event(0)); p.deleteTouch(event(1,0,0,8)); p.deleteClick();
  assert.equal(calls.filter(c=>c[0]==='backspace').length,1,'missing owner cannot transfer to another pointer');
});
test('ordinary candidate callbacks need DOWN; accessibility remains an explicit identity path', () => {
  const {p,calls}=probe(); const row={id:'1'}, handle={token:'A'};
  p.chooseCandidate(handle); p.chooseActorCandidate(row);
  assert.equal(calls.length,0);
  p.candidateAccessibility(handle,1);
  assert.equal(calls[0][1],handle);
});
test('candidate owner loss cannot transfer to another single pointer', () => {
  const {p,calls}=probe(); const row={id:'1'}, handle={token:'A'};
  p.candidateTouch(handle,event(0)); p.candidateTouch(handle,event(1,0,0,8)); p.chooseCandidate(handle);
  p.actorCandidateTouch(row,event(0)); p.actorCandidateTouch(row,event(2,0,0,8)); p.chooseActorCandidate(row);
  assert.equal(calls.length,0);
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
test('semantic theme resolves every native token in both appearances; handwriting is lazy', () => {
  const theme=readFileSync(new URL('ets/inputmethod/ImeTheme.ets',root),'utf8');
  const names=[...theme.matchAll(/\$r\('app\.color\.([^']+)'\)/g)].map(m=>m[1]);
  assert.equal(names.length,22);
  for(const mode of ['base','dark']) {
    const colors=JSON.parse(readFileSync(new URL(`resources/${mode}/element/color.json`,root),'utf8')).color;
    for(const name of names) assert.ok(colors.some(c=>c.name===name),`${mode}:${name}`);
  }
  assert.ok(panel.includes('private inkContext?: CanvasRenderingContext2D;'));
  assert.ok(method('cancelFrontendTouch').includes('this.inkContext = undefined'));
  assert.ok(panel.includes('Scroll(this.candidateScroller)'),'native vp scrolling retains subpixel offsets without JS truncation');
});

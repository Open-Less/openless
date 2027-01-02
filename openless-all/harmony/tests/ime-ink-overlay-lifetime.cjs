'use strict';
const assert = require('node:assert/strict');
const { stripTypeScriptTypes } = require('node:module');
const read = file => require('node:fs').readFileSync(require('node:path').join(__dirname, '../entry/src/main/ets', file), 'utf8');
const panel = read('components/ime/ImeInk.ets');
const host = read('pages/InputMethodPanel.ets');
const strip = host.slice(host.indexOf('@Builder inkHeader()'), host.indexOf('private oneHandBlank()'));
assert.match(strip, /\.margin\(\{ top: this\.raiseHeight\(\) \}\)/, 'overlay candidates must start on the keyboard surface');
const Frame = new Function('return ' + stripTypeScriptTypes('class Frame { ' + host.slice(host.indexOf('  private raiseHeight()'), host.indexOf('  private surfaceHeight()')) + ' }'))();
const frame = Object.assign(new Frame(), {fixed:()=>true,tail:()=>32,keyboard:'拼音',letterMode:'OverlayHandwriting',zh:true,inkWords:['一']});
assert.equal(frame.raiseHeight(),32);
frame.keyboard='手写'; assert.equal(frame.raiseHeight(),0);
frame.keyboard='拼音'; frame.fixed=()=>false; assert.equal(frame.raiseHeight(),0);
const input = read('inputmethod/InputSession.ets');
const published = [];
const storage = { get: () => '', setOrCreate: (_, rows) => published.push(rows) };
const Session = new Function('imeStorage', 'return ' + stripTypeScriptTypes('class Test { ' + input.slice(input.indexOf('  actorHandwriting('), input.indexOf('  toggleActorScript(')) + ' }'))(storage);
const session = new Session();
const Panel = new Function('session', 'return ' + stripTypeScriptTypes('class Test { ' + panel.slice(panel.indexOf('  private sendInk('), panel.indexOf('  /** Overlay gate')) + ' }'))(session);
let binding = 1;
session.bindingVersion = () => binding;
session.enterHandwriting = () => true;
let request;
session.commitInk = (_, active, show) => { request = { active, show }; };
const ui = Object.assign(new Panel(), { alive: true, overLetters: true, revision: 1 });
ui.sendInk([[{x:1,y:2}]], binding, 0);
ui.revision++;
assert.equal(request.active(), true);
request.show(['A']);
ui.alive = false;
assert.equal(request.active(), false);
request.show(['B']);
ui.alive = true;
binding++;
assert.equal(request.active(), false);
request.show(['C']);
assert.deepEqual(published, [['A']]);
request = undefined; session.encoding = 'ni'; ui.sendInk([[{x:1,y:2}]], binding, 0);
assert.equal(request, undefined, 'new spelling wins over delayed ink');
session.encoding = '';
session.live = { hasDraft: () => false, recognizeInk: () => assert.fail('preview alone cannot commit ink') };
session.actorHandwriting([[{x:1,y:2}]], () => true);
assert.ok(request, 'live overlay must use the normal commit path');
request.show(['中']);
assert.deepEqual(published, [['A'], ['中']]);
request = undefined; session.live.hasDraft = () => true;
session.actorHandwriting([[{x:1,y:2}]], () => true);
assert.equal(request, undefined, 'live spelling wins over delayed ink');
session.live = undefined;
console.log('overlay fallback lifetime passed');
{
  const TouchType = {Down:0,Move:1,Up:2,Cancel:3}; let owner=1, taps=0;
  const body = panel.slice(panel.indexOf('  private gate('),panel.indexOf('  private draw('));
  const gate = require('node:vm').runInNewContext(stripTypeScriptTypes(`class Gate { ${body} } new Gate()`), {
    session:{bindingVersion:()=>owner}, TouchType, INK_SLOP:6, clearTimeout, imeStorage:{setOrCreate(){}} });
  Object.assign(gate,{strokes:[],revision:0,route:0,arbiter:{letter:()=>true,pending:()=>true,cancel(){},touch(e){if(e.type===2)taps++;}},
    clear(){this.strokes=[];this.pointer=-1;},releaseStroke(){this.route=0;},beginStroke(){this.strokes.push(owner);},extendStroke(){},finishStroke(){this.releaseStroke();}});
  const fire=type=>gate.gate({type,touches:[],changedTouches:type===3?[]:[{id:7,x:type===0?1:24,y:1}]});
  const write=()=>{fire(0);fire(1);fire(2);};
  write(); gate.arbiter.letter=()=>false; write(); assert.deepEqual(gate.strokes,[1,1],'continue through key gutter');
  gate.arbiter.letter=()=>true;
  owner++; write(); assert.deepEqual(gate.strokes,[2],'new binding starts a fresh character');
  fire(0);fire(1);owner++;fire(2);assert.deepEqual(gate.strokes,[],'binding changed during stroke');
  write();fire(0);fire(2);assert.equal(taps,1);assert.deepEqual(gate.strokes,[],'tap ends pending ink');
  write();fire(0);fire(1);fire(3);assert.deepEqual(gate.strokes,[],'cancel without points releases ink');
}
{
  const pending = new Map(), delivered = []; let ready = false, serial = 0, owner = 9;
  const source = ['stopRetry','retryEntry','sendInk','clearEntryDraft','beginStroke','aboutToDisappear'].map(name => {
    const at = panel.indexOf((name === 'aboutToDisappear' ? '  ' : '  private ') + name + '('); assert.ok(at >= 0, name);
    return panel.slice(at, panel.indexOf('\n  }',at)+4);
  }).join('\n');
  const pad = require('node:vm').runInNewContext(stripTypeScriptTypes(`class Pad { ${source} } new Pad()`), {
    ENTRY_RETRY_LIMIT:6, ENTRY_RETRY_MS:200, setTimeout:fn=>{pending.set(++serial,fn);return serial;}, clearTimeout:id=>pending.delete(id),
    session:{bindingVersion:()=>owner, enterHandwriting:()=>ready, actorProConfig:()=>({handwriting:true}), commitInk:ink=>delivered.push(ink[0][0].x)} });
  Object.assign(pad,{alive:true,entryReady:false,retryOwner:-1,retryTimer:-1,waitingInk:[],strokes:[],revision:0,
    clear(){},releaseStroke(){},inkColor(){return 'black';},ctx:{width:10,height:10,beginPath(){},moveTo(){}}});
  const send = x=>pad.sendInk([[{x,y:1}]],owner,0);
  const tick = ()=>{assert.equal(pending.size,1);const [id,fn]=pending.entries().next().value;pending.delete(id);fn();};
  send(1); pad.beginStroke(3,4); send(2); tick(); ready=true; tick();
  assert.deepEqual(delivered,[1,2]); assert.equal(pending.size,0);
  pad.entryReady=false; ready=false; send(3); owner++; tick(); assert.equal(pad.waitingInk.length,0);
  send(4); for(let i=0;i<6;i++) tick(); assert.equal(pending.size,0); assert.equal(pad.waitingInk.length,0);
  send(5); pad.aboutToDisappear(); assert.equal(pending.size,0); assert.deepEqual(delivered,[1,2]);
}
{
  const marks = [], delayed = [];
  const source = ['clearInk','clear','sendInk','padMark'].map(name => {
    const at = panel.indexOf('  private ' + name + '('); assert.ok(at >= 0);
    return panel.slice(at, panel.indexOf('\n  }',at)+4);
  }).join('\n');
  const pad = require('node:vm').runInNewContext(stripTypeScriptTypes(`class Pad { ${source} } new Pad()`), {
    clearTimeout:id=>delayed.push(id), session:{bindingVersion:()=>binding, insertSymbol:m=>marks.push(m),
      commitInk:(_,active,show)=>{ marks.push('ink'); request={active,show}; }} });
  Object.assign(pad,{ctx:{clearRect(){}}, pointer:-1, timer:17, previewTimer:18, revision:0, alive:true, entryReady:true, strokes:[[{}]], strokeOwner:binding, markEpoch:0});
  pad.padMark('，'); assert.deepEqual(marks,['ink','，']); assert.ok(delayed.includes(17)&&delayed.includes(18));
  assert.ok(request.active()); request.show(['旧']); assert.equal(pad.choices.length,0);
  pad.padMark('！'); pad.pointer=4; pad.padMark('。'); pad.pointer=-1;
  pad.strokes=[[{}]]; pad.strokeOwner=binding-1; pad.padMark('。'); assert.equal(pad.strokes.length,0);
  pad.entryReady=false; pad.padMark('？'); assert.deepEqual(marks,['ink','，','！']);
}
const src = read('imeactor/ImeLiveController.ts');
const Live = new Function('return ' + stripTypeScriptTypes('class Test { ' + src.slice(src.indexOf('  recognizeInk('), src.indexOf('  private async queueTranslation(')) + ' }'))();
(async () => {
  for (const phase of ['queued','capture','refresh','response','normal']) {
    const actor = session.live = new Live();
    actor.hasDraft = () => false;
    actor.proConfig = { handwriting:true };
    let run, commands = 0, paints = 0;
    actor.enqueue = cb => { run = cb; };
    actor.capture = async () => { if (phase === 'capture') binding++; return {state:{}}; };
    actor.refresh = async () => { if (phase === 'refresh') ui.alive = false; };
    actor.command = async (_, tolerate, paint, revoked, accept) => {
      commands++;
      if (phase === 'response') binding++;
      assert.equal(accept(), phase === 'normal');
      return { events:[] };
    };
    actor.paintStudio = () => paints++;
    ui.alive = true;
    const owner = binding;
    actor.recognizeInk([[{x:1,y:2}]], () => ui.alive && owner === binding);
    if (phase === 'queued') ui.alive = false;
    await run();
    assert.equal(commands, ['response','normal'].includes(phase) ? 1 : 0, phase);
    assert.equal(paints, phase === 'normal' ? 1 : 0, phase);
  }
  const Commit = new Function('return ' + stripTypeScriptTypes('class Test { ' + src.slice(src.indexOf('  commitInk('),src.indexOf('  replaceInk(')) + ' }'))();
  for (const phase of ['queued','capture','refresh','response','normal']) {
    const actor = session.live = new Commit();
    const commands = []; let run; const before = published.length;
    actor.proConfig = { handwriting:true }; actor.hasDraft = () => false;
    actor.enqueue = cb => { run = cb; };
    actor.capture = async () => { if (phase === 'capture') binding++; return {state:{selection:{start:0,end:0}}}; };
    actor.refresh = async () => { if (phase === 'refresh') ui.alive = false; };
    actor.recognize = async () => { if (phase === 'response') binding++; return {events:[{event:'state', snapshot:{revision:2,candidates:[{id:1,text:'中'}]}}]}; };
    actor.command = async row => { commands.push(row.command); return { events:[] }; };
    actor.drain = async (_, done) => done({kind:'commit'}, {state:{document_revision:3}});
    session.commitInk = (...args) => actor.commitInk(...args);
    ui.alive = true; ui.sendInk([[{x:1,y:2}]], binding, 0);
    if (phase === 'queued') ui.alive = false;
    await run();
    assert.deepEqual(commands, phase === 'normal' ? ['lock_and_commit'] : phase === 'response' ? ['clear_handwriting'] : [], phase);
    assert.equal(published.length - before, Number(phase === 'normal'));
  }
  console.log('overlay live lifetime passed');
})().catch(error => { console.error(error); process.exitCode = 1; });

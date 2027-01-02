// task-18 手势仲裁：手写(letter 严格本键)/上滑/长按选择互斥、空格滑动与长按语音互斥。
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const root = path.resolve(__dirname, '..');
const read = (n) => fs.readFileSync(path.join(root, 'entry/src/main/ets/components/ime', n), 'utf8');
const arb = read('ImeTouchArbiter.ets');
const ink = read('ImeInk.ets');
const key = read('ImeKey.ets');
const qwerty = read('ImeQwertyKeyboard.ets');
// 手写：只能从字母键本键启动（0.42 内），缝隙/空格行不算字母。
assert.match(arb, /letter\(x: number, y: number\): boolean \{[\s\S]*?dx <= w \* 0\.42 && dy <= h \* 0\.42/, 'letter() 严格本键');
assert.ok(ink.includes('this.strokes.length < 32 && (this.strokes.length > 0 || arbiter.letter(p.windowX, p.windowY))'), '首笔严格命中字母，续笔允许从字母间隙开始');
assert.match(ink, /\-dy > INK_SLOP \* 0\.8 && \-dy \* 1\.2 > Math\.abs\(dx\)/, '上滑优先于手写');
assert.match(ink, /arbiter\.cancel\(\)[\s\S]*?imeStorage\.setOrCreate\('inkActive', true\)/, '手写接管撤键并置 inkActive');
// 上滑：只有 !popup && !multi && !held 且超过阈值才 swipe；松手分发 secondary 而非 tap。
assert.match(arb, /if \(!c\.popup && !c\.multi && !c\.held && threshold > 0\) \{[\s\S]*?const swipe = up >= threshold/, '长按 popup 时不再判上滑');
assert.match(arb, /if \(first\.swipe\) first\.key\.secondary\(\)/, '上滑松手走 secondary');
// pending(): 手写 gate 只在真 pending 时接管，防止 popup/swipe 已占用后被抢。
assert.match(arb, /pending\(id: number\): boolean [\s\S]*?!c\.swipe && !c\.popup && !c\.held/, 'pending 排除占用');
// 空格：横滑移动光标与长按语音互斥——滑中 consumed 后不触发语音，下划线 jitter 不误杀。
assert.match(key, /if \(!imeStorage\.get<string>\('computerTarget'\) && this\.hold === 'voice' && !this\.consumed && !this\.inkStroke && Math\.abs\(dx\) > 18/, '空格横滑门槛 18vp 且 !inkStroke');
assert.match(key, /this\.dragging = true[\s\S]*?this\.consumed = true[\s\S]*?this\.disarmHold\(\)/, '滑中 disarm 长按');
assert.match(key, /if \(this\.dragging\) \{[\s\S]*?session\.actorMoveCursor\(steps\)/, '滑中走 actorMoveCursor');
assert.match(key, /if \(this\.hold === 'voice' && !this\.consumed\) \{[\s\S]*?Math\.abs\(dx\) > 18 \|\| Math\.abs\(dy\) > 18/, '未 consumed 时 jitter 才 disarm');
// 长按语音：Up/Cancel 只由 ownsVoiceHold 决定 release/cancel，忙碌不误上屏。
assert.match(key, /if \(this\.consumed && this\.hold === 'voice'\) \{[\s\S]*?session\.ownsVoiceHold\(this\.voiceToken\)/, '语音 settle 需 own token');
// 模式切换互斥：letterGestureMode 四模式单值，OverlayHandwriting 时才挂 ImeInk overlay。
assert.match(qwerty, /this\.mode === 'OverlayHandwriting' && this\.pro && session\.actorProConfig\(\)\.handwriting/, 'overlay 只在 OverlayHandwriting 挂载');
const { stripTypeScriptTypes } = require('node:module');
const TouchType = { Down: 0, Move: 1, Up: 2, Cancel: 3 };
let timer;
const Arbiter = require('node:vm').runInNewContext(
  stripTypeScriptTypes(arb.replace('export class', 'class')) + '\nImeTouchArbiter',
  { TouchType, setTimeout(fn) { timer = fn; return 1; }, clearTimeout() { timer = undefined; } });
// First computer-mode touch may precede publication of the remote spelling.
for (const raw of [undefined, null, '']) {
  const board = new Arbiter(), typed = [];
  board.register('b', {width: 50, height: 50, globalPosition: {x: 0, y: 0}},
    () => {}, () => typed.push('b'), () => {}, undefined, true);
  const p = {id: 1, windowX: 25, windowY: 25};
  board.touch({type: TouchType.Down, changedTouches: [p], touches: [p]}, raw, 16);
  board.touch({type: TouchType.Up, changedTouches: [p], touches: []}, raw, 16);
  assert.deepEqual(typed, ['b']);
}
for (const mode of ['tap', 'swipe', 'hold']) for (const missing of [true, false]) {
  const board = new Arbiter(), typed = [], choices = [];
  let pressed = false;
  board.register('a', {width: 50, height: 50, globalPosition: {x: 0, y: 0}},
    down => { pressed = down; }, () => typed.push('a'), () => typed.push('%'), undefined, true,
    action => choices.push(action));
  const p = {id: 0, windowX: 25, windowY: 25};
  const send = (type, changedTouches, touches) => board.touch({type, changedTouches, touches}, '', 16);
  send(TouchType.Down, [p], [p]);
  const delayed = timer;
  if (mode === 'swipe') send(TouchType.Move, [{...p, windowY: 5}], [p]);
  if (mode === 'hold') timer();
  send(TouchType.Up, missing ? [] : [{...p, id: 9}], []);
  delayed();
  assert.equal(pressed, false, mode);
  assert.deepEqual(choices, mode === 'hold' ? ['open', 'cancel'] : []);
  send(TouchType.Down, [p], [p]);
  send(TouchType.Up, [p], []);
  assert.deepEqual(typed, ['a']);
}
for (const mode of ['tap', 'swipe', 'hold']) for (const type of [TouchType.Move, TouchType.Up]) {
  const board = new Arbiter(), typed = [];
  board.register('a', {width: 50, height: 50, globalPosition: {x: 0, y: 0}},
    () => {}, () => typed.push('a'), () => typed.push('%'), undefined, true);
  const touch = (kind, x = 25, y = 25) => board.touch({type: kind,
    changedTouches: [{id: 0, windowX: x, windowY: y}], touches: kind === TouchType.Up ? [] : [{}]}, '', 16);
  touch(TouchType.Down);
  const delayed = timer;
  if (mode === 'swipe') touch(TouchType.Move, 25, 5);
  if (mode === 'hold') timer();
  if (type === TouchType.Move) touch(type, Infinity); else touch(type, 25, NaN);
  delayed();
  touch(TouchType.Up);
  assert.deepEqual(typed, [], `${mode} invalid ${type}`);
  touch(TouchType.Down); touch(TouchType.Up);
  assert.deepEqual(typed, ['a']);
}
for (const mode of ['tap', 'hold', 'swipe', 'return', 'solo', 'cancel', 'empty', 'partial', 'invalidPartial', 'late', 'outsideHold', 'outsideSwipe']) {
  const board = new Arbiter();
  const typed = [];
  for (const [index, code] of ['a', 'b'].entries()) {
    board.register(code, {width: 50, height: 50, globalPosition: {x: index * 50, y: 0}},
      () => {}, () => typed.push(code), () => typed.push('%'), undefined, true);
  }
  function touch(type, id, count, y = 25) {
    const point = {id, windowX: 25 + id * 50, windowY: y};
    board.touch({type, changedTouches: [point], touches: Array(count)}, '', 16);
  }
  touch(TouchType.Down, 0, 1);
  if (mode.startsWith('outside')) {
    if (mode === 'outsideHold') timer();
    else touch(TouchType.Move, 0, 1, 5);
    touch(TouchType.Down, 2, 2);
    touch(TouchType.Up, 2, 1);
    touch(TouchType.Up, 0, 0, 5);
    touch(TouchType.Down, 0, 1);
    touch(TouchType.Up, 0, 0);
    assert.deepEqual(typed, ['a'], mode);
    continue;
  }
  if (mode === 'late') {
    const queued = timer;
    touch(TouchType.Move, 0, 1, 5);
    touch(TouchType.Move, 0, 1);
    queued();
    touch(TouchType.Up, 0, 0);
    assert.deepEqual(typed, ['a'], mode);
    continue;
  }
  if (mode === 'hold') timer();
  if (['swipe', 'return', 'solo'].includes(mode)) touch(TouchType.Move, 0, 1, 5);
  if (mode === 'return') touch(TouchType.Move, 0, 1);
  if (mode === 'solo') {
    touch(TouchType.Up, 0, 0, 5);
    assert.deepEqual(typed, ['%']);
    continue;
  }
  touch(TouchType.Down, 1, 2);
  if (mode === 'partial' || mode === 'invalidPartial') {
    if (mode === 'invalidPartial') touch(TouchType.Move, 0, 2, NaN);
    else touch(TouchType.Cancel, 0, 1);
    touch(TouchType.Up, 1, 0);
    assert.deepEqual(typed, ['b']);
    continue;
  }
  touch(TouchType.Up, 1, 1);
  if (mode === 'cancel' || mode === 'empty') {
    if (mode === 'cancel') touch(TouchType.Cancel, 0, 0);
    else board.touch({type: TouchType.Cancel, changedTouches: [], touches: []}, '', 16);
    touch(TouchType.Up, 0, 0);
    assert.deepEqual(typed, [], mode);
    continue;
  }
  touch(TouchType.Up, 0, 0);
  assert.deepEqual(typed, ['hold', 'swipe'].includes(mode) ? ['b'] : ['a', 'b'], mode);
}
// Exercise the actual overlay and arbiter together, including ArkUI Up lists
// that still contain the finger being lifted.
{
  const gateCode = ink.slice(ink.indexOf("  private releaseStroke("), ink.indexOf("  aboutToDisappear(")) +
    ink.slice(ink.indexOf("  private gate("), ink.indexOf("  private draw("));
  let owner = 1;
  const Gate = require("node:vm").runInNewContext(stripTypeScriptTypes("class Gate {" + gateCode + "} Gate"),
    {TouchType, clearTimeout, imeStorage:{setOrCreate(){}}, session: {bindingVersion: () => owner}, INK_SLOP: 6});
  for (const mode of ["forward", "reverse", "batch", "cancel", "editor", "same", "rolling", "interruptEditor", "interruptCancel"]) {
    const typed = [], overlays = [], board = new Arbiter();
    for (const [i, code] of ["n", "i"].entries()) {
      board.register(code, {width:50, height:50, globalPosition:{x:50*i,y:0}},
        () => {}, () => typed.push(code), () => typed.push("!"));
    }
    const gate = Object.assign(new Gate(), {arbiter:board, route:0, pointer:-1, strokes:[], revision:0,
      onOverlap(active){overlays.push(active);}, clear(){this.pointer=-1;this.strokes=[];}, draft:"", distance:16});
    const point = (id,x) => ({id,x,y:25,windowX:x,windowY:25});
    const a=point(0,25), b=point(1,mode==="same"?25:75);
    const fire=(type,changedTouches,touches)=>{
      gate.gate({type,changedTouches,touches});
      assert.deepEqual(overlays, gate.route===4 ? [true] : overlays.length ? [true,false] : [],mode);
    };
    if(mode==="batch") fire(TouchType.Down,[a,b],[a,b]);
    else {fire(TouchType.Down,[a],[a]); fire(TouchType.Down,[b],[a,b]);}
    if (mode.startsWith("interrupt")) {
      fire(TouchType.Up,[a],[a,b]);
      fire(TouchType.Down,[a],[b,a]);
      assert.deepEqual(typed,["n"]);
      if (mode === "interruptEditor") {
        owner++;
        fire(TouchType.Move,[b],[b,a]);
      } else fire(TouchType.Cancel,[],[]);
      assert.equal(board.hasContacts(),false);
      assert.equal(gate.route,0);
      // A late multi-pointer release must not start a second overlay.
      fire(TouchType.Up,[a,b],[a,b]);
      assert.deepEqual(typed,["n"]);
      fire(TouchType.Down,[b],[b]);
      fire(TouchType.Up,[b],[b]);
      assert.deepEqual(typed,["n","i"]);
      assert.equal(gate.route,0);
      continue;
    }
    if (mode === "rolling") {
      for (let i = 0; i < 20; i++) {
        const [up, held] = i % 2 ? [b,a] : [a,b];
        fire(TouchType.Up,[up],[up,held]);
        fire(TouchType.Down,[up],[held,up]);
        assert.equal(typed.join(""), "ni".repeat(11).slice(0,i+1), "rolling prefix " + i);
      }
      fire(TouchType.Up,[b],[a,b]);
      fire(TouchType.Up,[a],[a]);
      assert.equal(typed.join(""), "ni".repeat(11));
      assert.equal(gate.route,0);
      assert.equal(board.hasContacts(),false);
      continue;
    }
    const [first,last] = mode==="reverse" ? [b,a] : [a,b];
    fire(TouchType.Up,[first],[a,b]);
    assert.deepEqual(typed,[],mode);
    if(mode==="editor") owner++;
    fire(mode==="cancel"?TouchType.Cancel:TouchType.Up,[last],[last]);
    assert.deepEqual(typed,["cancel","editor"].includes(mode)?[]:["n",mode==="same"?"n":"i"],mode);
    assert.equal(board.hasContacts(),false);
    assert.equal(gate.route,0);
  }
}
// Exercise the key’s own popup state with a fixed three-cell layout.
const start = key.indexOf('  private choiceRise(');
const track = key.indexOf('  private trackChoice(', start);
const end = key.indexOf('\n  }', track);
assert.ok(start >= 0 && track > start && end > track, 'popup methods found');
const methods = key.slice(start, end + 4);
const Popup = require('node:vm').runInNewContext(
  stripTypeScriptTypes(`class Popup { ${methods} }`) + '\nPopup');
for (const mode of ['pick', 'leave', 'interrupt', 'cancel', 'invalidY', 'invalidX']) {
  const typed = [];
  const board = new Arbiter();
  const popup = Object.assign(new Popup(), {
    anchorTop: 100, anchorHeight: 50, choiceCellWidth: () => 40, choiceLeftWindow: () => 0,
    choiceAlternatives: () => ['!', '@', '%'], onChoice: value => typed.push(value)
  });
  const send = value => { if (!popup.consumeChoice()) typed.push(value); };
  board.register('a', {width: 50, height: 50, globalPosition: {x: 35, y: 100}},
    () => {}, () => send('a'), () => send('@'), undefined, true, popup.trackChoice.bind(popup));
  function event(type, x, y, id = 0) {
    const point = {id, windowX: x, windowY: y};
    const touches = type === TouchType.Cancel ? [] : Array(id + (type === TouchType.Up ? 0 : 1));
    board.touch({type, changedTouches: [point], touches}, '', 16);
  }
  event(TouchType.Down, 60, 125);
  timer();
  assert.equal(board.choosing(0), true);
  event(TouchType.Move, 95, 65);
  assert.equal(popup.choiceSelect, 2);
  if (mode === 'interrupt') {
    event(TouchType.Down, 180, 125, 1);
    event(TouchType.Up, 180, 125, 1);
  }
  if (mode === 'cancel') event(TouchType.Cancel, 95, 65);
  const releaseX = mode === 'leave' ? 150 : 95;
  event(TouchType.Up, mode === 'invalidX' ? NaN : releaseX, mode === 'invalidY' ? NaN : 65);
  assert.equal(popup.choiceOpen, false);
  assert.equal(popup.choiceItems.length, 0);
  assert.equal(popup.choiceSelect, -1);
  event(TouchType.Down, 60, 125);
  event(TouchType.Up, 60, 125);
  assert.deepEqual(typed, mode === 'pick' ? ['%', 'a'] : ['a'], mode);
}
const directMethods = ['finish', 'touch', 'voiceRouteCurrent'].map(name => {
  const at = key.indexOf(`  private ${name}(`);
  assert.ok(at >= 0);
  return key.slice(at, key.indexOf('\n  }', at) + 4);
}).join('\n');
for (const label of ['空格', '⌫']) for (const mode of ['down', 'move', 'up', 'missing', 'normal', 'heldInvalid', 'heldMissing']) {
  if (label === '⌫' && mode.startsWith('held')) continue;
  const actions = [], activeHoldCancels = new Set();
  const session = { bindingVersion: () => 1, beginDeletePress: () => 1, ownsDeletePress: () => true,
    ownsVoiceHold: () => true, cancelVoiceHold: () => actions.push('cancel'),
    releaseVoiceHold: () => actions.push('release'), moveVoiceHold: () => actions.push('move'),
    endDeletePress() {}, actorMoveCursor: n => actions.push(n) };
  const Direct = require('node:vm').runInNewContext(
    stripTypeScriptTypes(`class Direct { ${directMethods} }`) + '\nDirect',
    { TouchType, activeHoldCancels, session, imeStorage: {get: () => false} });
  const cap = Object.assign(new Direct(), { label, live: true, hold: label === '空格' ? 'voice' : '',
    deleteToken: -1, deleteSteps: -1, pressed: false, pointer: -1, armHold() {}, disarmHold() {},
    tapKey: () => actions.push(label) });
  function send(type, x) {
    const changedTouches = x === null ? [] : [{id: 1, windowX: x, windowY: 10}];
    cap.touch({type, changedTouches, touches: type === TouchType.Up ? [] : [{}], stopPropagation() {}});
  }
  send(TouchType.Down, mode === 'down' ? NaN : 10);
  if (mode === 'move') send(TouchType.Move, Infinity);
  if (mode.startsWith('held')) { cap.consumed = true; cap.voiceToken = 1; }
  send(TouchType.Up, ['missing', 'heldMissing'].includes(mode) ? null : ['up', 'heldInvalid'].includes(mode) ? NaN : 10);
  assert.deepEqual(actions, mode === 'normal' ? [label] : mode.startsWith('held') ? ['cancel'] : [], label + mode);
  assert.equal(cap.pressed, false);
  assert.equal(activeHoldCancels.size, 0);
}
console.log('ime-gesture-arbiter: OK');

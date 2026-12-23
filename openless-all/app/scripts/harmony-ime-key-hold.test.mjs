#!/usr/bin/env node
// current: real ImeKey timer and ImeTouchArbiter dispatch. The original
// monolithic Panel contracts remain separate until all have equivalents.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import { createRequire } from 'node:module';
import test from 'node:test';
const ts = createRequire(import.meta.url)('typescript');

const read = (relative) => readFileSync(new URL(relative, import.meta.url), 'utf8');
const panelSource = read('../../harmony/entry/src/main/ets/pages/InputMethodPanel.ets');
const policySource = read('../../harmony/entry/src/main/ets/inputmethod/KeyHoldGesture.ets');
const transpile = (source) =>
  ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;

const policyExports = {};
vm.runInNewContext(transpile(policySource), { exports: policyExports, console });
const { KeyHoldGesture } = policyExports;
assert.equal(typeof KeyHoldGesture, 'function', 'KeyHoldGesture.ets 必须导出纯策略类');

const key = read('../../harmony/entry/src/main/ets/components/ime/ImeKey.ets');
const arbiter = read('../../harmony/entry/src/main/ets/components/ime/ImeTouchArbiter.ets');
const TouchType = { Down: 0, Up: 1, Move: 2, Cancel: 3 };
function event(type, id = 1, x = 20, y = 20, multi = false) {
  const point = { id, windowX: x, windowY: y };
  return { type, changedTouches: [point], stopPropagation() {},
    touches: multi ? [point, { ...point, id: 2 }] : type === TouchType.Up ? [] : [point] };
}

// Use the actual timer callbacks. No policy mock decides whether a touch commits.
function fixture(label = '空格') {
  const effects = [];
  const timers = new Map();
  let sequence = 0;
  const session = { version: 1, bindingVersion: () => session.version };
  for (const method of ['startVoice', 'releaseVoiceHold', 'cancelVoiceHold', 'moveVoiceHold',
    'beginDeletePress', 'endDeletePress', 'backspace', 'actorMoveCursor']) {
    session[method] = (...args) => effects.push([method, ...args]);
  }
  const sandbox = { exports: {}, TouchType, session,
    setTimeout(fn, delay) { timers.set(++sequence, { fn, delay }); return sequence; },
    clearTimeout(id) { timers.delete(id); } };
  const start = key.indexOf('private repeatDelete(');
  const end = key.indexOf('@Builder face()', start);
  assert.ok(start > 0 && end > start);
  vm.runInNewContext(transpile(`export class Key { ${key.slice(start, end)} }`), sandbox);
  const cap = Object.assign(new sandbox.exports.Key(), {
    label, hold: label === '空格' ? 'voice' : '', delay: 350, deleteSteps: -1, pointer: -1,
    live: true, tapKey: () => effects.push(['tap']), cancelChoice() {}, hideModeOverlay() {},
  });
  const source = read('../../harmony/entry/src/main/ets/inputmethod/InputSession.ets');
  const state = source.slice(source.indexOf('  private deletePress:'), source.indexOf('  private reserveEdit('));
  vm.runInNewContext(transpile(`export class Press { ${state} }`), sandbox);
  const press = new sandbox.exports.Press();
  for (const method of ['beginDeletePress', 'endDeletePress', 'ownsDeletePress']) {
    session[method] = (...args) => {
      if (method !== 'ownsDeletePress') effects.push([method]);
      return press[method](...args);
    };
  }
  return { cap, session, effects, timers, sandbox, press,
    fire() {
      assert.equal(timers.size, 1);
      const [[id, timer]] = timers;
      timers.delete(id);
      timer.fn();
      return timer.delay;
    } };
}

for (const label of ['空格', '⌫']) {
  test(`current: ${label}: stale callback cannot acquire the next press`, () => {
    const { cap, timers, effects, fire } = fixture(label);
    cap.touch(event(TouchType.Down));
    const stale = [...timers.values()][0].fn;
    cap.touch(event(TouchType.Cancel));
    cap.touch(event(TouchType.Down));
    stale();
    assert.equal(effects.some(([name]) => name === 'startVoice' || name === 'backspace'), false);
    assert.equal(fire(), 350);
    cap.touch(event(TouchType.Cancel));
    assert.equal(timers.size, 0);
  });
  test(`current: ${label}: short tap commits once, no timer survives Up or rebind`, () => {
    const { cap, session, effects, timers, fire } = fixture(label);
    cap.touch(event(TouchType.Down));
    cap.touch(event(TouchType.Up));
    cap.touch(event(TouchType.Up));
    assert.equal(timers.size, 0);
    assert.equal(effects.filter(([name]) => name === 'tap').length, 1);
    cap.touch(event(TouchType.Down));
    session.version++;
    fire();
    cap.touch(event(TouchType.Up));
    assert.deepEqual(effects.filter(([name]) => !name.endsWith('DeletePress')), [['tap']]);
    assert.equal(timers.size, 0);
  });
}

test('current: rebind before voice Up never moves the new editor’s voice hold', () => {
  const { cap, session, effects, fire } = fixture();
  cap.touch(event(TouchType.Down));
  fire();
  session.version++;
  cap.touch(event(TouchType.Up, 1, 20, 90));
  assert.deepEqual(effects, [['startVoice', true]]);
});

for (const terminal of ['timer', 'up', 'unmount']) {
  test(`current: stale delete ${terminal} cannot affect a newer press`, () => {
    const { cap, session, effects, press, fire } = fixture('⌫');
    cap.touch(event(TouchType.Down));
    session.beginDeletePress();
    if (terminal === 'timer') fire();
    if (terminal === 'up') cap.touch(event(TouchType.Up));
    cap.aboutToDisappear();
    assert.equal(press.deleteHeld, true);
    assert.equal(effects.some(([name]) => name === 'backspace' || name === 'tap'), false);
    session.endDeletePress();
    assert.equal(press.deleteHeld, false);
  });
}

test('current: delete repeats at 75ms; cancel stops repeat without a final tap', () => {
  const { cap, effects, timers, fire } = fixture('⌫');
  cap.touch(event(TouchType.Down));
  assert.equal(fire(), 350);
  assert.equal(fire(), 75);
  cap.touch(event(TouchType.Cancel));
  cap.touch(event(TouchType.Up));
  assert.deepEqual(effects, [['beginDeletePress'], ['backspace', true], ['backspace', true], ['endDeletePress']]);
  assert.equal(timers.size, 0);
});

for (const terminal of ['release', 'multi', 'cancel', 'unmount']) {
  test(`current: voice owner settles once on ${terminal}`, () => {
    const { cap, effects, fire } = fixture();
    cap.touch(event(TouchType.Down));
    cap.touch(event(TouchType.Move, 1, 21, 21));
    fire();
    cap.touch(event(TouchType.Up, 2));
    assert.deepEqual(effects, [['startVoice', true]]);
    if (terminal === 'unmount') cap.aboutToDisappear();
    else if (terminal === 'multi') cap.touch(event(TouchType.Down, 1, 20, 20, true));
    else cap.touch(event(terminal === 'release' ? TouchType.Up : TouchType.Cancel));
    cap.touch(event(TouchType.Up));
    assert.deepEqual(effects, terminal === 'release' ?
      [['startVoice', true], ['moveVoiceHold', 0], ['releaseVoiceHold']] :
      [['startVoice', true], ['cancelVoiceHold']]);
  });
}

test('current: measured letter targets: split registrations, cancellation and late timers', () => {
  const { sandbox, timers, effects, fire } = fixture();
  vm.runInNewContext(transpile(arbiter), sandbox);
  const owner = new sandbox.exports.ImeTouchArbiter();
  for (const [id, x] of [['left', 0], ['right', 100]]) {
    owner.register('g', { width: 50, height: 50, globalPosition: { x, y: 0 } }, () => {},
      () => effects.push(id), () => effects.push('secondary'), () => effects.push('hold'), false, undefined, id);
  }
  const send = (type, id, x) => owner.touch(event(type, id, x), '', 20);
  send(TouchType.Down, 1, 20);
  assert.equal(timers.size, 1);
  const late = [...timers.values()][0].fn;
  owner.unregister('left');
  late();
  send(TouchType.Up, 1, 20);
  assert.deepEqual(effects, []);
  send(TouchType.Down, 2, 120);
  fire();
  send(TouchType.Up, 2, 120);
  send(TouchType.Down, 3, 120);
  send(TouchType.Up, 3, 120);
  assert.deepEqual(effects, ['hold', 'right']);
});

test('original Panel hold contracts', () => {
const keyContextStart = panelSource.indexOf('  private keyContext(): string {');
const keyContextEnd = panelSource.indexOf('\n  private ', keyContextStart + 10);
assert.ok(keyContextStart > 0 && keyContextEnd > keyContextStart, 'Panel 缺少 keyContext');
const keyContextMethod = panelSource.slice(keyContextStart, keyContextEnd);
const swipeStart = panelSource.indexOf('  private liveSwipeEnabled(): boolean {');
const swipeEnd = panelSource.indexOf('\n  private ', swipeStart + 10);
assert.ok(swipeStart > 0 && swipeEnd > swipeStart, 'Panel 缺少 liveSwipeEnabled');
const liveSwipeMethod = panelSource.slice(swipeStart, swipeEnd);

const helperStart = panelSource.indexOf('  private keyHoldContext(): string {');
const touchStart = panelSource.indexOf('  private handleKeyTouch(', helperStart);
assert.ok(helperStart > 0 && touchStart > helperStart, 'Panel 缺少 keyHoldContext/handleKeyTouch');
const helperEnd = panelSource.indexOf('\n  private ', touchStart + 10);
assert.ok(helperEnd > touchStart, '无法定位 Panel 辅助方法块结尾');
const helperMethods = panelSource.slice(helperStart, helperEnd);

let bindingVersion = 1;
const calls = { start: 0, release: 0, cancel: 0, space: 0, backspace: 0 };
const inputSession = {
  beginDeletePress() {}, endDeletePress() {},
  bindingVersion: () => bindingVersion,
  startVoice: () => {
    calls.start += 1;
  },
  releaseVoiceHold: () => {
    calls.release += 1;
  },
  cancelVoiceHold: () => {
    calls.cancel += 1;
  },
  space: () => {
    calls.space += 1;
  },
  backspace: () => {
    calls.backspace += 1;
  },
};
const probeSandbox = {
  exports: {},
  inputSession,
  console,
  imeStorage: { get: () => true },
  TouchType: { Down: 0, Up: 1, Move: 2, Cancel: 3 },
  AccessibilityAction: { UNDEFINED_ACTION: 0, ACCESSIBILITY_CLICK: 1 },
  AccessibilityActionInterceptResult: { ACTION_INTERCEPT: 0, ACTION_CONTINUE: 1, ACTION_RISE: 2 },
};
const probeSource = `
class PanelProbe {
  keyHold;
  keyboardLayout = 'standard';
  chinese = false;
  layer = 0;
  symbolPage = 0;
  utility = 0;
  connected = true;
  fullAccess = true;
  password = false;
  voicePhase = 'idle';
  pendingCommit = false;
  rimeReady = true;
  keyHeight = 52;
  keyWidth = 52;
  keyboardWidth = 574;
  showNumberRow = true;
  swipeSymbols = true;
  constructor(keyHold) { this.keyHold = keyHold; }
${liveSwipeMethod}
${keyContextMethod}
${helperMethods}
}
exports.PanelProbe = PanelProbe;
`;
vm.runInNewContext(transpile(probeSource), probeSandbox);
const PanelProbe = probeSandbox.exports.PanelProbe;

const point = (id, x, y) => ({ id, x, y });
const touchEvent = (type, points, changed) => ({
  type,
  touches: points,
  changedTouches: changed,
  stopPropagation() {},
});
const resetCalls = () => {
  calls.start = 0;
  calls.release = 0;
  calls.cancel = 0;
  calls.space = 0;
  calls.backspace = 0;
};
const newProbe = () => new PanelProbe(new KeyHoldGesture());
const AccessibilityIntercept = { INTERCEPT: 0, CONTINUE: 1 };

// Panel builder 的 hold 状态机（与 Panel 中 gesture 回调一致的最小驱动）
function spaceLongPress(probe, keyId) {
  probe.syncKeyHoldContext();
  if (probe.keyHold.isCancelled(keyId)) return;
  if (!probe.keyHold.claimHoldVoice(keyId)) {
    probe.keyHold.markLongPress(keyId);
    return;
  }
  if (probe.fullAccess && !probe.password && probe.voicePhase === 'idle')
    inputSession.startVoice(true);
  else probe.keyHold.cancelHeld(keyId);
}
function spaceTap(probe, keyId) {
  probe.syncKeyHoldContext();
  if (probe.keyHold.tapAllowed(keyId)) inputSession.space();
}
function backspaceClick(probe, keyId) {
  probe.syncKeyHoldContext();
  if (probe.keyHold.tapAllowed(keyId)) inputSession.backspace();
}
function backspaceRepeat(probe, keyId) {
  probe.syncKeyHoldContext();
  if (probe.keyHold.repeatAllowed(keyId)) inputSession.backspace();
}

// ===================== 1) 真实触摸：几何、多指、滑出 =====================
{
  resetCalls();
  const probe = newProbe();
  probe.keyHold.setBounds('backspace:letters', 100, 50);
  probe.handleKeyTouch('backspace:letters', touchEvent(0, [point(1, 10, 10)], [point(1, 10, 10)]));
  assert.equal(probe.keyHold.pointerId('backspace:letters'), 1);
  backspaceRepeat(probe, 'backspace:letters');
  assert.equal(calls.backspace, 1, '范围内长按应派发一次删除');
  // 多指：changedTouches 是新指、原手指仍在 touches 中 -> 取消本键 hold
  probe.handleKeyTouch(
    'backspace:letters',
    touchEvent(0, [point(1, 10, 10), point(2, 40, 10)], [point(2, 40, 10)]),
  );
  assert.equal(probe.keyHold.pointerId('backspace:letters'), -1, '多指后原按压必须失效');
  backspaceRepeat(probe, 'backspace:letters');
  assert.equal(calls.backspace, 1, '多指取消后 repeat 不得继续派发');
  backspaceClick(probe, 'backspace:letters');
  assert.equal(calls.backspace, 1, '多指取消后 click 不得补删');
  // 新指 Up / 原指 Up 都不结算语音
  probe.handleKeyTouch('backspace:letters', touchEvent(1, [point(1, 10, 10)], [point(2, 40, 10)]));
  probe.handleKeyTouch('backspace:letters', touchEvent(1, [], [point(1, 10, 10)]));
  assert.equal(calls.release + calls.cancel, 0);
}
{
  resetCalls();
  const probe = newProbe();
  probe.keyHold.setBounds('backspace:numpad', 100, 50);
  probe.handleKeyTouch('backspace:numpad', touchEvent(0, [point(1, 10, 10)], [point(1, 10, 10)]));
  backspaceRepeat(probe, 'backspace:numpad');
  assert.equal(calls.backspace, 1);
  probe.handleKeyTouch('backspace:numpad', touchEvent(2, [point(1, 300, 10)], [point(1, 300, 10)]));
  assert.equal(probe.keyHold.pointerId('backspace:numpad'), -1, 'Move 出界应立即结束按压');
  backspaceRepeat(probe, 'backspace:numpad');
  assert.equal(calls.backspace, 1, '滑出后 repeat 不得继续');
  // 回内不复活
  probe.handleKeyTouch('backspace:numpad', touchEvent(2, [point(1, 10, 10)], [point(1, 10, 10)]));
  backspaceRepeat(probe, 'backspace:numpad');
  assert.equal(calls.backspace, 1, '回到键内不得复活');
  probe.handleKeyTouch('backspace:numpad', touchEvent(1, [], [point(1, 10, 10)]));
  backspaceClick(probe, 'backspace:numpad');
  assert.equal(calls.backspace, 1, '滑出未长按时 click 也不得补删');
}

// ===================== 2) tap consume / 重复回调 =====================
{
  resetCalls();
  const probe = newProbe();
  probe.keyHold.setBounds('backspace:letters', 100, 50);
  probe.handleKeyTouch('backspace:letters', touchEvent(0, [point(1, 10, 10)], [point(1, 10, 10)]));
  probe.handleKeyTouch('backspace:letters', touchEvent(1, [], [point(1, 10, 10)]));
  backspaceClick(probe, 'backspace:letters');
  assert.equal(calls.backspace, 1, '普通短 tap 删除一次');
  // 同一次 press 的重复 click（例如 TouchUp 与 onClick 双回调）不得第二次删除
  backspaceClick(probe, 'backspace:letters');
  assert.equal(calls.backspace, 1, '同一 press 只能 consume 一次 tap');
}
{
  resetCalls();
  const probe = newProbe();
  probe.keyHold.setBounds('space:main', 200, 50);
  probe.handleKeyTouch('space:main', touchEvent(0, [point(7, 20, 20)], [point(7, 20, 20)]));
  probe.handleKeyTouch('space:main', touchEvent(1, [], [point(7, 20, 20)]));
  spaceTap(probe, 'space:main');
  spaceTap(probe, 'space:main');
  assert.equal(calls.space, 1, '空格 tap 重复回调也只能输入一次');
}

// ===================== 3) 空格 hold：commit/两种顺序/滑出/系统取消 =====================
{
  resetCalls();
  const probe = newProbe();
  probe.keyHold.setBounds('space:main', 200, 50);
  probe.handleKeyTouch('space:main', touchEvent(0, [point(7, 20, 20)], [point(7, 20, 20)]));
  spaceLongPress(probe, 'space:main');
  assert.equal(calls.start, 1);
  spaceTap(probe, 'space:main');
  assert.equal(calls.space, 0, '长按后不得补空格');
  probe.handleKeyTouch('space:main', touchEvent(1, [], [point(7, 20, 20)]));
  assert.equal(calls.release, 1, 'Touch Up 先到提交一次');
  probe.applyHoldResult('space:main', probe.keyHold.finishGesture('space:main'));
  assert.equal(calls.release, 1, 'GestureEnd 后到不得重复');
}
{
  resetCalls();
  const probe = newProbe();
  probe.keyHold.setBounds('space:main', 200, 50);
  probe.handleKeyTouch('space:main', touchEvent(0, [point(7, 20, 20)], [point(7, 20, 20)]));
  spaceLongPress(probe, 'space:main');
  probe.applyHoldResult('space:main', probe.keyHold.finishGesture('space:main'));
  assert.equal(calls.release, 1, 'GestureEnd 先到提交一次');
  probe.handleKeyTouch('space:main', touchEvent(1, [], [point(7, 20, 20)]));
  assert.equal(calls.release, 1, 'Touch Up 后到不得重复');
}
{
  resetCalls();
  const probe = newProbe();
  probe.keyHold.setBounds('space:main', 200, 50);
  probe.handleKeyTouch('space:main', touchEvent(0, [point(7, 20, 20)], [point(7, 20, 20)]));
  spaceLongPress(probe, 'space:main');
  probe.handleKeyTouch('space:main', touchEvent(2, [point(7, 300, 20)], [point(7, 300, 20)]));
  assert.equal(calls.cancel, 1, 'Move 出界应立即取消（同步清 voiceHolding），不等 Up');
  assert.equal(calls.release, 0);
  probe.handleKeyTouch('space:main', touchEvent(1, [], [point(7, 300, 20)]));
  assert.equal(calls.cancel, 1, '取消后抬手不得重复取消');
  assert.equal(calls.release, 0, '取消后抬手不得提交');
  probe.applyHoldResult('space:main', probe.keyHold.finishGesture('space:main'));
  assert.equal(calls.cancel, 1, 'GestureEnd 幂等');
}
{
  resetCalls();
  const probe = newProbe();
  probe.keyHold.setBounds('space:main', 200, 50);
  probe.handleKeyTouch('space:main', touchEvent(0, [point(7, 20, 20)], [point(7, 20, 20)]));
  spaceLongPress(probe, 'space:main');
  probe.handleKeyTouch('space:main', touchEvent(3, [], []));
  assert.equal(calls.cancel, 1, '系统 TouchCancel 应取消 hold');
  probe.applyHoldResult('space:main', probe.keyHold.cancelGesture('space:main'));
  assert.equal(calls.cancel, 1, 'GestureCancel 后到不得重复');
  probe.handleKeyTouch('space:main', touchEvent(1, [], [point(7, 20, 20)]));
  assert.equal(calls.release, 0, '取消后抬手不得 release');
}
{
  // 多指 Down 立即取消空格 hold（changedTouches 新 id ≠ 原 id）
  resetCalls();
  const probe = newProbe();
  probe.keyHold.setBounds('space:left', 120, 50);
  probe.handleKeyTouch('space:left', touchEvent(0, [point(1, 10, 10)], [point(1, 10, 10)]));
  spaceLongPress(probe, 'space:left');
  assert.equal(calls.start, 1);
  probe.handleKeyTouch(
    'space:left',
    touchEvent(0, [point(1, 10, 10), point(2, 30, 10)], [point(2, 30, 10)]),
  );
  assert.equal(calls.cancel, 1, '第二指按下应立即取消本键 hold');
  assert.equal(probe.keyHold.pointerId('space:left'), -1);
  probe.handleKeyTouch('space:left', touchEvent(1, [], [point(2, 30, 10)]));
  probe.handleKeyTouch('space:left', touchEvent(1, [], [point(1, 10, 10)]));
  assert.equal(calls.release, 0);
}

// ===================== 4) split：非 owner 不得结束已持有语音 =====================
{
  resetCalls();
  const probe = newProbe();
  probe.keyHold.setBounds('space:left', 120, 50);
  probe.keyHold.setBounds('space:right', 120, 50);
  probe.handleKeyTouch('space:left', touchEvent(0, [point(1, 10, 10)], [point(1, 10, 10)]));
  spaceLongPress(probe, 'space:left');
  assert.equal(calls.start, 1);
  probe.handleKeyTouch('space:right', touchEvent(0, [point(2, 10, 10)], [point(2, 10, 10)]));
  spaceLongPress(probe, 'space:right');
  assert.equal(calls.start, 1, '另一空格键不得重复启动');
  assert.equal(probe.keyHold.claimHoldVoice('space:right'), false);
  assert.equal(probe.keyHold.finishGesture('space:right'), 'none');
  probe.handleKeyTouch('space:right', touchEvent(1, [], [point(2, 10, 10)]));
  assert.equal(calls.release + calls.cancel, 0, '非 owner 结束不得动原语音');
  probe.handleKeyTouch('space:left', touchEvent(1, [], [point(1, 10, 10)]));
  assert.equal(calls.release, 1, '只有 owner 结束才提交');
}

{
  // split 左键持有语音 + 右键第二指 Down：任意 touches>1 统一 invalidate，两键 lateUp/tap 均封
  resetCalls();
  const probe = newProbe();
  probe.keyHold.setBounds('space:left', 120, 50);
  probe.keyHold.setBounds('space:right', 120, 50);
  probe.handleKeyTouch('space:left', touchEvent(0, [point(1, 10, 10)], [point(1, 10, 10)]));
  spaceLongPress(probe, 'space:left');
  assert.equal(calls.start, 1, '左键先持有语音');
  // 右键上的新 Down（changedTouches 是右指，原指针在 touches 中）：必须取消左键 owner
  probe.handleKeyTouch(
    'space:right',
    touchEvent(0, [point(1, 10, 10), point(2, 30, 10)], [point(2, 30, 10)]),
  );
  assert.equal(calls.cancel, 1, 'split 右键新 Down 必须取消左键 owned hold');
  assert.equal(probe.keyHold.pointerId('space:left'), -1, '左键按压失效');
  assert.equal(probe.keyHold.pointerId('space:right'), -1, '多指 Down 不得开启右键新 begin');
  probe.applyHoldResult('space:left', probe.keyHold.finishGesture('space:left'));
  probe.applyHoldResult('space:right', probe.keyHold.finishGesture('space:right'));
  probe.handleKeyTouch('space:left', touchEvent(1, [], [point(1, 10, 10)]));
  probe.handleKeyTouch('space:right', touchEvent(1, [], [point(2, 30, 10)]));
  assert.equal(calls.release, 0, '两键 late Up 均不得提交');
  assert.equal(calls.cancel, 1, '两键 late cancel/release 均不得重复');
  assert.equal(probe.keyHold.tapAllowed('space:left'), false);
  assert.equal(probe.keyHold.tapAllowed('space:right'), false);
  // 多指取消后，可信无障碍单击仍可各分发一次
  assert.equal(
    probe.handleKeyAccessibilityAction('space:main', 1),
    AccessibilityIntercept.INTERCEPT,
  );
  assert.equal(calls.space, 1);
  assert.equal(
    probe.handleKeyAccessibilityAction('backspace:letters', 1),
    AccessibilityIntercept.INTERCEPT,
  );
  assert.equal(calls.backspace, 1);
}

// ===================== 5) BASIC / 无障碍 =====================
{
  resetCalls();
  const probe = newProbe();
  probe.fullAccess = false;
  probe.keyHold.setBounds('space:main', 200, 50);
  probe.handleKeyTouch('space:main', touchEvent(0, [point(7, 20, 20)], [point(7, 20, 20)]));
  spaceLongPress(probe, 'space:main');
  assert.equal(calls.start, 0, 'BASIC 不得启动语音');
  assert.equal(probe.keyHold.tapAllowed('space:main'), false, 'BASIC 长按不得补空格');
  probe.handleKeyTouch('space:main', touchEvent(1, [], [point(7, 20, 20)]));
  probe.handleKeyTouch('space:main', touchEvent(0, [point(8, 20, 20)], [point(8, 20, 20)]));
  spaceTap(probe, 'space:main');
  assert.equal(calls.space, 1, 'BASIC 普通短按空格仍可用');
  assert.equal(calls.release + calls.cancel, 0);
}
{
  // 无 touch：generic longpress/repeat/tap 一律不启用；无障碍单击走 Panel 显式 intercept 路径。
  resetCalls();
  const probe = newProbe();
  probe.syncKeyHoldContext();
  assert.equal(
    probe.keyHold.tapAllowed('backspace:numpad'),
    false,
    '无 touch 的 generic tap 不再放行（无障碍走显式 intercept）',
  );
  assert.equal(
    probe.keyHold.repeatAllowed('backspace:numpad'),
    false,
    '无 touch 的 long-press/repeat 不再启用（避免晚到旧回调连删）',
  );
  assert.equal(
    probe.keyHold.claimHoldVoice('space:main'),
    false,
    '无 touch 的 longpress 不再隐式持有语音（语音入口 toolbar 可点击）',
  );
  // 可信无障碍单击：按当前 enabled 条件强制分发一次并 INTERCEPT 默认 click
  assert.equal(
    probe.handleKeyAccessibilityAction('backspace:numpad', 1),
    AccessibilityIntercept.INTERCEPT,
    '无障碍单击必须 INTERCEPT 默认行为',
  );
  assert.equal(calls.backspace, 1, '无障碍单击删除一次');
  assert.equal(
    probe.handleKeyAccessibilityAction('space:main', 1),
    AccessibilityIntercept.INTERCEPT,
  );
  assert.equal(calls.space, 1, '无障碍单击空格一次');
  // 非 click 动作 / 不可编辑状态：CONTINUE，不 dispatch
  assert.equal(
    probe.handleKeyAccessibilityAction('space:main', 0),
    AccessibilityIntercept.CONTINUE,
  );
  probe.connected = false;
  assert.equal(
    probe.handleKeyAccessibilityAction('backspace:numpad', 1),
    AccessibilityIntercept.CONTINUE,
  );
  assert.equal(calls.backspace, 1, 'disabled 时无障碍 click 不得 dispatch');
}

// ===================== 6) 真实触摸 Up 后迟到 onAction 不得复活 =====================
{
  resetCalls();
  const probe = newProbe();
  probe.keyHold.setBounds('space:main', 200, 50);
  probe.handleKeyTouch('space:main', touchEvent(0, [point(5, 20, 20)], [point(5, 20, 20)]));
  probe.handleKeyTouch('space:main', touchEvent(1, [], [point(5, 20, 20)]));
  assert.equal(
    probe.keyHold.claimHoldVoice('space:main'),
    false,
    '真实手指已 Up，迟到 onAction 不得创建隐式 press 复活',
  );
  probe.applyHoldResult('space:main', probe.keyHold.finishGesture('space:main'));
  assert.equal(calls.release + calls.cancel, 0);
  // 迟到 repeat 同样不得动作（无 press 不再走 implicit 分支）
  assert.equal(
    probe.keyHold.repeatAllowed('backspace:letters'),
    false,
    '无 touch 的迟到 repeat 必须拒绝',
  );
  const second = newProbe();
  second.keyHold.setBounds('backspace:letters', 100, 50);
  second.handleKeyTouch('backspace:letters', touchEvent(0, [point(1, 10, 10)], [point(1, 10, 10)]));
  second.handleKeyTouch('backspace:letters', touchEvent(1, [], [point(1, 10, 10)]));
  assert.equal(
    second.keyHold.repeatAllowed('backspace:letters'),
    false,
    '真实触摸 finished 后迟到 repeat 不得继续删除',
  );
}

// ===================== 7) 目标/上下文切换：迟到动作无效 =====================
{
  resetCalls();
  const probe = newProbe();
  probe.keyHold.setBounds('space:main', 200, 50);
  probe.handleKeyTouch('space:main', touchEvent(0, [point(7, 20, 20)], [point(7, 20, 20)]));
  spaceLongPress(probe, 'space:main');
  assert.equal(calls.start, 1);
  probe.keyboardLayout = 'split';
  probe.syncKeyHoldContext();
  assert.equal(calls.cancel, 1, '上下文变化应取消旧 hold voice');
  assert.equal(probe.keyHold.finishGesture('space:main'), 'none');
  probe.handleKeyTouch('space:main', touchEvent(1, [], [point(7, 20, 20)]));
  assert.equal(calls.release, 0);
  // 迟到 tap 不得写新输入框
  assert.equal(
    probe.keyHold.tapAllowed('space:main'),
    false,
    'invalidate 后迟到 generic tap 必须拒绝',
  );
  assert.equal(probe.keyHold.repeatAllowed('backspace:letters'), false);
  // 可信无障碍单击不受旧 key 失效状态影响：换目标后仍按当前 enabled 条件分发一次
  assert.equal(
    probe.handleKeyAccessibilityAction('space:main', 1),
    AccessibilityIntercept.INTERCEPT,
  );
  assert.equal(calls.space, 1, '换目标后无障碍单击应成功一次');
  assert.equal(calls.release, 0, '旧物理 hold 的迟到 release 不得发生');
}
{
  // A→B 连接切换但 connected 仍为 true：bindingVersion 变化必须使旧 hold 失效
  resetCalls();
  const probe = newProbe();
  probe.keyHold.setBounds('space:main', 200, 50);
  probe.handleKeyTouch('space:main', touchEvent(0, [point(7, 20, 20)], [point(7, 20, 20)]));
  spaceLongPress(probe, 'space:main');
  assert.equal(calls.start, 1);
  bindingVersion += 1;
  probe.syncKeyHoldContext();
  assert.equal(calls.cancel, 1, 'bindingVersion 变化应取消旧 hold voice');
  assert.equal(probe.keyHold.finishGesture('space:main'), 'none');
  probe.handleKeyTouch('space:main', touchEvent(1, [], [point(7, 20, 20)]));
  assert.equal(calls.release, 0, '旧连接迟到 Up 不得提交到新输入框');
  assert.equal(probe.keyHold.tapAllowed('space:main'), false);
}

// ===================== 8) 真实触摸但几何未知：拒绝 hold/repeat =====================
{
  resetCalls();
  const probe = newProbe();
  probe.handleKeyTouch('space:main', touchEvent(0, [point(1, 10, 10)], [point(1, 10, 10)]));
  assert.equal(
    probe.keyHold.claimHoldVoice('space:main'),
    false,
    '真实触摸尚未收到 onAreaChange 几何时不得持有 hold voice',
  );
  spaceLongPress(probe, 'space:main');
  assert.equal(calls.start, 0);
  probe.handleKeyTouch('space:main', touchEvent(1, [], [point(1, 10, 10)]));
  assert.equal(calls.release + calls.cancel, 0);
  // 退格同理：真实触摸未知几何不连删
  const bs = newProbe();
  bs.handleKeyTouch('backspace:letters', touchEvent(0, [point(1, 10, 10)], [point(1, 10, 10)]));
  assert.equal(bs.keyHold.repeatAllowed('backspace:letters'), false, '真实触摸未知几何时不得连删');
  assert.equal(bs.keyHold.move('backspace:letters', 1, 5000, 5000), false);
  // 已知几何外下压即取消
  const bounded = newProbe();
  bounded.keyHold.setBounds('backspace:numpad', 100, 50);
  bounded.keyHold.begin('backspace:numpad', 1, 150, 10);
  assert.equal(bounded.keyHold.isCancelled('backspace:numpad'), true);
}

// ===================== 8b) 几何尺寸单独变化（layout 名不变）也必须失效旧 hold =====================
{
  resetCalls();
  const probe = newProbe();
  probe.keyHold.setBounds('space:main', 200, 50);
  probe.handleKeyTouch('space:main', touchEvent(0, [point(7, 20, 20)], [point(7, 20, 20)]));
  spaceLongPress(probe, 'space:main');
  assert.equal(calls.start, 1);
  // 分屏/floating 只改变 key 尺寸，keyboardLayout/bindingVersion 名不变
  probe.keyHeight = 76;
  probe.keyboardWidth = 900;
  probe.syncKeyHoldContext();
  assert.equal(calls.cancel, 1, '仅几何尺寸变化也必须取消旧 hold');
  assert.equal(probe.keyHold.finishGesture('space:main'), 'none');
  probe.handleKeyTouch('space:main', touchEvent(1, [], [point(7, 20, 20)]));
  assert.equal(calls.release, 0, '旧 press 不得用旧 bounds 迟到 release');
}

// ===================== 8c) setBounds 非法值必须清缓存，不得保留旧 bounds =====================
{
  resetCalls();
  const probe = newProbe();
  const keyId = 'backspace:letters';
  probe.keyHold.setBounds(keyId, 100, 50);
  probe.handleKeyTouch(keyId, touchEvent(0, [point(1, 10, 10)], [point(1, 10, 10)]));
  assert.equal(probe.keyHold.repeatAllowed(keyId), true, '已知几何下允许长按连删');
  probe.handleKeyTouch(keyId, touchEvent(1, [], [point(1, 10, 10)]));
  // onAreaChange 报出非法/未知几何：必须删除旧 width/height
  probe.keyHold.setBounds(keyId, 0, 0);
  probe.keyHold.setBounds(keyId, Number.NaN, 50);
  probe.keyHold.setBounds(keyId, Infinity, 50);
  // 新真实 Down 后 hold/repeat 必须拒绝（短 tap 与显式 a11y 仍可）
  probe.handleKeyTouch(keyId, touchEvent(0, [point(2, 10, 10)], [point(2, 10, 10)]));
  assert.equal(probe.keyHold.repeatAllowed(keyId), false, '旧 bounds 不得复用；未知几何拒绝连删');
  assert.equal(probe.keyHold.claimHoldVoice('space:main'), false);
  assert.equal(probe.keyHold.move(keyId, 2, 5000, 5000), false, '未知几何不做移动判定');
  backspaceClick(probe, keyId);
  assert.equal(calls.backspace, 1, '短 tap 不依赖 bounds，仍删除一次');
  assert.equal(
    probe.handleKeyAccessibilityAction('backspace:letters', 1),
    AccessibilityIntercept.INTERCEPT,
  );
  assert.equal(calls.backspace, 2, '显式无障碍单击不依赖 bounds，仍分发一次');
}

// ===================== 9) Panel builder 接线断言 =====================
assert.ok(panelSource.includes("this.spaceKey(1.2, 'space:left')"));
assert.ok(panelSource.includes("this.spaceKey(1.2, 'space:right')"));
assert.ok(panelSource.includes("this.spaceKey(3.2, 'space:main')"));
assert.ok(panelSource.includes("this.keyHold.setBounds('backspace:letters'"));
assert.ok(panelSource.includes("this.keyHold.setBounds('backspace:numpad'"));
assert.ok(panelSource.includes("this.handleKeyTouch('backspace:letters'"));
assert.ok(panelSource.includes("this.handleKeyTouch('backspace:numpad'"));
assert.ok(panelSource.includes('this.keyHold.setBounds(keyId'));
assert.ok(panelSource.includes('this.handleKeyTouch(keyId'));
assert.ok(
  panelSource.includes(
    "return this.keyContext() + ':' + this.connected + ':' + this.fullAccess + ':' + this.password +",
  ),
  'keyHoldContext 必须包含 inputSession.bindingVersion（经 keyContext 的 generation）与安全/密码状态',
);
assert.ok(
  panelSource.includes('if (event.touches.length > 1)'),
  '多指必须在 Panel 分发层统一取消本键/其它键的 hold',
);
assert.ok(
  panelSource.includes('this.keyHold.cancelHeld(keyId)'),
  'multi-finger/Move-out 必须立即取消',
);
assert.ok(
  panelSource.includes('LongPressGesture({ duration: SPACE_VOICE_DELAY, repeat: false })') &&
    read('../../harmony/entry/src/main/ets/inputmethod/KeyboardMetrics.ts').includes('SPACE_VOICE_DELAY: number = 250;'),
  '所有空格共用 250ms 语音阈值，不受普通按键长按设置影响',
);
assert.equal(
  (panelSource.match(/LongPressGesture\(\{ repeat: true \}\)/g) || []).length,
  2,
  '两处退格保持默认 500ms repeat 节奏（不得覆盖 duration）',
);
assert.ok(
  panelSource.includes(
    "if (this.keyHold.tapAllowed('backspace:letters')) inputSession.backspace();",
  ),
);
assert.ok(
  panelSource.includes(
    "if (this.keyHold.repeatAllowed('backspace:numpad')) inputSession.backspace(true);",
  ),
);
assert.ok(
  panelSource.includes(
    "if (this.fullAccess && !this.password && this.voicePhase === 'idle') inputSession.startVoice(true);",
  ),
  '空格长按语音仍必须同时满足 FULL/非密码/空闲（保留旧行为）',
);
assert.ok(
  panelSource.includes(
    'if (!this.keyHold.claimHoldVoice(keyId)) {\n              this.keyHold.markLongPress(keyId);\n              return;\n            }',
  ),
  'claim 失败必须先 markLongPress 再返回，避免补发 tap',
);
assert.ok(
  panelSource.includes('this.keyHold.markLongPress(keyId);'),
  'BASIC/非 owner 长按仍需拦 tap',
);
assert.ok(panelSource.includes('aboutToDisappear(): void {\n    this.invalidateKeyHold();'));
assert.equal(
  (panelSource.match(/this\.handleKeyAccessibilityAction\(keyId, action\)|this\.handleKeyAccessibilityAction\('backspace:(?:letters|numpad)', action\)/g) || []).length,
  3,
  '空格与两处退格仍保留显式无障碍 click 拦截；候选另有独立的凭证校验入口',
);
assert.ok(
  panelSource.includes("this.keyContext() + ':' + this.connected"),
  'keyHoldContext 必须包含 bindingVersion/keyContext',
);
assert.ok(
  panelSource.includes('if (event.touches.length > 1) {\n        this.invalidateKeyHold();'),
  '任意多指 Down 必须统一 invalidate（split 另一键也要取消 owner）',
);
assert.ok(
  !policySource.includes('this.invalidated'),
  'policy 不再保留 global invalidated 放行分支',
);
assert.equal(
  (policySource.match(/new KeyPress\(\)/g) || []).length,
  1,
  '只允许 begin 创建真实按压，不再有 implicit press 复活分支',
);
assert.equal(
  (panelSource.match(/@Watch\('onKeyHoldContextChanged'\)/g) || []).length,
  10,
  '连接/语言/密码/布局/安全模式/键盘层 + keyHeight/keyWidth/keyboardWidth/showNumberRow 都应 invalidate 旧 hold',
);
assert.ok(!/setTimeout|setInterval/.test(policySource), 'KeyHoldGesture 不得引入计时器');
assert.ok(!/setTimeout|setInterval/.test(helperMethods), 'Panel 触摸分发不得引入计时器');
assert.ok(policySource.includes('hasBounds'), '必须区分真实 onAreaChange 几何与未知几何');
assert.ok(panelSource.includes('this.areaSize(newValue.width)'), '必须用 onAreaChange 实测宽高');
console.log('harmony-ime-key-hold: OK');

});

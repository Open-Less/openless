#!/usr/bin/env node
// Exercise the current ImeKey timers and session gates separately from the
// pure gesture policy. Panel delegates its key construction to each layout.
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
const security = {};
vm.runInNewContext(transpile(read('../../harmony/entry/src/main/ets/inputmethod/ImeSecurityPolicy.ets')), { exports: security });
const arbiter = read('../../harmony/entry/src/main/ets/components/ime/ImeTouchArbiter.ets');
const TouchType = { Down: 0, Up: 1, Move: 2, Cancel: 3 };
function event(type, id = 1, x = 20, y = 20, multi = false) {
  const point = { id, windowX: x, windowY: y };
  return { type, changedTouches: [point], stopPropagation() {},
    touches: multi ? [point, { ...point, id: 2 }] : type === TouchType.Up ? [] : [point] };
}

// Use the actual timer callbacks. No policy mock decides whether a touch commits.
function fixture(label = '空格', measured = true) {
  const effects = [];
  const timers = new Map();
  let sequence = 0;
  const session = { version: 1, bindingVersion: () => session.version };
  for (const method of ['startVoice', 'releaseVoiceHold', 'cancelVoiceHold', 'moveVoiceHold',
    'beginDeletePress', 'endDeletePress', 'backspace', 'actorMoveCursor', 'actorDeleteGesture']) {
    session[method] = (...args) => effects.push([method, ...args]);
  }
  const stateFlags = new Map([['connected', true], ['voicePhase', 'idle']]);
  const sandbox = { exports: {}, TouchType, session, stateFlags,
    imeStorage: { get: name => stateFlags.get(name), setOrCreate: (k, v) => stateFlags.set(k, v) },
    AccessibilityAction: { ACCESSIBILITY_CLICK: 1 },
    AccessibilityActionInterceptResult: { ACTION_INTERCEPT: 0, ACTION_CONTINUE: 1 },
    setTimeout(fn, delay) { timers.set(++sequence, { fn, delay }); return sequence; },
    clearTimeout(id) { timers.delete(id); } };
  const start = key.indexOf('private repeatDelete(');
  const end = key.indexOf('@Builder face()', start);
  assert.ok(start > 0 && end > start);
  const measure = key.slice(key.indexOf('private measure(area:'), key.indexOf('private regId('));
  const registry = key.match(/^const activeHoldCancels = .*$/m)[0];
  vm.runInNewContext(transpile(`${registry}\nexport class Key { ${measure} ${key.slice(start, end)} }`), sandbox);
  const makeCap = () => Object.assign(new sandbox.exports.Key(), {
    label, hold: label === '空格' ? 'voice' : '', delay: 350, deleteSteps: -1, pointer: -1,
    live: true, tapKey: () => effects.push(['tap']), cancelChoice() {}, hideModeOverlay() {},
  });
  const cap = makeCap();
  if (measured) cap.measure({ width: 80, height: 44, globalPosition: { x: 0, y: 0 } });
  const source = read('../../harmony/entry/src/main/ets/inputmethod/InputSession.ets');
  // Exercise the real synchronous admission path, stopping before microphone work.
  const voice = source.slice(source.indexOf('  beginVoiceHold('), source.indexOf('      await this.queue;', source.indexOf('  async startVoice(')));
  const gates = ['privacyRestricted', 'voiceAllowed', 'fullAccess', 'requireFullAccess'].map(name => {
    const method = source.match(new RegExp(`^  (?:private )?${name}\\([^\\n]+?(?:\\}$|\\n[\\s\\S]*?^  \\}$)`, 'm'));
    assert.ok(method, name);
    return method[0];
  }).join('\n');
  stateFlags.set('editorVerified', true);
  sandbox.ImeSecurityPolicy = security.ImeSecurityPolicy;
  sandbox.inputMethodEngine = { SecurityMode: { FULL: security.IME_SECURITY_FULL },
    getInputMethodAbility: () => ({ getSecurityMode: () => session.systemMode }) };
  vm.runInNewContext(transpile(`export class Voice { ${gates}\n${voice} } finally {} } }`), sandbox);
  Object.setPrototypeOf(session, sandbox.exports.Voice.prototype);
  Object.assign(session, { context: {}, client: {}, voiceGeneration: 0,
    systemMode: security.IME_SECURITY_FULL, securityMode: security.IME_SECURITY_FULL,
    voiceError: () => {}, startVoice(hold) {
      effects.push(['startVoice', hold]);
      return sandbox.exports.Voice.prototype.startVoice.call(this, hold);
    } });
  const state = source.slice(source.indexOf('  private deletePress:'), source.indexOf('  private reserveEdit('));
  vm.runInNewContext(transpile(`export class Press { ${state} }`), sandbox);
  const press = new sandbox.exports.Press();
  for (const method of ['beginDeletePress', 'endDeletePress', 'ownsDeletePress']) {
    session[method] = (...args) => {
      if (method !== 'ownsDeletePress') effects.push([method]);
      return press[method](...args);
    };
  }
  return { cap, makeCap, session, effects, timers, sandbox, press,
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

for (const label of ['空格', '⌫']) {
  for (const move of [true, false]) {
    test(`current: ${label}: vertical escape on ${move ? 'Move' : 'Up'} cannot become a tap`, () => {
      const { cap, effects, timers, press } = fixture(label);
      cap.touch(event(TouchType.Down));
      const stale = [...timers.values()][0].fn;
      if (move) cap.touch(event(TouchType.Move, 1, 20, -80));
      cap.touch(event(TouchType.Up, 1, 20, move ? 20 : 120));
      stale();
      assert.equal(timers.size, 0);
      assert.deepEqual(effects, label === '⌫' ? [['beginDeletePress'], ['endDeletePress']] : []);
      if (label === '⌫') assert.equal(press.deleteHeld, false);
    });
  }
}

for (const label of ['空格', '⌫']) {
  test(`current: ${label}: vertical tap boundary is inclusive in both directions`, () => {
    for (const dy of [-19, -18, 18, 19]) {
      const { cap, effects, timers } = fixture(label);
      cap.touch(event(TouchType.Down));
      cap.touch(event(TouchType.Move, 1, 20, 20 + dy));
      cap.touch(event(TouchType.Up, 1, 20, 20 + dy));
      assert.equal(timers.size, 0);
      assert.deepEqual(effects.filter(([name]) => !name.endsWith('DeletePress')),
        Math.abs(dy) === 18 ? [['tap']] : [], `dy=${dy}`);
    }
  });
  test(`current: ${label}: vertical movement after hold never converts to tap`, () => {
    const { cap, effects, timers, fire } = fixture(label);
    cap.touch(event(TouchType.Down));
    assert.equal(fire(), 350);
    cap.touch(event(TouchType.Move, 1, 20, -80));
    assert.equal(timers.size, 0);
    cap.touch(event(TouchType.Up, 1, 20, -90));
    assert.deepEqual(effects, label === '空格' ?
      [['startVoice', true], ['moveVoiceHold', -100], ['moveVoiceHold', -110], ['releaseVoiceHold']] :
      [['beginDeletePress'], ['backspace', true], ['endDeletePress']]);
  });
}

for (const label of ['空格', '⌫']) {
  test(`current: ${label}: accessible click is single-shot and gated by editor state`, () => {
    const { cap, sandbox, effects, timers } = fixture(label);
    assert.equal(cap.accessibleTap(0), 1);
    for (const [name, value] of [['connected', false], ['voicePhase', 'recording'],
      ['pendingCommit', true], ['writeInFlight', true], ['commitNeedsConfirmation', true]]) {
      const old = sandbox.stateFlags.get(name);
      sandbox.stateFlags.set(name, value);
      assert.equal(cap.accessibleTap(1), 0);
      sandbox.stateFlags.set(name, old);
    }
    assert.deepEqual(effects, []);
    assert.equal(cap.accessibleTap(1), 0);
    assert.deepEqual(effects, [['tap']]);
    assert.equal(timers.size, 0);
    cap.touch(event(TouchType.Down));
    assert.equal(cap.accessibleTap(1), 0);
    cap.touch(event(TouchType.Up));
    assert.equal(effects.filter(([name]) => name === 'tap').length, 2);
    assert.ok(key.includes('.onAccessibilityActionIntercept((action: AccessibilityAction) => this.accessibleTap(action))'));
  });
}

test('current: horizontal space and delete gestures retain ownership', () => {
  for (const label of ['空格', '⌫']) {
    const { cap, effects, timers } = fixture(label);
    cap.touch(event(TouchType.Down));
    cap.touch(event(TouchType.Move, 1, -36, 40));
    assert.equal(timers.size, 0);
    cap.touch(event(TouchType.Up, 1, -36, 40));
    assert.deepEqual(effects, label === '空格' ? [['actorMoveCursor', -4]] :
      [['beginDeletePress'], ['endDeletePress'], ['actorDeleteGesture', 2, true, false]]);
  }
});

test('current: rebind before voice Up never moves the new editor’s voice hold', () => {
  const { cap, session, effects, fire } = fixture();
  cap.touch(event(TouchType.Down));
  fire();
  session.version++;
  cap.touch(event(TouchType.Up, 1, 20, 90));
  assert.deepEqual(effects, [['startVoice', true]]);
});

for (const label of ['空格', '⌫']) {
  test(`current: ${label}: no measured size blocks hold but not short or accessible taps`, () => {
    for (const size of [null, [0, 44], [80, NaN], [Infinity, 44]]) {
      const { cap, effects, fire } = fixture(label, !!size);
      if (size) cap.measure({ width: size[0], height: size[1], globalPosition: { x: 0, y: 0 } });
      cap.touch(event(TouchType.Down));
      fire();
      cap.touch(event(TouchType.Up));
      cap.touch(event(TouchType.Down));
      cap.touch(event(TouchType.Up));
      cap.accessibleTap(1);
      assert.deepEqual(effects.filter(([name]) => !name.endsWith('DeletePress')), [['tap'], ['tap']]);
    }
  });
  test(`current: ${label}: resize cancels pending or active hold, identical size preserves it`, () => {
    for (const active of [false, true]) {
      const { cap, effects, timers, fire } = fixture(label);
      cap.touch(event(TouchType.Down));
      cap.measure({ width: 80, height: 44, globalPosition: { x: 0, y: 0 } });
      assert.equal(timers.size, 1);
      if (active) fire();
      const stale = [...timers.values()][0]?.fn;
      cap.measure({ width: active ? 80 : 90, height: active ? 55 : 44, globalPosition: { x: 0, y: 0 } });
      stale?.();
      cap.touch(event(TouchType.Up));
      assert.equal(timers.size, 0);
      assert.deepEqual(effects.filter(([name]) => !name.endsWith('DeletePress')), !active ? [] :
        label === '空格' ? [['startVoice', true], ['cancelVoiceHold']] : [['backspace', true]]);
    }
  });
}

for (const [name, value] of [['systemMode', security.IME_SECURITY_BASIC], ['securityMode', security.IME_SECURITY_UNKNOWN],
  ['password', true], ['editorVerified', false], ['pendingCommit', true], ['preedit', 'ni']]) {
  test(`current: ${name} change before voice timer denies recording without a fallback tap`, () => {
    const { cap, session, sandbox, fire, effects } = fixture();
    cap.touch(event(TouchType.Down));
    if (name.endsWith('Mode')) session[name] = value;
    else sandbox.stateFlags.set(name, value);
    fire();
    cap.touch(event(TouchType.Up));
    assert.equal(session.voiceGeneration, 0);
    assert.notEqual(sandbox.stateFlags.get('voiceHolding'), true);
    assert.deepEqual(effects.filter(([method]) => method !== 'startVoice'), []);
  });
}

for (const active of [false, true]) {
  test(`current: split peer multi-touch cancels ${active ? 'active' : 'pending'} space hold`, () => {
    const { cap, makeCap, timers, effects, fire } = fixture();
    const peer = makeCap();
    peer.measure({ width: 70, height: 44, globalPosition: { x: 120, y: 0 } });
    cap.touch(event(TouchType.Down));
    const stale = [...timers.values()][0].fn;
    if (active) fire();
    const second = event(TouchType.Down, 2, 130);
    second.touches.unshift(...event(TouchType.Down).touches);
    peer.touch(second);
    stale();
    peer.touch(event(TouchType.Up, 2, 130));
    cap.touch(event(TouchType.Up));
    assert.equal(timers.size, 0);
    assert.deepEqual(effects, active ? [['startVoice', true], ['cancelVoiceHold']] : []);
    peer.touch(event(TouchType.Down, 3, 130));
    peer.touch(event(TouchType.Up, 3, 130));
    assert.deepEqual(effects.at(-1), ['tap']);
  });
}

for (const situation of ['busy', 'replaced']) {
  for (const terminal of ['up', 'cancel', 'unmount']) {
    test(`current: ${situation} voice hold ignores stale movement and ${terminal}`, () => {
      const { cap, session, sandbox, effects, fire } = fixture();
      const otherHold = () => {
        session.voiceGeneration++;
        sandbox.stateFlags.set('voicePhase', 'recording');
        sandbox.stateFlags.set('voiceHolding', true);
      };
      if (situation === 'busy') otherHold();
      cap.touch(event(TouchType.Down));
      fire();
      if (situation === 'replaced') otherHold();
      cap.touch(event(TouchType.Move, 1, 20, -90));
      if (terminal === 'unmount') cap.aboutToDisappear();
      else cap.touch(event(terminal === 'up' ? TouchType.Up : TouchType.Cancel));
      assert.deepEqual(effects.filter(([name]) => name !== 'startVoice'), []);
    });
  }
}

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

for (const phase of ['pending', 'repeating', 'swiping']) {
  test(`current: second contact cancels ${phase} delete and permits a fresh press`, () => {
    const { cap, effects, timers, press, fire } = fixture('⌫');
    cap.touch(event(TouchType.Down));
    if (phase === 'repeating') fire();
    const stale = [...timers.values()][0].fn;
    if (phase === 'swiping') cap.touch(event(TouchType.Move, 1, -36));
    const second = event(TouchType.Down, 2);
    second.touches.unshift(...event(TouchType.Down).touches);
    cap.touch(second);
    stale();
    cap.touch(event(TouchType.Up, 2));
    cap.touch(event(TouchType.Up));
    assert.deepEqual(effects, [['beginDeletePress'],
      ...(phase === 'repeating' ? [['backspace', true]] : []), ['endDeletePress']]);
    assert.equal(timers.size, 0);
    assert.equal(press.deleteHeld, false);
    cap.touch(event(TouchType.Down, 3));
    cap.touch(event(TouchType.Up, 3));
    assert.deepEqual(effects.slice(-3), [['beginDeletePress'], ['endDeletePress'], ['tap']]);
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

test('policy: only an explicit press can dispatch; no timers or implicit revival', () => {
  assert.ok(!policySource.includes('this.invalidated'));
  assert.equal((policySource.match(/new KeyPress\(\)/g) || []).length, 1);
  assert.ok(!/setTimeout|setInterval/.test(policySource));
  assert.ok(policySource.includes('hasBounds'));
  const p = new KeyHoldGesture();
  const k = 'backspace:letters';
  assert.equal(p.tapAllowed(k), false);
  assert.equal(p.repeatAllowed(k), false);
  assert.equal(p.claimHoldVoice(k), false);
  p.setBounds(k, 50, 40);
  p.begin(k, 1, 10, 10);
  p.finishTouch(k, 1, false);
  assert.equal(p.repeatAllowed(k), false);
  assert.equal(p.tapAllowed(k), true);
  assert.equal(p.tapAllowed(k), false);
});

test('policy: unknown or invalidated geometry blocks voice and repeat', () => {
  for (const size of [0, -1, NaN, Infinity]) {
    for (const bounds of [[size, 40], [50, size], null]) {
      const p = new KeyHoldGesture();
      if (bounds) {
        p.setBounds('k', 50, 40);
        p.setBounds('k', ...bounds);
      }
      p.begin('k', 1, 10, 10);
      assert.equal(p.claimHoldVoice('k'), false);
      assert.equal(p.repeatAllowed('k'), false);
      p.markLongPress('k');
      assert.equal(p.tapAllowed('k'), false);
    }
  }
});

test('policy: second pointer cannot steal repeat and returning inside cannot revive it', () => {
  const p = new KeyHoldGesture();
  p.setBounds('k', 50, 40);
  p.begin('k', 1, 10, 10);
  p.begin('k', 2, 10, 10);
  assert.equal(p.pointerId('k'), 1);
  assert.equal(p.move('k', 2, 100, 100), false);
  assert.equal(p.repeatAllowed('k'), true);
  assert.equal(p.move('k', 1, 100, 100), true);
  assert.equal(p.move('k', 1, 10, 10), true);
  assert.equal(p.isCancelled('k'), true);
  assert.equal(p.repeatAllowed('k'), false);
  assert.equal(p.tapAllowed('k'), false);
});

for (const end of ['up', 'gesture', 'cancelGesture', 'cancelHeld', 'context', 'invalidate']) {
  test(`policy: split space owner settles once via ${end}`, () => {
    const p = new KeyHoldGesture();
    const left = 'space:left', right = 'space:right';
    p.setContext('editor1');
    for (const k of [left, right]) {
      p.setBounds(k, 50, 40);
      p.begin(k, 1, 10, 10);
    }
    assert.equal(p.claimHoldVoice(left), true);
    assert.equal(p.setContext('editor1'), false);
    assert.equal(p.claimHoldVoice(right), false);
    assert.equal(p.cancelHeld(right), 'none');
    assert.equal(p.finishTouch(left, 2, false), 'none');
    if (end === 'up') assert.equal(p.finishTouch(left, 1, false), 'release');
    else if (end === 'gesture') assert.equal(p.finishGesture(left), 'release');
    else if (end === 'context') assert.equal(p.setContext('editor2'), true);
    else if (end === 'invalidate') assert.equal(p.invalidate(), true);
    else assert.equal(p[end](left), 'cancel');
    assert.equal(p.finishTouch(left, 1, false), 'none');
    assert.equal(p.finishGesture(left), 'none');
    assert.equal(p.claimHoldVoice(left), false);
    assert.equal(p.tapAllowed(left), false);
    assert.equal(p.invalidate(), false);
  });
}

// The old PanelProbe emulated gesture callbacks from removed Panel methods.
// Check the actual builders instead, including both split and standard caps.
for (const [layout, spaces, deletes] of [['ImeQwertyKeyboard', 2, 2], ['ImeT9Keyboard', 2, 2],
  ['ImeSymbolKeyboard', 1, 2], ['ImeKey', 1, 0]]) {
  test(`wiring: ${layout} routes space and delete through ImeKey`, () => {
    const source = read(`../../harmony/entry/src/main/ets/components/ime/${layout}.ets`);
    if (layout !== 'ImeKey') assert.ok(panelSource.includes(`${layout}({`));
    const caps = source.match(/\bImeKey\(\{[^{}]*?\}\)/gs) ?? [];
    assert.equal(caps.filter(c => /hold:\s*'voice'/.test(c) && c.includes('session.space()')).length, spaces);
    assert.equal(caps.filter(c => /label:\s*'⌫'/.test(c) && c.includes('session.backspace()')).length, deletes);
    if (layout === 'ImeQwertyKeyboard') {
      assert.ok(source.includes('ImeBottomRow({'));
      for (const side of ['Left', 'Right']) {
        const start = source.indexOf(`splitBottom${side}()`);
        assert.ok(start >= 0);
        assert.match(source.slice(start, source.indexOf('\n  }', start)), /hold: 'voice',\s*tap: \(\) => session\.space\(\)/);
      }
    }
  });
}

test('wiring: measured caps use touch dispatch and the configured hold delay', () => {
  assert.match(key, /\.onAreaChange\(\(previous: Area, current: Area\) => this\.measure\(current\)\)/);
  assert.ok(key.includes('.onTouch((e: TouchEvent) => this.touch(e))'));
  assert.match(key, /@LocalStorageProp\('holdDelay'\) delay: number = 350/);
  for (const label of ['空格', '⌫']) {
    const { cap, fire, timers } = fixture(label);
    cap.delay = 475;
    cap.touch(event(TouchType.Down));
    assert.equal(fire(), 475);
    cap.aboutToDisappear();
    assert.equal(timers.size, 0);
  }
});

test('policy: outside Down cannot start a hold, repeat or tap', () => {
  const p = new KeyHoldGesture();
  p.setBounds('k', 100, 50);
  p.begin('k', 1, 150, 10);
  assert.ok(p.isCancelled('k'));
  assert.equal(p.repeatAllowed('k'), false);
  assert.equal(p.claimHoldVoice('k'), false);
  assert.equal(p.tapAllowed('k'), false);
});

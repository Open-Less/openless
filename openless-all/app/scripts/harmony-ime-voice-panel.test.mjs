import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';

// Run the actual component state machine without rendering ArkUI or opening a mic.
const source = readFileSync(new URL('../../harmony/entry/src/main/ets/components/ime/ImeVoicePanel.ets', import.meta.url), 'utf8');
const start = source.indexOf('  private timer:');
const end = source.indexOf('  build() {', start);
assert.ok(start >= 0 && end > start);
const code = ts.transpileModule(`export class Probe {\n${source.slice(start, end)}\n}`, {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText;
function fixture(phase = 'idle') {
  const calls = [], timers = [], exports = {};
  const session = {
    beginVoiceHold() { calls.push('begin'); return 7; },
    ownsVoiceHold(token) { return token === 7; },
  };
  for (const key of ['startVoice', 'cancelVoice', 'confirmVoice', 'copyVoice', 'stopVoice',
    'releaseVoiceHold', 'cancelVoiceHold', 'moveVoiceHold']) {
    session[key] = (...args) => calls.push([key, ...args]);
  }
  vm.runInNewContext(code, { exports, session,
    TouchType: { Down: 1, Move: 2, Up: 3, Cancel: 4 },
    setTimeout(fn, ms) { assert.equal(ms, 320); return timers.push(fn); },
    clearTimeout() {}, // Deliver even cancelled callbacks to check epoch guards.
  });
  const p = Object.assign(new exports.Probe(), { phase, holding: false });
  const touch = (type, id = 1, windowY = 100) => p.touch({ type, touches: [], changedTouches: [{ id, windowY }] });
  return { p, touch, calls, timers };
}

test('voice tap respects phase and never commits a copy-only result', () => {
  for (const [phase, expected] of Object.entries({
    idle: [['startVoice']], recording: [['stopVoice', 'default']], review: [['confirmVoice']],
    preview_only: [['copyVoice']], outcome_unknown: [['copyVoice']], error: [['cancelVoice'], ['startVoice']],
    starting: [], processing: [], inserting: [], unknown: [],
  })) {
    const { p, calls } = fixture(phase);
    p.tap();
    assert.deepEqual(calls, expected, phase);
  }
});

test('short tap and disappearing panel invalidate delayed microphone start', () => {
  for (const cancel of [true, false]) {
    const { p, calls, touch, timers } = fixture();
    touch(1);
    if (cancel) p.aboutToDisappear(); else touch(3);
    timers[0]();
    p.tap();
    assert.deepEqual(calls, cancel ? [] : [['startVoice']]);
  }
});

test('only the owning pointer releases the hold; synthetic tap cannot restart', () => {
  const { p, calls, touch, timers } = fixture();
  touch(1);
  timers[0]();
  touch(3, 2);
  assert.deepEqual(calls, ['begin']);
  touch(3, 1, 32);
  p.tap();
  assert.deepEqual(calls, ['begin', ['moveVoiceHold', -68], ['releaseVoiceHold']]);
});

test('multitouch cancels an active hold exactly once', () => {
  const { p, calls, touch, timers } = fixture();
  touch(1);
  timers[0]();
  p.touch({ type: 2, touches: [{ id: 1 }, { id: 2 }] });
  p.aboutToDisappear();
  p.tap();
  assert.deepEqual(calls, ['begin', ['cancelVoiceHold']]);
});

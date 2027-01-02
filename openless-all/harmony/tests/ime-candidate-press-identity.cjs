// Regression: Candidates press identity. Down must snapshot (index,text);
// Up / synthesized onClick must revalidate against the CURRENT candidate
// list (same index exists, text fully equal) or reject once and swallow the
// following click. Cancel / multi-touch / drag-off / scroll-takeover /
// resetStrip must invalidate the snapshot and leave no candidate text
// behind. Pure accessibility clicks (no touch sequence) must still work.
// Extracts the real Candidates methods (baseLabels .. chooseFromClick)
// from ImeHeaderBar.ets and runs them; no logic is re-implemented here.
// Run: NODE_PATH=... node tests/ime-candidate-press-identity.cjs
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { stripTypeScriptTypes } = require('node:module');

const root = path.resolve(__dirname, '..');
const srcPath = path.join(root, 'entry/src/main/ets/components/ime/ImeHeaderBar.ets');
const src = fs.readFileSync(srcPath, 'utf8');

function between(text, start, end) {
  const from = text.indexOf(start);
  assert.ok(from >= 0, `marker not found: ${start}`);
  const to = text.indexOf(end, from + start.length);
  assert.ok(to > from, `end marker not found after: ${start}`);
  return text.slice(from, to);
}

const methods = between(src, '  private baseLabels()', '  private fontVp()');
assert.ok(methods.includes('private touch('), 'touch must be in extracted region');
assert.ok(methods.includes('private chooseFromClick('), 'chooseFromClick must be in extracted region');
assert.ok(methods.includes('private resetStrip()'), 'resetStrip must be in extracted region');

const TouchType = { Down: 0, Move: 1, Up: 2, Cancel: 3 };

const js = stripTypeScriptTypes(`
function createRail() {
interface CandidateItem { text: string; index: number }
interface LiveRow { id: string; text: string }
function fakeScroller() {
  return {
    xOffset: 0, yOffset: 0,
    scrollTo(o: { xOffset: number; yOffset: number }) { this.xOffset = o.xOffset; this.yOffset = o.yOffset; },
    currentOffset() { return { xOffset: this.xOffset, yOffset: this.yOffset }; }
  };
}
class Rail {
  stripScroller = fakeScroller();
  scroller: any = fakeScroller();
  previousStripLabels: CandidateItem[] = [];
  previousBaseCount = 0;
  lastComposition = '';
  live = false; rows: LiveRow[] = []; words: string[] = [];
  english: string[] = []; chinese = true; expanded = false; panel = '';
  lockedPrefix = ''; lockedRows: string[] = []; singleOnly = false;
  composition = ''; loading = false;
  pressedIndex = -1; downCandidateText = ''; pressRejected = false; pressRejectedAt = 0;
  downId = -1; downX = 0; downY = 0; dragged = false; downAt = 0; chosenAt = 0;
  suppressedClickAt = 0; activeIds: number[] = []; roundCancelled = false;
  downScrollX = 0; downScrollY = 0;
  ${methods}
}
return new Rail();
}
`);

function freshRail(words) {
  const calls = [];
  const sessionStub = {
    actorCandidateLabel: (row) => row.text,
    nativeRail: () => false,
    selectCandidate: (i, text) => calls.push(['select', i, text]),
    englishCandidate: (i, text) => calls.push(['english', i, text]),
    selectActorCandidate: (row) => calls.push(['actor', row.text]),
  };
  // choose() re-reads the editor state before dispatch; a connected, idle
  // editor is the normal press case these tests exercise.
  const editor = { connected: true, actorBlocked: false, pendingCommit: false,
    commitNeedsConfirmation: false, writeInFlight: false, voiceHolding: false, voicePhase: 'idle' };
  const imeStorageStub = { get: k => editor[k], setOrCreate: () => {} };
  const r = Function('session', 'imeStorage', 'TouchType', `${js}; return createRail();`)(
    sessionStub, imeStorageStub, TouchType);
  r.words = words.slice();
  return { r, calls, editor };
}

const ev = (type, id, x = 10, y = 10) => ({ type, changedTouches: [{ id, x, y }] });

let passed = 0, failed = 0;
function check(name, fn) {
  try { fn(); passed++; console.log(`PASS ${name}`); }
  catch (e) { failed++; console.log(`FAIL ${name}: ${e.message}`); }
}
function assertCleared(r) {
  assert.equal(r.downCandidateText, '', 'pressed candidate text must not survive the press');
  assert.equal(r.pressedIndex, -1, 'pressedIndex must be cleared');
}

// 0. Structural: the snapshot field exists in the real source and is cleared
// by resetStrip (not just declared in this harness).
check('source-wires-press-identity', () => {
  assert.ok(src.includes('downCandidateText'), 'source must snapshot pressed candidate text');
  const reset = between(src, '  private resetStrip()', '  private snapshotLabels(');
  assert.ok(/\b(downCandidateText|clearPressIdentity\(\))/.test(reset), 'resetStrip must clear the press snapshot');
  const touchSrc = between(src, '  private touch(', '  // Container-level bookkeeping:');
  assert.ok(touchSrc.includes('downCandidateText'), 'touch must record/clear the press snapshot');
  assert.ok(!/console\.\w+\([^)]*downCandidateText/.test(src), 'candidate text must never be logged');
});

for (const replaced of [false, true]) {
  check(replaced ? 'live-same-label-replaced' : 'live-same-row-once', () => {
    const { r, calls, editor } = freshRail([]);
    const row = { id: '70', text: '今天天气', revision: '42' };
    r.live = true;
    r.rows = editor.actorRows = [row];
    r.touch(ev(TouchType.Down, 1), 0, row.text);
    assert.equal(r.downRow, row);
    if (replaced) r.rows = editor.actorRows = [{ ...row }];
    r.touch(ev(TouchType.Up, 1), 0, row.text);
    r.chooseFromClick(0, row.text);
    assert.deepEqual(calls, replaced ? [] : [['actor', row.text]]);
    assertCleared(r);
  });
}

// 1. Normal press: Down snapshots, Up with the same (index,text) selects.
check('normal-down-up-selects', () => {
  const { r, calls } = freshRail(['alpha', 'beta', 'gamma']);
  r.touch(ev(TouchType.Down, 1), 1, 'beta');
  assert.equal(r.pressedIndex, 1);
  assert.equal(r.downCandidateText, 'beta', 'Down must snapshot the pressed candidate text');
  r.touch(ev(TouchType.Up, 1), 1, 'beta');
  assert.deepEqual(calls, [['select', 1, 'beta']]);
  assertCleared(r);
  // Synthesized onClick right after a successful Up must not double-select
  // (existing 350ms debounce inside choose()).
  r.chooseFromClick(1, 'beta');
  assert.deepEqual(calls, [['select', 1, 'beta']], 'synthesized click after Up must not re-select');
});

// 2. Same-index text changed between Down and Up (list rebind window from
// lease331): Up closure now carries the new word at the pressed index.
// Must reject, clear identity, and swallow the following onClick once.
check('text-changed-at-same-index-rejected-and-click-swallowed', () => {
  const { r, calls } = freshRail(['alpha', 'beta', 'gamma']);
  r.touch(ev(TouchType.Down, 1), 1, 'beta');
  assert.equal(r.downCandidateText, 'beta');
  r.words = ['alpha', 'delta', 'gamma'];
  r.touch(ev(TouchType.Up, 1), 1, 'delta');
  assert.deepEqual(calls, [], 'changed candidate at pressed index must not be selected');
  assertCleared(r);
  r.chooseFromClick(1, 'delta');
  assert.deepEqual(calls, [], 'synthesized onClick after rejection must be swallowed');
});

// 2b. Up closure still carries the pressed text, but the current list at
// that index differs (snapshot no longer matches the list): reject.
check('list-text-differs-from-snapshot-rejected', () => {
  const { r, calls } = freshRail(['alpha', 'beta', 'gamma']);
  r.touch(ev(TouchType.Down, 1), 1, 'beta');
  r.words = ['alpha', 'delta', 'gamma'];
  r.touch(ev(TouchType.Up, 1), 1, 'beta');
  assert.deepEqual(calls, [], 'snapshot/list mismatch must reject');
  assertCleared(r);
  r.chooseFromClick(1, 'beta');
  assert.deepEqual(calls, []);
});

// 3. Index out of range / list cleared between Down and Up: reject + swallow.
check('out-of-range-and-cleared-list-rejected', () => {
  const { r, calls } = freshRail(['alpha', 'beta', 'gamma']);
  r.touch(ev(TouchType.Down, 1, 10, 10), 2, 'gamma');
  assert.equal(r.downCandidateText, 'gamma');
  r.words = ['alpha'];
  r.touch(ev(TouchType.Up, 1), 2, 'gamma');
  assert.deepEqual(calls, []);
  assertCleared(r);
  r.chooseFromClick(2, 'gamma');
  assert.deepEqual(calls, []);
  const empty = freshRail(['alpha', 'beta']);
  empty.r.touch(ev(TouchType.Down, 1), 1, 'beta');
  empty.r.words = [];
  empty.r.touch(ev(TouchType.Up, 1), 1, 'beta');
  assert.deepEqual(empty.calls, [], 'empty list must reject');
  assertCleared(empty.r);
});

// 4. Cancel: no selection, identity cleared, following click swallowed.
check('cancel-clears-and-selects-nothing', () => {
  const { r, calls } = freshRail(['alpha', 'beta', 'gamma']);
  r.touch(ev(TouchType.Down, 1), 1, 'beta');
  assert.equal(r.downCandidateText, 'beta');
  r.touch(ev(TouchType.Cancel, 1), 1, 'beta');
  assert.deepEqual(calls, []);
  assert.equal(r.downId, -1);
  assertCleared(r);
  r.chooseFromClick(1, 'beta');
  assert.deepEqual(calls, []);
});

// 5. Multi-touch: a second finger Down on a different chip must not
// overwrite the first press's identity; the round selects nothing and the
// identity is gone once every finger lifted.
check('multi-touch-preserves-first-identity-selects-nothing', () => {
  const { r, calls } = freshRail(['alpha', 'beta', 'gamma']);
  r.touch(ev(TouchType.Down, 1), 1, 'beta');
  assert.equal(r.downCandidateText, 'beta');
  r.touch(ev(TouchType.Down, 2), 2, 'gamma');
  assert.equal(r.roundCancelled, true, 'second finger must cancel the round');
  assert.equal(r.downCandidateText, 'beta', 'second finger must not overwrite first identity');
  assert.equal(r.pressedIndex, -1, 'second finger clears the highlight without selecting it');
  r.touch(ev(TouchType.Up, 2), 2, 'gamma');
  r.touch(ev(TouchType.Up, 1), 1, 'beta');
  assert.deepEqual(calls, [], 'multi-touch round must select nothing');
  assertCleared(r);
  r.chooseFromClick(1, 'beta');
  assert.deepEqual(calls, []);
});

// 6. Drag-off: Move beyond the tap allowance (and a far Up with no Move)
// invalidates the press; nothing is selected and no text survives.
check('drag-off-invalidates-press', () => {
  const { r, calls } = freshRail(['alpha', 'beta', 'gamma']);
  r.touch(ev(TouchType.Down, 1, 10, 10), 1, 'beta');
  assert.equal(r.downCandidateText, 'beta');
  r.touch(ev(TouchType.Move, 1, 80, 10), 1, 'beta');
  assertCleared(r);
  r.touch(ev(TouchType.Up, 1, 80, 10), 1, 'beta');
  assert.deepEqual(calls, []);
  r.chooseFromClick(1, 'beta');
  assert.deepEqual(calls, []);
  const jump = freshRail(['alpha', 'beta', 'gamma']);
  jump.r.touch(ev(TouchType.Down, 1, 10, 10), 1, 'beta');
  jump.r.touch(ev(TouchType.Up, 1, 90, 10), 1, 'beta');
  assert.deepEqual(jump.calls, [], 'far-up release must not select');
  assertCleared(jump.r);
});

// 7. resetStrip: original scroll reset retained, press identity (incl. the
// snapshot text and pending rejection) fully cleared, no stale click wins.
check('resetStrip-clears-identity-no-stale-select', () => {
  const { r, calls } = freshRail(['alpha', 'beta', 'gamma']);
  r.touch(ev(TouchType.Down, 1), 1, 'beta');
  assert.equal(r.downCandidateText, 'beta');
  r.stripScroller.scrollTo({ xOffset: 50, yOffset: 0 });
  r.resetStrip();
  assert.equal(r.stripScroller.xOffset, 0, 'resetStrip scroll behavior retained');
  assert.equal(r.downId, -1);
  assert.equal(r.pressRejected, false, 'resetStrip must clear the one-shot rejection');
  assertCleared(r);
  r.chooseFromClick(1, 'beta');
  assert.deepEqual(calls, [], 'click right after resetStrip must not select the stale candidate');
});

// 8. Scroll takeover: content moved under the held finger -> press invalid.
check('scroll-takeover-invalidates-press', () => {
  const { r, calls } = freshRail(['alpha', 'beta', 'gamma']);
  r.touch(ev(TouchType.Down, 1, 10, 10), 1, 'beta');
  assert.equal(r.downCandidateText, 'beta');
  r.stripScroller.scrollTo({ xOffset: 120, yOffset: 0 });
  r.scrollMoved();
  assertCleared(r);
  r.touch(ev(TouchType.Up, 1, 10, 10), 1, 'beta');
  assert.deepEqual(calls, []);
});

// 9. Pure accessibility click: no touch sequence at all must still select.
check('pure-accessibility-click-still-selects', () => {
  const { r, calls } = freshRail(['alpha', 'beta', 'gamma']);
  r.chooseFromClick(0, 'alpha');
  assert.deepEqual(calls, [['select', 0, 'alpha']]);
});

// 10. Recovery: after a rejected press, a fresh normal press works again
// (rejection is one-shot and does not poison later presses).
check('fresh-press-recovers-after-rejection', () => {
  const { r, calls } = freshRail(['alpha', 'beta', 'gamma']);
  r.touch(ev(TouchType.Down, 1), 1, 'beta');
  r.words = ['alpha', 'delta', 'gamma'];
  r.touch(ev(TouchType.Up, 1), 1, 'delta');
  r.chooseFromClick(1, 'delta');
  assert.deepEqual(calls, []);
  r.words = ['alpha', 'beta', 'gamma'];
  r.touch(ev(TouchType.Down, 2), 1, 'beta');
  assert.equal(r.downCandidateText, 'beta', 'fresh press records a fresh identity');
  r.touch(ev(TouchType.Up, 2), 1, 'beta');
  assert.deepEqual(calls, [['select', 1, 'beta']]);
  assertCleared(r);
});

console.log(`---\nIME candidate press identity: ${passed} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);

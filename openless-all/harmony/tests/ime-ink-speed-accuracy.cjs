// Regression: handwriting latency (adaptive settle, eager template preview)
// and template-matcher accuracy (template bbox normalisation, direction-aware
// stroke cost, grouped-stroke tolerance, punctuation small-mark gate).
// Extracts the REAL matcher source and the REAL ImeInk constants; nothing is
// re-implemented.
// Run: node tests/ime-ink-speed-accuracy.cjs
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { stripTypeScriptTypes } = require('node:module');

const root = path.resolve(__dirname, '..');
const inkSrc = fs.readFileSync(path.join(root, 'entry/src/main/ets/components/ime/ImeInk.ets'), 'utf8');
const templatesSrc = fs.readFileSync(path.join(root, 'entry/src/main/ets/inputmethod/ImeInkTemplates.ets'), 'utf8');

function between(text, start, end) {
  const from = text.indexOf(start);
  assert.ok(from >= 0, 'marker not found: ' + start);
  const to = end === undefined ? text.length : text.indexOf(end, from + start.length);
  assert.ok(to > from, 'end marker not found after: ' + start);
  return text.slice(from, to);
}

// --- real template matcher ---
const templateJs = stripTypeScriptTypes(templatesSrc.slice(templatesSrc.indexOf('const INK_TEMPLATES'))).replace(/^export /gm, '');
const templateModule = { exports: {} };
new Function('exports', templateJs + '\nexports.t = templateInkCandidates;')(templateModule.exports);
const t = templateModule.exports.t;
assert.equal(typeof t, 'function', 'templateInkCandidates must be extracted');

// --- real ImeInk latency constants ---
function numConst(name) {
  const m = inkSrc.match(new RegExp('const ' + name + ' = (\\d+)'));
  assert.ok(m, name + ' missing');
  return Number(m[1]);
}
const settleMax = numConst('INK_SETTLE_MS');
const settleBase = numConst('INK_SETTLE_BASE_MS');
const settleStep = numConst('INK_SETTLE_STEP_MS');
const eagerMs = numConst('EAGER_PREVIEW_MS');

const pt = (x, y) => ({ x, y });
const H = (y) => [pt(0.1, y), pt(0.5, y), pt(0.9, y)];
const V = (x) => [pt(x, 0.1), pt(x, 0.5), pt(x, 0.9)];
const P = () => [pt(0.55, 0.1), pt(0.4, 0.6), pt(0.1, 0.9)];
const N = () => [pt(0.5, 0.4), pt(0.7, 0.7), pt(0.9, 0.9)];
const Nr = () => [pt(0.9, 0.9), pt(0.7, 0.7), pt(0.5, 0.4)];

let passed = 0, failed = 0;
function check(name, fn) {
  try { fn(); passed++; console.log('PASS ' + name); }
  catch (e) { failed++; console.log('FAIL ' + name + ': ' + e.message); }
}

// --- latency: adaptive settle keeps the multi-stroke ceiling but is faster for simple ink ---
check('settle-ceiling-still-covers-multistroke', () => {
  assert.ok(settleMax >= 1000, 'INK_SETTLE_MS must stay >= 1000, got ' + settleMax);
  assert.ok(inkSrc.includes('setTimeout(() => {'), 'commit timer missing');
});
check('settle-window-adapts-to-stroke-count', () => {
  const settle = (n) => Math.min(settleMax, settleBase + n * settleStep);
  assert.ok(settle(1) < settleMax, 'single stroke should settle faster');
  assert.ok(settle(2) < settleMax, 'two strokes should settle faster');
  assert.equal(settle(3), settleMax, 'three-plus strokes keep the ceiling');
  assert.ok(settle(1) >= 600, 'single-stroke settle must not get jumpy: ' + settle(1));
  assert.ok(inkSrc.includes('const settle = Math.min(INK_SETTLE_MS,'), 'commit timer must use the adaptive window');
});
check('eager-preview-wired', () => {
  assert.ok(eagerMs > 0 && eagerMs < settleBase, 'eager preview must fire well before settle');
  assert.ok(inkSrc.includes('templateInkCandidates(eagerInk)'), 'eager preview must run the real matcher');
  assert.ok(inkSrc.includes('eagerToken !== this.revision'), 'eager preview must be token-guarded');
  assert.ok(inkSrc.includes('clearTimeout(this.previewTimer)'), 'eager timer must be cleaned up');
});

// --- accuracy: template bbox normalisation makes punctuation reachable ---
check('comma-exact-trace-is-top', () => {
  const rows = t([[pt(0.58, 0.22), pt(0.46, 0.42), pt(0.28, 0.66)]]);
  assert.equal(rows[0], '\uFF0C', JSON.stringify(rows));
});
check('period-exact-trace-is-top', () => {
  const rows = t([[pt(0.48, 0.38), pt(0.5, 0.5), pt(0.52, 0.62)]]);
  assert.equal(rows[0], '\u3002', JSON.stringify(rows));
});
check('full-size-vertical-stroke-not-a-period', () => {
  // A deliberate Han stroke spans roughly half the pad: the small-mark gate
  // must keep comma/period away from it.
  const rows = t([V(0.5)]);
  assert.ok(!rows.includes('\u3002') && !rows.includes('\uFF0C'), JSON.stringify(rows));
  assert.equal(rows[0], '\u4e28', JSON.stringify(rows));
});
check('punctuation-gates-still-strict', () => {
  assert.ok(!t([H(0.5)]).includes('\u3002'), 'short horizontal must not be a period');
  assert.ok(!t([H(0.5)]).includes('\uFF0C'), 'short horizontal must not be a comma');
});

// --- accuracy: direction-aware stroke cost ---
check('reversed-second-stroke-still-matches', () => {
  assert.equal(t([P(), Nr()])[0], '\u4eba', JSON.stringify(t([P(), Nr()])));
});
check('forward-second-stroke-still-matches', () => {
  assert.equal(t([P(), N()])[0], '\u4eba', JSON.stringify(t([P(), N()])));
});

// --- accuracy: grouped-stroke tolerance (connected ductus) ---
check('loop-kou-single-stroke-matches', () => {
  const rows = t([[pt(0.2, 0.2), pt(0.8, 0.2), pt(0.8, 0.8), pt(0.2, 0.8), pt(0.2, 0.2)]]);
  assert.equal(rows[0], '\u53E3', JSON.stringify(rows));
});
check('connected-shi-one-pass-matches', () => {
  const rows = t([[pt(0.1, 0.4), pt(0.9, 0.4), pt(0.5, 0.9)]]);
  assert.equal(rows[0], '\u5341', JSON.stringify(rows));
});
check('grouped-match-never-beats-exact-match', () => {
  // ！ (bar + dot): the grouped 丨 hypothesis must not outrank the exact match.
  const rows = t([[pt(0.5, 0.10), pt(0.5, 0.35), pt(0.5, 0.55)], [pt(0.5, 0.78), pt(0.5, 0.84)]]);
  assert.equal(rows[0], '\uFF01', JSON.stringify(rows));
});

// --- accuracy: new templates ---
check('new-templates-match-top', () => {
  assert.equal(t([[pt(0.45, 0.15), pt(0.45, 0.7)], [pt(0.45, 0.42), pt(0.7, 0.42)], [pt(0.15, 0.8), pt(0.85, 0.8)]])[0], '\u4E0A');
  assert.equal(t([[pt(0.15, 0.28), pt(0.85, 0.28)], [pt(0.5, 0.28), pt(0.5, 0.85)], [pt(0.58, 0.55), pt(0.66, 0.66)]])[0], '\u4E0B');
  assert.equal(t([[pt(0.2, 0.18), pt(0.8, 0.18)], [pt(0.2, 0.48), pt(0.8, 0.48)], [pt(0.5, 0.12), pt(0.5, 0.84)], [pt(0.12, 0.82), pt(0.88, 0.82)]])[0], '\u738B');
});

// --- regressions: no false glyphs ---
check('degenerate-tap-still-empty', () => {
  assert.deepEqual(t([[pt(0.5, 0.5), pt(0.5, 0.5)]]), []);
  assert.deepEqual(t([]), []);
});
check('doodle-with-wrong-stroke-count-still-empty', () => {
  const doodle = [H(0.1), H(0.2), H(0.3), V(0.1), V(0.2), V(0.3), V(0.4)];
  assert.deepEqual(t(doodle), []);
});
check('diagonal-doodle-still-empty', () => {
  assert.deepEqual(t([[pt(0.1, 0.9), pt(0.9, 0.1), pt(0.1, 0.1)]]), []);
});

console.log('');
console.log(passed + ' passed, ' + failed + ' failed');
if (failed) process.exit(1);

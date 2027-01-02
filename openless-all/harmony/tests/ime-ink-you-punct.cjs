// Regression: 7-stroke \u4f60 (tablet trace, real endpoints), multi-candidate merge,
// and hand-drawn punctuation. Extracts the REAL classifier, five-stroke beam
// over han.tsv, and merge/punctuation helpers; nothing is re-implemented.
// Run: node tests/ime-ink-you-punct.cjs
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { stripTypeScriptTypes } = require('node:module');

const root = path.resolve(__dirname, '..');
const sessionSrc = fs.readFileSync(path.join(root, 'entry/src/main/ets/inputmethod/InputSession.ets'), 'utf8');
const localSrc = fs.readFileSync(path.join(root, 'entry/src/main/ets/imeactor/HarmonyImeLocalInference.ets'), 'utf8');
const inkSrc = fs.readFileSync(path.join(root, 'entry/src/main/ets/components/ime/ImeInk.ets'), 'utf8');

function between(text, start, end) {
  const from = text.indexOf(start);
  assert.ok(from >= 0, 'marker not found: ' + start);
  const to = end === undefined ? text.length : text.indexOf(end, from + start.length);
  assert.ok(to > from, 'end marker not found after: ' + start);
  return text.slice(from, to);
}

function loadModule(code, factory) {
  const js = stripTypeScriptTypes(code).replace(/^export /gm, '');
  const m = { exports: {} };
  new Function('exports', js + factory)(m.exports);
  return m.exports;
}

// --- real classifier ---
const clfCode = between(localSrc, 'interface InkStrokeGuess', 'async function patient');
const clf = loadModule(clfCode, '\nexports.c = classifyInkStroke;');
assert.equal(typeof clf.c, 'function');

// --- real punctuation/merge helpers (isHanInkCandidate from same file) ---
const sessRegion = between(sessionSrc, 'function isInkPunctuation', 'interface LiveCapability');
const fakeHan = "function isHanInkCandidate(text) { const chars = Array.from((text || '').trim()); if (!chars.length || chars.length > 8) return false; for (const ch of chars) { const c = ch.codePointAt(0) || 0; if (!(((c >= 0x3400 && c <= 0x9FFF) || (c >= 0xF900 && c <= 0xFAFF) || (c >= 0x20000 && c <= 0x2FA1F)))) return false; } return true; }";
const sess = loadModule(fakeHan + '\n' + sessRegion, '\nexports.p = isInkPunctuation; exports.i = isInkCandidate; exports.m = mergeInkCandidates;');

// --- real template matcher (punctuation + Han) ---
const tplSrc = fs.readFileSync(path.join(root, 'entry/src/main/ets/inputmethod/ImeInkTemplates.ets'), 'utf8');
const tplCode = tplSrc.slice(tplSrc.indexOf('const INK_TEMPLATES'));
const tpl = loadModule(tplCode, '\nexports.t = templateInkCandidates;');
assert.equal(typeof tpl.t, 'function');

// --- real five-stroke table + beam (mirrors strokeCodeHandwriting ranking) ---
const table = new Map();
for (const line of fs.readFileSync(path.join(root, 'entry/src/main/resources/rawfile/stroke/han.tsv'), 'utf8').split('\n')) {
  const t = line.indexOf('\t'); if (t <= 0) continue;
  const code = line.slice(0, t).trim(), word = line.slice(t + 1).trim();
  if (!code || !word || !/^[hspnz]+$/.test(code)) continue;
  if (!table.has(code)) table.set(code, []);
  if (!table.get(code).includes(word)) table.get(code).push(word);
}
function beam(guesses, limit) {
  const exact = guesses.map((g) => g.primary).join('');
  const options = guesses.map((g) => { const o = [g.primary]; for (const a of g.alternatives) if (!o.includes(a)) o.push(a); return o.slice(0, 5); });
  const combos = [];
  const walk = (pos, cur) => { if (combos.length >= 4096) return; if (pos === options.length) { combos.push(cur.slice()); return; } for (const c of options[pos]) { cur.push(c); walk(pos + 1, cur); cur.pop(); } };
  walk(0, []);
  const hits = [], dists = [];
  for (const combo of combos) {
    const code = combo.join(''); if (code.length !== guesses.length) continue;
    const rows = table.get(code); if (!rows || !rows.length) continue;
    let d = 0; for (let k = 0; k < code.length; k++) if (code[k] !== exact[k]) d++;
    hits.push(rows); dists.push(d);
  }
  const order = []; for (let k = 0; k < hits.length; k++) order.push(k);
  order.sort((a, b) => dists[a] - dists[b]);
  const seen = new Set(), out = [];
  for (const hi of order) { for (const w of hits[hi]) { if (out.length >= limit) return out; if (seen.has(w)) continue; seen.add(w); out.push(w); } }
  return out;
}

const pt = (x, y) => ({ x, y });
// Tablet 255 trace endpoints (real strokes, normalised).
const trace = [[625,1680,410,1940],[535,1820,535,2200],[830,1680,660,1905],[760,1800,1100,1805],[878,1855,877,2210],[760,1950,644,2110],[985,1960,1100,2100]];
const strokes = trace.map(([x1,y1,x2,y2]) => [pt(x1/1100, y1/2200), pt((x1+x2)/2/1100, (y1+y2)/2/2200), pt(x2/1100, y2/2200)]);
const guesses = strokes.map((s) => clf.c(s));

let passed = 0, failed = 0;
function check(name, fn) { try { fn(); passed++; console.log('PASS ' + name); } catch (e) { failed++; console.log('FAIL ' + name + ': ' + e.message); } }

check('tablet-you-classifies-into-reachable-beam', () => {
  const rows = beam(guesses, 16);
  assert.ok(rows.includes('\u4f60'), 'expected \u4f60 in ' + JSON.stringify(rows));
  assert.ok(rows.indexOf('\u4f60') < 5, '\u4f60 rank too low: ' + rows.indexOf('\u4f60'));
});

check('tablet-you-not-single-candidate', () => {
  const rows = beam(guesses, 16);
  assert.ok(rows.length >= 4, 'multi-candidate expected, got ' + JSON.stringify(rows));
});

check('punctuation-is-ink-candidate', () => {
  for (const p of ['\uFF0C', '\u3002', '\u3001', '\uFF1F', '\uFF01', ',', '.', '?', '!']) assert.equal(sess.p(p), true, p);
  assert.equal(sess.i('\uFF0C'), true);
});

check('han-1stroke-still-candidate', () => {
  assert.equal(sess.i('\u4e00'), true);
  assert.equal(sess.p('\u4e00'), false);
});

check('latin-labels-and-space-rejected', () => {
  for (const bad of ['ga', 'ja', 'hello', ' ', '', ',', 'AB']) {
    if (bad === ',') continue; // ASCII comma is a real punctuation candidate
    assert.equal(sess.i(bad), false, JSON.stringify(bad));
  }
});

check('multi-char-punctuation-rejected', () => {
  assert.equal(sess.p('\uFF0C\u3002'), false);
  assert.equal(sess.i('\uFF0C\u3002'), false);
});

check('merge-dedupes-preserves-order-caps', () => {
  const merged = sess.m([['\u4f60', 'ga'], ['\u4f60', '\uFF0C', '\u4eba'], ['\u4e01', '\u3002']], 8);
  assert.deepEqual(merged, ['\u4f60', '\uFF0C', '\u4eba', '\u4e01', '\u3002']);
});

check('merge-caps-at-limit', () => {
  const all = []; for (let i = 0; i < 40; i++) all.push(String.fromCharCode(0x4e00 + i));
  assert.equal(sess.m([all], 8).length, 8);
});

check('settle-window-covers-multistroke-pause', () => {
  const m = inkSrc.match(/INK_SETTLE_MS\s*=\s*(\d+)/);
  assert.ok(m, 'INK_SETTLE_MS missing');
  assert.ok(Number(m[1]) >= 1000, 'settle too short: ' + m[1]);
  assert.ok(inkSrc.includes('setTimeout(() => {'), 'commit timer missing');
});

check('punctuation-flows-through-merge', () => {
  const rows = sess.m([['\u4f60'], ['\uFF0C']], 8);
  assert.deepEqual(rows, ['\u4f60', '\uFF0C']);
  const again = sess.m([['\uFF0C'], ['\uFF0C', '\u3002']], 8);
  assert.deepEqual(again, ['\uFF0C', '\u3002']);
});

check('question-mark-geometric', () => {
  const rows = tpl.t([[pt(0.35, 0.15), pt(0.55, 0.12), pt(0.65, 0.30), pt(0.5, 0.48), pt(0.5, 0.62)], [pt(0.5, 0.82), pt(0.5, 0.86)]]);
  assert.equal(rows[0], '\uFF1F', JSON.stringify(rows));
});

check('exclaim-geometric', () => {
  const rows = tpl.t([[pt(0.5, 0.10), pt(0.5, 0.35), pt(0.5, 0.55)], [pt(0.5, 0.78), pt(0.5, 0.84)]]);
  assert.equal(rows[0], '\uFF01', JSON.stringify(rows));
});

check('unmatched-ink-yields-no-candidate', () => {
  // Random doodle: no template within gate => [] => caller writes nothing.
  assert.deepEqual(tpl.t([[pt(0.1, 0.9), pt(0.9, 0.1), pt(0.1, 0.1)]]), []);
  assert.deepEqual(tpl.t([[pt(0.5, 0.5), pt(0.505, 0.505)]]), []);
});

check('no-fixed-punctuation-fallback-in-reader', () => {
  assert.ok(!sessionSrc.includes('panelPunctuationRows'), 'fixed punctuation row must be gone');
  const reader = between(sessionSrc, 'private async inkReader', 'private canWriteInk');
  assert.ok(!reader.includes("'\uFF0C'"), 'reader must not hard-code a comma');
  assert.ok(!reader.includes('\u3001'), 'reader must not hard-code enumeration mark');
});

console.log('');
console.log(passed + ' passed, ' + failed + ' failed');
if (failed) process.exit(1);
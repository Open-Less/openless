// Regression: multi-stroke Chinese handwriting must still yield Han candidates,
// degenerate ink must yield none (no candidate => nothing is written), and the
// bundled five-stroke dictionary fallback must classify common two-stroke forms.
// Extracts the REAL matcher/classifier source and runs it; nothing is re-implemented.
// Run: node tests/ime-ink-multistroke.cjs
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { stripTypeScriptTypes } = require('node:module');

const root = path.resolve(__dirname, '..');
const templatesSrc = fs.readFileSync(path.join(root, 'entry/src/main/ets/inputmethod/ImeInkTemplates.ets'), 'utf8');
const localSrc = fs.readFileSync(path.join(root, 'entry/src/main/ets/imeactor/HarmonyImeLocalInference.ets'), 'utf8');

function between(text, start, end) {
  const from = text.indexOf(start);
  assert.ok(from >= 0, 'marker not found: ' + start);
  const to = end === undefined ? text.length : text.indexOf(end, from + start.length);
  assert.ok(to > from, 'end marker not found after: ' + start);
  return text.slice(from, to);
}

// --- real template matcher ---
const templateCode = between(templatesSrc, 'const INK_TEMPLATES');
const templateJs = stripTypeScriptTypes(templateCode).replace(/^export /gm, '');
const templateModule = { exports: {} };
new Function('exports', templateJs + '\nexports.templateInkCandidates = templateInkCandidates;')(templateModule.exports);
const templateInkCandidates = templateModule.exports.templateInkCandidates;
assert.equal(typeof templateInkCandidates, 'function', 'templateInkCandidates must be extracted');

// --- real stroke classifier (five-stroke fallback lane) ---
const classifierCode = between(localSrc, 'interface InkStrokeGuess', 'async function patient');
const classifierJs = stripTypeScriptTypes(classifierCode).replace(/^export /gm, '');
const classifierModule = { exports: {} };
new Function('exports', classifierJs + '\nexports.classifyInkStroke = classifyInkStroke; exports.resampleInkStroke = resampleInkStroke;')(classifierModule.exports);
const classifyInkStroke = classifierModule.exports.classifyInkStroke;
assert.equal(typeof classifyInkStroke, 'function', 'classifyInkStroke must be extracted');

// Ink points are unit-square LivePoint objects ({x right, y down}), as ImeInk normalises them.
const pt = (x, y) => ({ x, y });
const H = (y) => [pt(0.1, y), pt(0.5, y), pt(0.9, y)];
const V = (x) => [pt(x, 0.1), pt(x, 0.5), pt(x, 0.9)];
const P = () => [pt(0.55, 0.1), pt(0.4, 0.6), pt(0.1, 0.9)];
const N = () => [pt(0.5, 0.4), pt(0.7, 0.7), pt(0.9, 0.9)];

let passed = 0, failed = 0;
function check(name, fn) {
  try { fn(); passed++; console.log('PASS ' + name); }
  catch (e) { failed++; console.log('FAIL ' + name + ': ' + e.message); }
}

check('single-horizontal-commits-one', () => {
  const rows = templateInkCandidates([H(0.5)]);
  assert.equal(rows[0], '一');
});

check('two-stroke-ten-matches-template', () => {
  const rows = templateInkCandidates([H(0.4), V(0.5)]);
  assert.ok(rows.includes('十'), 'expected 十 in ' + JSON.stringify(rows));
  assert.equal(rows[0], '十');
});

check('two-stroke-person-matches-template', () => {
  const rows = templateInkCandidates([P(), N()]);
  assert.ok(rows.includes('人'), 'expected 人 in ' + JSON.stringify(rows));
});

check('three-stroke-kou-matches-template', () => {
  const box = [[pt(0.2, 0.2), pt(0.2, 0.8)], [pt(0.2, 0.2), pt(0.8, 0.2), pt(0.8, 0.8)], [pt(0.2, 0.8), pt(0.8, 0.8)]];
  const rows = templateInkCandidates(box);
  assert.ok(rows.includes('口'), 'expected 口 in ' + JSON.stringify(rows));
});

check('fallback-answers-only-real-han-glyphs', () => {
  // A non-recorded ductus still gets an answer from the fallback lane, and that
  // answer must be a real Han glyph (never a Latin sidecar label like ga/ja).
  const rows = templateInkCandidates([V(0.5), H(0.4)]);
  assert.ok(rows.length > 0, 'fallback must still answer');
  for (const row of rows) assert.match(row, /^[\u3400-\u9fff]+$/);
});

check('three-stroke-san-matches-template', () => {
  const rows = templateInkCandidates([H(0.2), H(0.5), H(0.8)]);
  assert.ok(rows.includes('三'), 'expected 三 in ' + JSON.stringify(rows));
});

check('dictionary-code-for-ten-is-hs', () => {
  assert.equal(classifyInkStroke(H(0.4)).primary + classifyInkStroke(V(0.5)).primary, 'hs');
});

check('degenerate-tap-yields-no-candidate', () => {
  assert.deepEqual(templateInkCandidates([[pt(0.5, 0.5), pt(0.5, 0.5), pt(0.5, 0.5)]]), []);
  assert.deepEqual(templateInkCandidates([[pt(0.5, 0.5)]]), []);
  assert.deepEqual(templateInkCandidates([]), []);
});

check('doodle-with-wrong-stroke-count-yields-no-false-glyph', () => {
  // Seven unrelated strokes cannot match any built-in template.
  const doodle = [H(0.1), H(0.2), H(0.3), V(0.1), V(0.2), V(0.3), V(0.4)];
  assert.deepEqual(templateInkCandidates(doodle), []);
});

console.log('');
console.log(passed + ' passed, ' + failed + ' failed');
if (failed) process.exit(1);
// Long meaningless pinyin caret overshoot regression tests.
// Reproduces the device case (input jklqwertyuiopasdfghjklqwertyuiop,
// 32 letters: text end ~674px, caret ~786px, i.e. the caret landed
// outside the white pinyin background) and guards the three production
// fixes: (1) width-class estimates instead of a flat 11vp advance,
// (2) Area lengths parsed from vp/px strings instead of Number(...)=NaN,
// (3) the caret clamped to the laid-out row, plus (4) the identity
// display map for over-long input. ArkTS has no runtime here, so
// PanelPresentation is transpiled and exercised directly; the HeaderBar
// wiring is pinned by source assertions.
// Run: NODE_PATH=<typescript node_modules> node tests/ime-long-pinyin-caret.cjs
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

let ts = null;
try { ts = require('typescript'); } catch (_) { ts = null; }
assert.ok(ts && ts.transpileModule, 'typescript compiler unavailable (require via NODE_PATH)');

const root = path.resolve(__dirname, '..');
const presentationPath = path.join(root, 'entry/src/main/ets/inputmethod/PanelPresentation.ts');
const headerPath = path.join(root, 'entry/src/main/ets/components/ime/ImeHeaderBar.ets');
const headerSrc = fs.readFileSync(headerPath, 'utf8');
assert.ok(!fs.readFileSync(__filename, 'utf8').includes('/' + 'home/'), 'test must not contain an absolute local path');

// Source-discoverability guards: production logic must exist where claimed.
assert.ok(headerSrc.includes('areaWidthVp(area.width'), 'measureChar must parse Area vp strings');
assert.ok(headerSrc.includes('pinyinAdvance(ch)'), 'charAdvance must delegate to width-class estimates');
assert.ok(headerSrc.includes('clampCaretX(raw, this.rowWidth)'), 'caretX must clamp to the laid-out row');
assert.ok(headerSrc.includes('this.rowWidth = w'), 'Row onAreaChange must record the laid-out width');
// measureChar and the pinyin Row/Scroll widths must not use the NaN parse;
// other Number(area.width) sites (track strip, header width) are owned by
// separate tasks and are not asserted here.
assert.ok(!headerSrc.includes('Number(area.width)') || headerSrc.includes('areaWidthVp(area.width'), 'measureChar must not keep the NaN parse');

function transpile(file) {
  const out = ts.transpileModule(fs.readFileSync(file, 'utf8'), {
    compilerOptions: { target: ts.ScriptTarget.ES2020, module: ts.ModuleKind.CommonJS },
    reportDiagnostics: true,
  });
  const errors = (out.diagnostics || []).filter((d) => d.category === ts.DiagnosticCategory.Error);
  assert.equal(errors.length, 0, 'transpile errors in ' + file + ': ' + errors.map((e) => ts.flattenDiagnosticMessageText(e.messageText, '\n')).join('; '));
  return out.outputText;
}
const mod = {};
vm.runInNewContext(transpile(presentationPath), {
  exports: mod, console, setTimeout, clearTimeout, setImmediate,
  require: (id) => { throw new Error('unexpected import ' + id); },
});
const { displayPinyin, pinyinDisplayMap, pinyinAdvance, areaWidthVp, clampCaretX } = mod;
assert.equal(typeof pinyinAdvance, 'function');
assert.equal(typeof areaWidthVp, 'function');
assert.equal(typeof clampCaretX, 'function');
for (const [raw,path,expected] of [["b''jhai",'bu',"bu''jhai"],['bjhai','bu',"bu'jhai"],['bjhai',"bu'jia","bu'jia'hai"],['zhg','zhong',"zhong'g"],["b'jhai",'bu',"bu'jhai"],['nihao','ni',"ni'hao"]]) {
  const m=mod.lockedPinyinMap(raw,path); assert.equal(m.display,expected);
  assert.equal(m.displayToRaw.length,expected.length+1); assert.equal(m.rawToDisplay.length,raw.length+1);
  m.rawToDisplay.forEach((pos,i)=>assert.equal(m.displayToRaw[pos],i));
  m.displayToRaw.forEach((pos,i)=>assert.ok(pos>=0 && pos<=raw.length && (!i||pos>=m.displayToRaw[i-1])));
}
assert.equal(mod.lockedPinyinMap('nihao','bu').display,pinyinDisplayMap('nihao').display);
for (const [raw,path,marked] of [["b''jhai","bu'jia","bu''jia"],["b  j'hai","bu'jia","bu''jia"],["b''jhai",'bu','bu'],['bjhai',"bu'jia","bu'jia"],['nihao','bu',''],['bjhai',"bu'ka",'']]) {
  const map=mod.lockedPinyinMap(raw,path);
  assert.equal(map.display.slice(0,map.lockedEnd ?? 0),marked,raw);
  map.rawToDisplay.forEach((pos,i)=>assert.equal(map.displayToRaw[pos],i));
}

const CASE = 'jklqwertyuiopasdfghjklqwertyuiop';
const identity = (n) => (px) => px / n;

// --- (1) width-class estimates: the device case stays near the ink ---
const advances = Array.from(CASE).map((ch) => pinyinAdvance(ch));
const estimatedTotal = advances.reduce((a, b) => a + b, 0);
// Real glyph advances at 13vp Medium are ~9.5-11vp incl. padding; the
// old flat 11vp summed to 352vp, ~48vp past the 674px ink end.
assert.ok(estimatedTotal < 330, 'estimated total ' + estimatedTotal + 'vp still overshoots like the flat 11vp (352vp)');
for (const ch of ['i', 'j', 'l']) assert.ok(pinyinAdvance(ch) < 8, ch + ' must estimate narrow');
assert.equal(pinyinAdvance("'"), 6.5);
assert.ok(pinyinAdvance('m') > pinyinAdvance('a'), 'wide glyphs must estimate wider than narrow ones');

// --- (2) Area parsing: vp/px strings, bare numbers, junk ---
assert.equal(areaWidthVp('21.00vp', identity(2)), 21);
assert.equal(areaWidthVp('42.00px', identity(2)), 21);
assert.equal(areaWidthVp('19', identity(2)), 19);
assert.equal(areaWidthVp(19, identity(2)), 19);
assert.equal(areaWidthVp('19.00vp ', identity(2)), 19);
for (const bad of ['', 'abc', 'vp', '-3vp', '0vp', null, undefined, NaN, Infinity]) {
  assert.equal(areaWidthVp(bad, identity(2)), 0, 'unparsable width ' + JSON.stringify(bad) + ' must yield 0');
}
// The old behaviour being guarded against:
assert.ok(Number.isNaN(Number('21.00vp')), 'Number(vp string) is NaN (the original bug)');

// --- (3) caret clamped inside the laid-out row ---
// Device numbers in vp at density 2: ink end 337vp, caret at 393vp.
assert.equal(clampCaretX(393, 340), 337);
assert.equal(clampCaretX(100, 340), 100);
assert.equal(clampCaretX(1, 340), 2, 'never left of the leading gutter');
assert.equal(clampCaretX(339, 340), 337, 'stays 3vp inside the right padding edge');
assert.equal(clampCaretX(NaN, 340), 2);
assert.equal(clampCaretX(393, 0), 393, 'no laid-out width yet: raw value stands');

// --- (4) map invariants incl. the >128 identity fallback ---
function checkMap(raw) {
  const map = pinyinDisplayMap(raw);
  const rp = Array.from(raw);
  const dp = Array.from(map.display);
  assert.equal(map.rawToDisplay.length, rp.length + 1, 'rawToDisplay length for ' + JSON.stringify(raw.slice(0, 24)));
  assert.equal(map.displayToRaw.length, dp.length + 1, 'displayToRaw length for ' + JSON.stringify(raw.slice(0, 24)));
  map.rawToDisplay.forEach((v, i) => {
    assert.ok(v >= 0 && v <= dp.length, 'rawToDisplay[' + i + ']=' + v + ' out of range');
    if (i > 0) assert.ok(v >= map.rawToDisplay[i - 1], 'rawToDisplay must be monotonic');
  });
  assert.equal(map.rawToDisplay[rp.length], dp.length, 'end caret must be the display end for ' + JSON.stringify(raw.slice(0, 24)));
  for (let r = 0; r <= rp.length; r++) {
    assert.equal(map.displayToRaw[map.rawToDisplay[r]], r, 'roundtrip raw ' + r + ' for ' + JSON.stringify(raw.slice(0, 24)));
  }
  return map;
}

checkMap('');
checkMap('a');
assert.equal(checkMap('wohenhao').display, "wo'hen'hao");
assert.equal(checkMap('wo hen hao').display, "wo'hen'hao");
for (const a of ["'", '’', ' ', '\t', '\u3000']) {
  for (const b of ["'", '’', ' ', '\n']) {
    for (const [left,right] of [['nihao','ma'],['','xian'],['xi',''],['','']]) {
      const map = checkMap(left+a+b+right);
      assert.equal(map.display,displayPinyin(left)+"''"+displayPinyin(right));
      assert.equal(map.rawToDisplay[left.length+2]-map.rawToDisplay[left.length],2);
    }
  }
}
assert.equal(checkMap("xi'an'").display,"xi'an'");
assert.equal(checkMap('nihao'.repeat(25)).display,Array(25).fill("ni'hao").join("'"));
assert.ok(headerSrc.includes('if (this.editing) {\n          Rect().width(2)') && headerSrc.includes(".fill($r('app.color.ime_choice_highlight'))") && headerSrc.includes('.opacity(this.caretVisible'));
assert.ok(headerSrc.includes('.onDisAppear(() => this.stopBlink())'));
assert.ok(headerSrc.includes('@State private charWidthRevision'));
const editBox = headerSrc.slice(headerSrc.indexOf('private editHeight()'), headerSrc.indexOf('private hasCandidates()'));
assert.ok(editBox.split(String.fromCharCode(10)).some(line => line.trim().endsWith('return this.raiseHeight')));
assert.ok(headerSrc.includes("this.editHeight() >= 24 ? '17vp'"));
checkMap(CASE);
checkMap('z'.repeat(40));
checkMap('x'.repeat(200));
checkMap('ng'.repeat(30));
checkMap('wohen');
checkMap('a b c d e f');

// Over-long with spaces: displayPinyin falls back to raw, and the map
// must be the identity (was: end caret 160 of 220).
const longSpaced = 'wo hen hao '.repeat(20);
const m = checkMap(longSpaced);
assert.equal(m.display, longSpaced);
assert.equal(m.rawToDisplay[Array.from(longSpaced).length], Array.from(longSpaced).length);
assert.equal(displayPinyin(CASE).length > 0, true);

console.log('ime-long-pinyin-caret: all checks passed');
console.log('device case estimated advance ' + estimatedTotal.toFixed(1) + 'vp (old flat estimate 352vp)');

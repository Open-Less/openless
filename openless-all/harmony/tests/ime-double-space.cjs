// English double-space authorization tests.
// Loads the REAL ImeBackendExecutor (transpiled; no imports to stub) and
// exercises ImeBackendExecutor.execute() end-to-end via a fake port, plus
// the production context validator used by HarmonyImeLivePort.mutate().
// Run: NODE_PATH=... node tests/ime-double-space.cjs
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

let ts = null;
try { ts = require('typescript'); } catch (_) { ts = null; }
assert.ok(ts && ts.transpileModule, 'typescript compiler unavailable (require via NODE_PATH)');

const root = path.resolve(__dirname, '..');
const executorPath = path.join(root, 'entry/src/main/ets/imeactor/ImeBackendExecutor.ts');
const portPath = path.join(root, 'entry/src/main/ets/imeactor/HarmonyImeLivePort.ets');
const executorSrc = fs.readFileSync(executorPath, 'utf8');
const portSrc = fs.readFileSync(portPath, 'utf8');
// Source-discoverability guards: production logic must exist where claimed.
assert.ok(executorSrc.includes('export function englishDoubleSpaceContextOk('), 'production context validator missing');
assert.ok(executorSrc.includes('export function isEnglishDoubleSpaceShape('), 'production shape validator missing');
assert.ok(portSrc.includes('englishDoubleSpaceContextOk(before.state.document,end)'), 'mutate must re-validate live document');
assert.ok(portSrc.includes('write.replaceStart!==undefined?write.replaceStart:write.expected.start'), 'dailyEdit must pass replace range to mutate');
assert.ok(!fs.readFileSync(__filename, 'utf8').includes('/' + 'home/'), 'test must not contain an absolute local path');

function transpile(file) {
  const out = ts.transpileModule(fs.readFileSync(file, 'utf8'), {
    compilerOptions: { target: ts.ScriptTarget.ES2020, module: ts.ModuleKind.CommonJS },
    reportDiagnostics: true,
  });
  const errors = (out.diagnostics || []).filter((d) => d.category === ts.DiagnosticCategory.Error);
  assert.equal(errors.length, 0, 'transpile errors in ' + file + ': ' + errors.map((e) => ts.flattenDiagnosticMessageText(e.messageText, '\n')).join('; '));
  return out.outputText;
}
const modExports = {};
vm.runInNewContext(transpile(executorPath), {
  exports: modExports, console, setTimeout, clearTimeout, setImmediate,
  require: (id) => { throw new Error('unexpected import ' + id); },
});
const { ImeBackendExecutor, englishDoubleSpaceContextOk, isEnglishDoubleSpaceShape } = modExports;
assert.equal(typeof ImeBackendExecutor, 'function');
assert.equal(typeof englishDoubleSpaceContextOk, 'function');
assert.equal(typeof isEnglishDoubleSpaceShape, 'function');

const SCOPE = { session: '1', generation: '2', revision: '3' };
const TOK = { session: '1', transaction: '7', attempt: '1' };
function state(start, end) {
  return { editor: '11', documentRevision: '5', start, end, field: 'normal', composing: false, verified: true };
}
function fakePort(expected) {
  const calls = [];
  return {
    calls,
    onEditorThread: () => true,
    inspect: async () => ({ ...expected }),
    beginBatchEdit: async () => true,
    endBatchEdit: async () => true,
    commitText: async () => { calls.push('commit'); return 'applied'; },
    undoCommit: async () => { calls.push('undo'); return 'applied'; },
    dailyEdit: async (w, guard) => { calls.push({ kind: w.kind, text: w.text, replaceStart: w.replaceStart, replaceEnd: w.replaceEnd, expectedInserted: w.expectedInserted, selectionAfter: w.selectionAfter, selectionEndAfter: w.selectionEndAfter, guardOk: guard() }); return 'applied'; },
    setComposingText: async () => false,
    deleteSurroundingText: async () => false,
    recoveryReady: async () => false,
  };
}
let txSeq = 100;
function dsGrant(doc, overrides) {
  const caret = Array.from(doc).length;
  const w = {
    scope: { ...SCOPE },
    token: { ...TOK, transaction: String(++txSeq) },
    expected: state(caret, caret),
    text: '. ',
    consumeEnd: 0,
    kind: 'punctuation',
    replaceStart: caret - 1, replaceEnd: caret,
    expectedInserted: ' ',
    selectionAfter: caret + 1,
    selectionEndAfter: caret + 1,
  };
  return Object.assign(w, overrides || {});
}
let passed = 0, failed = 0;
async function check(name, grantFactory, expectApplied, expectDetail) {
  try {
    const w = grantFactory();
    const port = fakePort(w.expected);
    const ex = new ImeBackendExecutor(port, true);
    ex.bindScope({ ...SCOPE });
    const got = await ex.execute(w);
    if (expectApplied) {
      assert.equal(got, 'applied');
      assert.equal(port.calls.length, 1);
      const c = port.calls[0];
      assert.equal(c.kind, 'punctuation');
      assert.equal(c.text, '. ');
      assert.equal(c.replaceStart, w.replaceStart);
      assert.equal(c.replaceEnd, w.replaceEnd);
      assert.equal(c.expectedInserted, ' ');
      assert.equal(c.selectionAfter, w.replaceStart + 2);
      assert.equal(c.guardOk, true);
    } else {
      assert.equal(got, 'invalid_grant', 'expected invalid_grant, got ' + got);
      assert.equal(port.calls.length, 0, 'port must not be called for invalid grant');
    }
    if (expectDetail) expectDetail();
    passed++;
    console.log(`PASS ${name} -> ${got}`);
  } catch (e) {
    failed++;
    console.log(`FAIL ${name}: ${e.message}`);
  }
}
function ctx(name, doc, caret, expected) {
  try {
    const got = englishDoubleSpaceContextOk(doc, caret);
    assert.equal(got, expected);
    passed++;
    console.log(`PASS ctx:${name} -> ${got}`);
  } catch (e) {
    failed++;
    console.log(`FAIL ctx:${name}: ${e.message}`);
  }
}

(async () => {
  // --- positives via real execute(): several different words ---------------
  await check('pos-hello-space', () => dsGrant('hello '), true);
  await check('pos-quiet-space', () => dsGrant('quiet '), true);
  await check('pos-word-after-sentence', () => dsGrant('First done. Second '), true);
  await check('pos-emoji-prefix', () => dsGrant('😀 hello '), true);
  await check('pos-emoji-before-token', () => dsGrant('Review 😀launch '), true);
  await check('pos-single-letter', () => dsGrant('a '), true);
  await check('pos-no-selectionEndAfter', () => dsGrant('hello ', { selectionEndAfter: undefined }), true);
  await check('pos-caret-mid-document', () => {
    const caret = Array.from('hello world').length - 5; // after "hello " in "hello world"
    return dsGrant('hello world', { expected: state(caret, caret), replaceStart: caret - 1, replaceEnd: caret, selectionAfter: caret + 1, selectionEndAfter: caret + 1 });
  }, true);

  // --- positives via production context validator (Harmony mutate path) ----
  ctx('hello', 'hello ', 6, true);
  ctx('multiple-words', 'the quick brown fox ', 20, true);
  ctx('emoji-before-token', 'Review 😀launch ', Array.from('Review 😀launch ').length, true);
  ctx('emoji-earlier-multi-caret', '😀😀 done ', Array.from('😀😀 done ').length, true);
  ctx('accented-letter', 'café ', 5, true);
  ctx('cjk-letter-token-alpha', '中文abc ', 6, true); // stem last char alphabetic, token has no .:/@\

  // --- negatives: shape (Executor.valid) -----------------------------------
  await check('neg-chinese-period-text', () => dsGrant('hello ', { text: '。' }), false);
  await check('neg-expectedInserted-two-spaces', () => dsGrant('hello ', { expectedInserted: '  ' }), false);
  await check('neg-expectedInserted-empty', () => dsGrant('hello ', { expectedInserted: '' }), false);
  await check('neg-expectedInserted-chinese', () => dsGrant('hello ', { expectedInserted: '。' }), false);
  await check('neg-selectionAfter-wrong', () => dsGrant('hello ', { selectionAfter: 6, selectionEndAfter: 6 }), false);
  await check('neg-selectionEndAfter-mismatch', () => dsGrant('hello ', { selectionEndAfter: 8 }), false);
  await check('neg-not-collapsed', () => dsGrant('hello ', { expected: state(4, 6) }), false);
  await check('ordinary-selected-space', () => dsGrant('hello ', { expected: state(5, 6) }), true);
  await check('neg-replaceStart-not-caret-minus-1', () => dsGrant('hello ', { replaceStart: 4 }), false);
  await check('neg-replaceEnd-not-caret', () => dsGrant('hello ', { replaceEnd: 5 }), false);
  await check('neg-kind-cursor-with-text', () => dsGrant('hello ', { kind: 'cursor' }), false);
  await check('neg-text-not-period-space', () => dsGrant('hello ', { text: '.  ' }), false);
  await check('neg-consumeEnd-nonzero', () => dsGrant('hello ', { consumeEnd: 1 }), false);
  await check('neg-chinese-period-inserted', () => dsGrant('你好 ', { text: '。', expectedInserted: ' ' }), false);

  // --- negatives: context (production context validator) -------------------
  ctx('chinese-period-doc', '你好。 ', 4, false);
  ctx('non-letter-end-digit', 'abc1 ', 5, false);
  ctx('non-letter-end-period', 'hello. ', 7, false);
  ctx('no-space-before-caret', 'hello', 5, false);
  ctx('multi-space', 'hello  ', 7, false); // stem ends with space -> not alphabetic
  ctx('token-dot', 'www.example.com ', 16, false);
  ctx('token-at', 'user@example ', 13, false);
  ctx('token-colon-slash', 'https://x ', 10, false);
  ctx('token-backslash', 'a\\b ', 4, false);
  ctx('empty-stem', ' ', 1, false);
  ctx('only-spaces', '  ', 2, false);
  ctx('caret-zero', 'hello ', 0, false);
  ctx('caret-beyond-doc', 'hello ', 7, false);
  ctx('emoji-is-last-char', 'hi 😀 ', 5, false); // stem last char emoji, not alphabetic
  ctx('utf16-not-counted', '😀a ', 3, true); // code points: 😀 a space -> caret 3; UTF-16 would be 4

  // --- shape helper direct ---------------------------------------------------
  try {
    assert.equal(isEnglishDoubleSpaceShape(dsGrant('hello ')), true);
    assert.equal(isEnglishDoubleSpaceShape(dsGrant('hello ', { text: '。' })), false);
    assert.equal(isEnglishDoubleSpaceShape(dsGrant('hello ', { expectedInserted: '  ' })), false);
    assert.equal(isEnglishDoubleSpaceShape(dsGrant('hello ', { selectionAfter: 6 })), false);
    passed++;
    console.log('PASS shape-helper-direct');
  } catch (e) {
    failed++;
    console.log(`FAIL shape-helper-direct: ${e.message}`);
  }

  console.log(`\n被测生产类: ${executorPath.replace(root + path.sep, '')} :: ImeBackendExecutor.execute / englishDoubleSpaceContextOk / isEnglishDoubleSpaceShape`);
  console.log(`HarmonyPort复核点: ${portPath.replace(root + path.sep, '')} :: englishDoubleSpaceContextOk(before.state.document,end)`);
  if (failed === 0) console.log(`ALL PASS (${passed}/${passed})`);
  else console.log(`FAIL (${passed}/${passed + failed} passed)`);
  process.exit(failed === 0 ? 0 : 1);
})().catch((e) => { console.log('FAIL harness: ' + e.message); process.exit(1); });

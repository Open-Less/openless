'use strict';
/*
 * Portable Node test for the REAL Harmony IME double-space port.
 *
 * Real semantics (read from the loaded sources, not invented):
 *  - ImeBackendExecutor.isEnglishDoubleSpaceShape: kind 'punctuation', consumeEnd 0,
 *    text '. ', collapsed expected caret c (start==end, >=1), replaceStart==c-1,
 *    replaceEnd==c, expectedInserted==' ', selectionAfter==c+1.
 *  - HarmonyImeLivePort.dailyEdit -> mutate: re-reads the live editor, requires the
 *    BackendState to match exactly, selected span == ' ', and
 *    englishDoubleSpaceContextOk(document, caret): char before caret is a single
 *    ASCII space, char before that is Alphabetic, last whitespace token has no . : / @ \
 *  - All BackendState offsets are Unicode CODE-POINT counts; the Harmony InputClient
 *    itself uses UTF-16 offsets (selectByRangeSync / getForwardSync lengths). The mock
 *    below models that faithfully.
 *  - Happy path goes through HarmonyImeLivePort.execute (the real LivePort entrypoint),
 *    which delegates to the real ImeBackendExecutor.execute.
 *
 * Source location is portable: env vars OPENLESS_IMEACTOR_DIR / OPENLESS_IME_SOURCES_DIR /
 * OPENLESS_SOURCES_DIR, else an upward bounded search from this file and from cwd for a
 * directory containing BOTH HarmonyImeLivePort.ets and ImeBackendExecutor.ts.
 * No machine-specific absolute paths are baked into this file.
 */
const fs = require('fs');
const path = require('path');

let failures = 0, passes = 0;
function check(name, cond, detail) {
  if (cond) { passes++; console.log('  ok  ' + name); }
  else { failures++; console.log('FAIL  ' + name + (detail ? '  :: ' + detail : '')); }
}
function eqStr(a, b) { return Buffer.from(String(a), 'utf8').equals(Buffer.from(String(b), 'utf8')); }
const cpLen = (s) => Array.from(s).length;
const cpSlice = (s, a, b) => Array.from(s).slice(a, b).join('');
const utf16UpToCp = (s, cp) => cpSlice(s, 0, cp).length;

/* ---------------- locate real sources (portable) ---------------- */
function isFile(p) { try { return fs.statSync(p).isFile(); } catch { return false; } }
function findImeactorDir() {
  const envDirs = [process.env.OPENLESS_IMEACTOR_DIR, process.env.OPENLESS_IME_SOURCES_DIR, process.env.OPENLESS_SOURCES_DIR]
    .filter(Boolean).map((d) => path.resolve(d));
  const direct = envDirs.filter((d) => isFile(path.join(d, 'HarmonyImeLivePort.ets')));
  if (direct.length) return direct[0];
  const roots = [];
  for (const start of [__dirname, process.cwd()]) {
    let cur = path.resolve(start);
    for (let i = 0; i < 8; i++) { roots.push(cur); const parent = path.dirname(cur); if (parent === cur) break; cur = parent; }
  }
  const skip = new Set(['node_modules', 'build', '.git', '.hvigor', 'oh_modules', '.cache']);
  const found = new Map(); // dir -> Set(files)
  function walk(dir, depth) {
    if (depth > 7 || found.size > 64) return;
    let entries;
    try { entries = fs.readdirSync(dir, { withFileTypes: true }); } catch { return; }
    const here = new Set();
    for (const e of entries) {
      if (e.isFile() && (e.name === 'HarmonyImeLivePort.ets' || e.name === 'ImeBackendExecutor.ts')) here.add(e.name);
    }
    if (here.size) { found.set(dir, here); if (here.size === 2) return; }
    for (const e of entries) {
      if (!e.isDirectory() || skip.has(e.name)) continue;
      walk(path.join(dir, e.name), depth + 1);
      if ([...found.values()].some((s) => s.size === 2)) return;
    }
  }
  for (const r of roots) walk(r, 0);
  for (const [dir, files] of found) if (files.size === 2) return dir;
  const any = [...found.keys()][0];
  return any || null;
}
const IME_DIR = findImeactorDir();
if (!IME_DIR || !isFile(path.join(IME_DIR, 'HarmonyImeLivePort.ets')) || !isFile(path.join(IME_DIR, 'ImeBackendExecutor.ts'))) {
  console.error('ERROR: could not locate BOTH HarmonyImeLivePort.ets and ImeBackendExecutor.ts.');
  console.error('Searched env OPENLESS_IMEACTOR_DIR/OPENLESS_IME_SOURCES_DIR/OPENLESS_SOURCES_DIR and upward from test dir and cwd (depth<=7).');
  console.error('Set OPENLESS_IMEACTOR_DIR to the directory containing those files.');
  process.exit(2);
}
console.log('sources dir:', IME_DIR);
console.log('  HarmonyImeLivePort.ets:', path.join(IME_DIR, 'HarmonyImeLivePort.ets'));
console.log('  ImeBackendExecutor.ts :', path.join(IME_DIR, 'ImeBackendExecutor.ts'));

/* ---------------- typescript (via NODE_PATH) ---------------- */
let ts;
try { ts = require('typescript'); }
catch (e) {
  console.error('ERROR: typescript not loadable (expected via NODE_PATH). ' + e.message);
  process.exit(2);
}
console.log('typescript:', ts.version);

/* ---------------- mocks for Harmony kits ---------------- */
const inputMethodEngine = {
  PATTERN_ANY: 0, PATTERN_PASSWORD: 1, PATTERN_PASSWORD_NUMBER: 2,
  PATTERN_PASSWORD_SCREEN_LOCK: 3, PATTERN_NEW_PASSWORD: 4,
};
const systemDateTime = {
  TimeType: { STARTUP: 0, CURRENT: 1 },
  getUptime: () => Math.floor(performance.now()),
};
const KIT_MOCKS = {
  '@kit.IMEKit': { inputMethodEngine, default: { inputMethodEngine } },
  '@kit.BasicServicesKit': { systemDateTime, default: { systemDateTime } },
  '@ohos.inputmethod': { inputMethodEngine },
};

/* In-memory Harmony InputClient. Offsets are UTF-16, like the real API:
 * getTextIndexAtCursorSync, selectByRangeSync({start,end}), insertTextSync.
 * getForwardSync(n) = text before cursor (the port requires its length == cursor);
 * getBackwardSync(n) = text after cursor. */
class MockInputClient {
  constructor(text, caretUtf16) {
    this.text = text; this.selBegin = caretUtf16; this.selEnd = caretUtf16;
    this.rev = 0; this.insertCalls = []; this.selectCalls = [];
    this.bundleName = 'com.example.editor'; this.windowId = 42;
    this.inputPattern = inputMethodEngine.PATTERN_ANY;
  }
  bump() { this.rev++; }
  getEditorAttributeSync() {
    return { bundleName: this.bundleName, windowId: this.windowId, inputPattern: this.inputPattern, isTextPreviewSupported: false };
  }
  getTextIndexAtCursorSync() { return this.selEnd; }
  getForwardSync(n) { return this.text.slice(0, this.selEnd).slice(0, n); }
  getBackwardSync(n) { return this.text.slice(this.selEnd, this.selEnd + n); }
  selectByRangeSync(range) {
    this.selectCalls.push({ start: range.start, end: range.end });
    if (range.start !== this.selBegin || range.end !== this.selEnd) this.bump();
    this.selBegin = range.start; this.selEnd = range.end;
  }
  insertTextSync(t) {
    this.insertCalls.push(t);
    this.text = this.text.slice(0, this.selBegin) + t + this.text.slice(this.selEnd);
    const caret = this.selBegin + t.length;
    this.selBegin = caret; this.selEnd = caret; this.bump();
  }
  deleteForwardSync(n) {
    this.text = this.text.slice(0, this.selBegin) + this.text.slice(this.selEnd + n);
    this.selEnd = this.selBegin; this.bump();
  }
  setPreviewTextSync() {}
  finishTextPreviewSync() {}
  setExternalEdit() { return false; }
}

/* ---------------- loader: transpile real .ets/.ts in memory ---------------- */
const loadCache = new Map();
function loadRealModule(absPath) {
  if (loadCache.has(absPath)) return loadCache.get(absPath);
  const src = fs.readFileSync(absPath, 'utf8');
  const out = ts.transpileModule(src, {
    fileName: absPath,
    reportDiagnostics: true,
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022, esModuleInterop: true },
  });
  const moduleObj = { exports: {} };
  loadCache.set(absPath, moduleObj.exports);
  const localRequire = (spec) => {
    if (KIT_MOCKS[spec]) return KIT_MOCKS[spec];
    if (spec.startsWith('.')) {
      const base = path.resolve(path.dirname(absPath), spec);
      for (const cand of [base + '.ets', base + '.ts', base + '.js', base + '.cjs',
        path.join(base, 'index.ets'), path.join(base, 'index.ts')]) {
        if (isFile(cand)) return loadRealModule(cand);
      }
      // Type-only dependency not present in this tree (e.g. controller UI types): stub it.
      return {};
    }
    return {}; // unknown bare/system specifier: inert stub, never invoked as a value by these sources
  };
  const fn = new Function('module', 'exports', 'require', '__filename', '__dirname', out.outputText);
  fn(moduleObj, moduleObj.exports, localRequire, absPath, path.dirname(absPath));
  loadCache.set(absPath, moduleObj.exports);
  return moduleObj.exports;
}
const portMod = loadRealModule(path.join(IME_DIR, 'HarmonyImeLivePort.ets'));
const execMod = loadRealModule(path.join(IME_DIR, 'ImeBackendExecutor.ts'));
const { HarmonyImeLivePort } = portMod;
const { ImeBackendExecutor, englishDoubleSpaceContextOk, isEnglishDoubleSpaceShape } = execMod;
if (typeof HarmonyImeLivePort !== 'function' || typeof ImeBackendExecutor !== 'function') {
  console.error('ERROR: loaded modules do not export HarmonyImeLivePort / ImeBackendExecutor'); process.exit(2);
}

/* ---------------- harness over the REAL port/executor ---------------- */
let tokenCounter = 1000;
function makeEnv(text, caretCp, opts = {}) {
  const caret16 = utf16UpToCp(text, caretCp);
  const client = new MockInputClient(text, caret16);
  if (opts.pattern !== undefined) client.inputPattern = opts.pattern;
  const aliveRef = { v: opts.alive !== false };
  const normalRef = { v: opts.normal !== false };
  const evidence = () => ({
    editor: '7', document: client.text, begin: client.selBegin, end: client.selEnd,
    plainText: true, composingRegion: false, revision: 'r' + client.rev,
  });
  const port = new HarmonyImeLivePort(client, '7',
    () => aliveRef.v, () => normalRef.v,
    () => ({ begin: client.selBegin, end: client.selEnd }), evidence);
  return { client, port, aliveRef, normalRef };
}
function dsGrant(snapshot, caretCp, overrides = {}) {
  tokenCounter += 1;
  const g = {
    token: { session: '1', transaction: String(tokenCounter), attempt: '0' },
    scope: { session: '1', generation: '1', revision: '1' },
    kind: 'punctuation',
    expected: snapshot.state,
    replace: { start: caretCp - 1, end: caretCp },
    text: '. ', consume_end: 0, expected_inserted: ' ',
    selection_after: { start: caretCp + 1, end: caretCp + 1 },
  };
  return Object.assign(g, overrides);
}
async function runDs(env, grant, claim) {
  const beforeText = env.client.text;
  const beforeInserts = env.client.insertCalls.length;
  const receipt = await env.port.execute(grant, claim || (async () => true));
  return { receipt, beforeText, insertsDuring: env.client.insertCalls.length - beforeInserts };
}
function expectZeroMiswrite(name, env, beforeText, insertsDuring) {
  check(name + ': buffer byte-identical', eqStr(env.client.text, beforeText),
    'before=' + JSON.stringify(beforeText) + ' after=' + JSON.stringify(env.client.text));
  check(name + ': zero insertTextSync writes', insertsDuring === 0, 'inserts=' + insertsDuring);
}

(async () => {
  /* sanity of real helpers the port itself uses */
  console.log('\n-- real helper semantics --');
  check('ctxOk hello<sp>', englishDoubleSpaceContextOk('hello ', 6) === true);
  check('ctxOk digit stem rejected', englishDoubleSpaceContextOk('abc123 ', 7) === false);
  check('shape helper exists', typeof isEnglishDoubleSpaceShape === 'function');

  /* ---------- SUCCESS cases: untouched prefix/suffix preserved exactly ---------- */
  const successCases = [
    ['basic', 'hello ', 6],
    ['emoji prefix', '\u{1F44B}\u{1F3FD} hello ', cpLen('\u{1F44B}\u{1F3FD} hello ')],
    ['emoji+ZWJ suffix', 'hello \u{1F44B}\u{1F3FD}\u{1F468}\u200D\u{1F469}\u200D\u{1F467} family', 6],
    ['emoji prefix + suffix mid-text', 'say \u{1F600} \u{1F1FA}\u{1F1F8} hi there\u{1F389}', cpLen('say \u{1F600} \u{1F1FA}\u{1F1F8} hi ')],
    ['short stem', 'a ', 2],
    ['long text', 'a'.repeat(2000) + ' ' + '\u{1F600}'.repeat(100) + 'x'.repeat(500), 2001],
    ['caret mid-text', 'hello world', 6],
    ['two words', 'first second ', cpLen('first second ')],
  ];
  for (const [name, text, caret] of successCases) {
    const env = makeEnv(text, caret);
    const snap = await env.port.capture();
    check(name + ': capture', !!snap && snap.state.document === text && snap.state.selection.start === caret && snap.state.selection.end === caret);
    if (!snap) continue;
    const expected = cpSlice(text, 0, caret - 1) + '. ' + cpSlice(text, caret);
    const r = await runDs(env, dsGrant(snap, caret));
    check(name + ': outcome applied', r.receipt.outcome === 'applied', JSON.stringify(r.receipt.outcome));
    check(name + ': transformed exactly', eqStr(env.client.text, expected),
      'got=' + JSON.stringify(env.client.text.slice(0, 80)) + ' want=' + JSON.stringify(expected.slice(0, 80)));
    check(name + ': prefix preserved', eqStr(cpSlice(env.client.text, 0, caret - 1), cpSlice(text, 0, caret - 1)));
    check(name + ': suffix preserved', eqStr(cpSlice(env.client.text, caret + 1), cpSlice(text, caret)));
    check(name + ': exactly one ". " write', r.insertsDuring === 1 && env.client.insertCalls[env.client.insertCalls.length - 1] === '. ');
    check(name + ': caret at caret+1 (cp)', r.receipt.snapshot && r.receipt.snapshot.state.selection.start === caret + 1);
  }

  /* ---------- NEGATIVE cases: ZERO miswrite in every one ---------- */
  async function negCase(name, text, caret, setup) {
    const env = makeEnv(text, caret);
    const snap = await env.port.capture();
    check(name + ': capture ok', !!snap);
    const before = env.client.text;
    let grant = snap ? dsGrant(snap, caret) : null;
    let claim = async () => true;
    if (setup) { const o = await setup(env, snap, grant); if (o && o.grant) grant = o.grant; if (o && o.claim) claim = o.claim; }
    const beforeFinal = env.client.text;
    const ins0 = env.client.insertCalls.length;
    const receipt = await env.port.execute(grant, claim);
    check(name + ': not applied', receipt.outcome !== 'applied', 'outcome=' + receipt.outcome);
    expectZeroMiswrite(name, env, beforeFinal, env.client.insertCalls.length - ins0);
    void before;
    return env;
  }
  await negCase('empty doc caret0', '', 0);
  await negCase('space only', ' ', 1);
  await negCase('digit stem', 'abc123 ', 7);
  await negCase('dotted token', 'example.com ', cpLen('example.com '));
  await negCase('already double space', 'hello  ', 7);
  await negCase('no space before caret', 'hello', 5);
  await negCase('emoji stem char', 'hi\u{1F44B} ', cpLen('hi\u{1F44B} '));
  await negCase('focus lost (alive=false at execute)', 'hello ', 6, async (env) => { env.aliveRef.v = false; });
  await negCase('not normal/focus (normal=false at execute)', 'hello ', 6, async (env) => { env.normalRef.v = false; });
  await negCase('stale text before execute', 'hello ', 6, async (env) => {
    // External editor change after capture, before execute: must not be overwritten.
    env.client.text = env.client.text + 'XYZ'; env.client.selBegin = env.client.selEnd = env.client.text.length; env.client.bump();
  });
  {
    // Race case: the buffer legitimately changes inside claim (external actor).
    // Invariant: the PORT must not overwrite/undo that new text — it stays exactly
    // as the external actor left it, and the port itself issues zero writes.
    const env = makeEnv('hello ', 6);
    const snap = await env.port.capture();
    check('stale inside claim: capture ok', !!snap);
    const ins0 = env.client.insertCalls.length;
    const receipt = await env.port.execute(dsGrant(snap, 6), async () => {
      env.client.text = 'hello CHANGED '; env.client.selBegin = env.client.selEnd = env.client.text.length; env.client.bump();
      return true;
    });
    check('stale inside claim: not applied', receipt.outcome !== 'applied', 'outcome=' + receipt.outcome);
    check('stale inside claim: external new text untouched by port', eqStr(env.client.text, 'hello CHANGED '));
    check('stale inside claim: zero port writes', env.client.insertCalls.length - ins0 === 0);
  }
  await negCase('claim refuses (authz not granted)', 'hello ', 6, async () => ({ claim: async () => false }));
  await negCase('authorization revoked inside claim', 'hello ', 6, async (env) => ({
    claim: async () => { env.aliveRef.v = false; return true; },
  }));
  await negCase('selection out-of-range at execute', 'hello ', 6, async (env) => {
    env.client.selBegin = 9999; env.client.selEnd = 9999; env.client.bump();
  });
  await negCase('selectionAfter out-of-range', 'hello ', 6, async (env, snap) => ({
    grant: dsGrant(snap, 6, { selection_after: { start: 9999, end: 9999 } }),
  }));
  await negCase('replace/caret mismatch', 'hello ', 6, async (env, snap) => ({
    grant: dsGrant(snap, 6, { replace: { start: 0, end: 6 } }),
  }));

  /* capture must fail (no snapshot to grant on) with zero writes, buffer untouched */
  async function captureFail(name, make) {
    const env = make();
    const before = env.client.text;
    const snap = await env.port.capture();
    check(name + ': capture undefined', snap === undefined);
    check(name + ': buffer byte-identical', eqStr(env.client.text, before));
    check(name + ': zero writes', env.client.insertCalls.length === 0);
    return env;
  }
  await captureFail('focus lost at capture', () => makeEnv('hello ', 6, { alive: false }));
  await captureFail('not normal at capture', () => makeEnv('hello ', 6, { normal: false }));
  await captureFail('password field', () => makeEnv('hello ', 6, { pattern: inputMethodEngine.PATTERN_PASSWORD }));
  await captureFail('invalid selection out-of-range at capture', () => {
    const e = makeEnv('hello ', 6); e.client.selBegin = 9999; e.client.selEnd = 9999; e.client.bump(); return e;
  });
  await captureFail('caret splits surrogate pair (emoji)', () => {
    const e = makeEnv('a\u{1F44B}b', 3); // caret16 = 0.. slice up to 1cp + half? force split below
    e.client.selBegin = 2; e.client.selEnd = 2; e.client.bump(); return e; // between the pair's surrogates
  });
  await captureFail('selection range (non-collapsed, no evidence text)', () => {
    const e = makeEnv('hello ', 6); e.client.selBegin = 1; e.client.selEnd = 4; e.client.bump(); return e;
  });

  /* direct real ImeBackendExecutor with expired predicate: zero miswrite */
  console.log('\n-- direct ImeBackendExecutor.execute expiry --');
  {
    const env = makeEnv('hello ', 6);
    const snap = await env.port.capture();
    const exec = new ImeBackendExecutor(env.port, true);
    const scope = { session: '1', generation: '1', revision: '1' };
    exec.bindScope(scope);
    tokenCounter += 1;
    const s = snap.state;
    const res = await exec.execute({
      scope, token: { session: '1', transaction: String(tokenCounter), attempt: '0' },
      expected: { editor: s.editor, documentRevision: s.document_revision, start: s.selection.start, end: s.selection.end, field: s.field, composing: s.composing_region, verified: s.verified },
      text: '. ', consumeEnd: 0, kind: 'punctuation', replaceStart: 5, replaceEnd: 6,
      expectedInserted: ' ', selectionAfter: 7, selectionEndAfter: 7,
    }, () => true);
    check('expired executor: not_applied', res === 'not_applied', String(res));
    expectZeroMiswrite('expired executor', env, 'hello ', env.client.insertCalls.length);
  }

  console.log('\nRESULT: ' + passes + ' passed, ' + failures + ' failed');
  process.exit(failures ? 1 : 0);
})().catch((e) => { console.error('ERROR', e && e.stack || e); process.exit(1); });

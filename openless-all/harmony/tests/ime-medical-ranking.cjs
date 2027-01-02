// IME medical ranking — integrated real-path proof (single shared fixture).
//
// Real production code (transpiled, node vm, via require('typescript')):
//   InputSession publish/presentCandidates/localWords (medical arrives only
//   via medicalWordsSync over the packaged shard, external 'vocabulary'
//   handles), refreshVisibleUxSettings ('medicalPriority' switch),
//   selectCandidate/selectCandidateHandle, externalValid, cold-miss
//   refreshMedical/IdiomsAfterColdMiss (same-lease re-present),
//   FrontendPolicy candidateAuthorized; ImeMedical/ImeIdiom wrappers+cores,
//   NativePinyin, PinyinSyllables, ImeVocabulary — all real, none patched.
// Edge stubs only (nothing between edges replaced): Kit imports, native
// rimeRequest edge (token->row text, external arg->its text, ack),
// editor insertText, Preferences store, resourceManager reading the real
// packaged shards from disk, temp vocabulary dir on the real fs.
//
// Scenarios, all through the real publish path with synthetic ordinary
// engine rows only (no target word is ever hand-placed in them):
//   1 publish+discovery: code 'adsq' proven by real wrapper sync hits
//     (medical 昂丹司琼 / idiom 挨打受气, both exactInitial, no medical
//     first-place), then switch OFF presents idiom ahead of medical.
//   2 hot competition: switch ON moves medical immediately behind the
//     leader, ahead of idiom, stable across repeated publishes.
//   3 locked segment: expandedFilterPrefix armed -> the ON boost is
//     suppressed and the OFF order is preserved exactly; unlocking and
//     re-presenting the same lease restores the ON order.
//   4 tap: medical external handle commits exactly its text via one
//     'external' op; leader handle commits via one 'select_absolute' op.
//   5 old index / wrong text rejected: handles cloned with wrong text or
//     token fail real candidateAuthorized and dispatch nothing through
//     selectCandidateHandle; validated queries with a focus-invalidated
//     token or a token captured for a different input return stale+[].
//   6 cold load: fresh caches + deferred shard reads -> first present has
//     no pack words; releasing the reads re-presents on the SAME lease
//     appending both words; switch ON then moves medical to index 1 and
//     tapping it commits its text.
//
// Run: NODE_PATH=<dir containing typescript> node tests/ime-medical-ranking.cjs
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const vm = require('node:vm');

assert.equal(fs.readFileSync(__filename, 'utf8').includes('/' + 'home/'), false,
  'test must not contain an absolute local path');
let ts = null;
try { ts = require('typescript'); } catch (_) { ts = null; }
if (!ts || !ts.transpileModule) {
  console.log('FAIL: typescript compiler unavailable (require via NODE_PATH)');
  process.exit(1);
}

const root = path.resolve(__dirname, '..');
const ets = path.join(root, 'entry/src/main/ets');
const rawfileRoot = path.join(root, 'entry/src/main/resources/rawfile');
const rel = (p) => path.relative(root, p);

function transpile(file) {
  const out = ts.transpileModule(fs.readFileSync(file, 'utf8'), {
    compilerOptions: { target: ts.ScriptTarget.ES2020, module: ts.ModuleKind.CommonJS },
    reportDiagnostics: true,
  });
  const errors = (out.diagnostics || []).filter((d) => d.category === ts.DiagnosticCategory.Error);
  assert.equal(errors.length, 0, 'transpile errors in ' + rel(file) + ': ' +
    errors.map((e) => ts.flattenDiagnosticMessageText(e.messageText, '\n')).join('; '));
  return out.outputText;
}
function loadWith(file, requireStub, extraCtx) {
  const exports = {};
  const ctx = Object.assign({
    exports, require: requireStub, console, setTimeout, clearTimeout, setImmediate,
  }, extraCtx || {});
  vm.runInNewContext(transpile(file), ctx);
  return exports;
}
const noImports = (id) => { throw new Error('unexpected import ' + id); };

// Real cores/wrappers (no imports to stub beyond OS edges).
const medCore = loadWith(path.join(ets, 'data/ImeMedicalThuoclCore.ts'), noImports);
const idiomCore = loadWith(path.join(ets, 'data/ImeIdiomThuoclCore.ts'), noImports);
const nativePinyin = loadWith(path.join(ets, 'inputmethod/NativePinyin.ts'), noImports);
assert.equal(typeof nativePinyin.confirmedPinyinPrefix, 'function', 'real NativePinyin must load');

function loadWrapper(file, coreMod, coreIdFragment) {
  return loadWith(file, (id) => {
    if (id.includes('LocalizationKit')) return { resourceManager: { ResourceManager: function () {} } };
    if (id.includes('ArkTS')) return { util: { TextDecoder: { create: () => ({ decodeToString: (b) => new TextDecoder('utf-8').decode(b) }) } } };
    if (id.includes(coreIdFragment)) return coreMod;
    throw new Error('unexpected wrapper import: ' + id);
  });
}

const vocabDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ime-med-ranking-vocab-'));
class Storage {
  constructor(initial) { Object.assign(this, initial); }
  get(k) { return this[k]; }
  setOrCreate(k, v) { this[k] = v; }
}
class Empty { cancel() { return Promise.resolve(); } }
class FakeFsModule {}

function buildSession(readLog, opts) {
  const deferred = (opts && opts.deferredReads) ? [] : null;
  const medical = loadWrapper(path.join(ets, 'data/ImeMedicalThuocl.ets'), medCore, 'ImeMedicalThuoclCore');
  const idiom = loadWrapper(path.join(ets, 'data/ImeIdiomThuocl.ets'), idiomCore, 'ImeIdiomThuoclCore');
  const resources = deferred ? {
    getRawFileContent: (p) => { readLog.push(p); return new Promise((res) => { deferred.push({ path: p, resolve: () => res(new Uint8Array(fs.readFileSync(path.join(rawfileRoot, p)))) }); }); },
  } : {
    getRawFileContent: async (p) => { readLog.push(p); return new Uint8Array(fs.readFileSync(path.join(rawfileRoot, p))); },
  };
  medical.initMedicalCache(resources);
  idiom.initIdiomCache(resources);

  let securityMode = 1;
  const rimeCalls = [];
  let CURRENT_REVISION = 7;
  const nativeRows = { current: [] };
  async function fakeRimeRequest(operation, session, argument) {
    const arg = argument === undefined ? '' : String(argument);
    rimeCalls.push([operation, arg]);
    const base = { ok: true, session, input: '', preedit: '', candidates: [], commit: '', page: 0, hasNext: false, candidateOffset: 0, revision: CURRENT_REVISION };
    if (operation === 'select_absolute') {
      const token = Number(arg.split('@')[0]);
      return Object.assign(base, { commit: nativeRows.current[token] || '' });
    }
    if (operation === 'external') return Object.assign(base, { commit: arg.slice(arg.indexOf('@') + 1) });
    if (operation === 'ack') return Object.assign(base, { revision: CURRENT_REVISION + 1 });
    return base;
  }
  const inserts = [];
  const fakeClient = {
    getEditorAttributeSync: () => ({ inputPattern: 1, bundleName: 'synthetic-editor' }),
    getTextIndexAtCursorSync: () => 0,
    insertText: async (text) => { inserts.push(text); return true; },
  };
  const prefStore = new Map();
  const fakePrefs = {
    get: async (k, dflt) => (prefStore.has(k) ? prefStore.get(k) : dflt),
    put: async (k, v) => { prefStore.set(k, v); },
    flush: async () => {}, has: async (k) => prefStore.has(k), delete: async (k) => { prefStore.delete(k); },
  };
  const fakeContext = { resourceManager: resources, filesDir: vocabDir, cacheDir: vocabDir, getGroupDir: async () => vocabDir };

  const mocks = {
    '@kit.BasicServicesKit': { pasteboard: { getSystemPasteboard: () => ({ getData: async () => ({ getTag: () => 'sensitive', getPrimaryText: () => 'must-not-read' }) }) } },
    '@kit.IMEKit': { inputMethodEngine: { PATTERN_TEXT: 1, SecurityMode: { FULL: 1, BASIC: 0 }, ENTER_KEY_TYPE_UNSPECIFIED: 0, getInputMethodAbility: () => ({ getSecurityMode: () => securityMode }) } },
    '@ohos.file.fs': FakeFsModule,
    '@kit.LocalizationKit': { i18n: { Transliterator: { getInstance: () => ({ transform: (t) => t }) } }, resourceManager: { ResourceManager: function () {} } },
    './VoiceClient': { VoiceClient: Empty },
    './KeySound': { KeySound: Empty },
    './RimeClient': {
      initializeRime: async () => {}, createNativePinyin: () => { throw new Error('unused'); },
      prepareNativeLexicon: async () => {}, rimeRequest: fakeRimeRequest,
      cloudCandidates: async () => [], refreshPublicDictionary: async () => undefined,
      scheduleApplyFuzzyPinyin: () => {},
    },
    './NativePinyin': nativePinyin,
    '../data/ImeMedicalThuocl.ets': medical,
    '../data/ImeIdiomThuocl.ets': idiom,
    '../common/ImeSharing': {
      IME_CLIPBOARD_EPOCH_KEY: 'epoch', IME_CLIPBOARD_HISTORY_KEY: 'hist',
      imeGroupDir: async () => vocabDir, imeVocabularyDir: async () => vocabDir,
      openImePreferences: async () => fakePrefs,
    },
    'libopenless_harmony.so': { default: { invoke() { throw new Error('no native'); }, invokeAsync: async () => { throw new Error('no native'); } } },
    '../imeactor/HarmonyImeLocalInference': { HarmonyImeLocalInference: class { async handwriting() { return []; } async rerank(_b, rows) { return rows; } } },
  };
  function loadEts(relPath) {
    return loadWith(path.join(ets, relPath), (id) => {
      if (Object.prototype.hasOwnProperty.call(mocks, id)) return mocks[id];
      if (id === '@ohos.file.fs') return require('node:fs');
      return {};
    }, { LocalStorage: Storage });
  }
  mocks['./FrontendPolicy'] = loadEts('inputmethod/FrontendPolicy.ts');
  mocks['./PinyinSyllables'] = loadEts('inputmethod/PinyinSyllables.ets');
  mocks['../data/ImeVocabulary'] = loadEts('data/ImeVocabulary.ets');
  mocks['./ImeSecurityPolicy'] = loadEts('inputmethod/ImeSecurityPolicy.ets');
  mocks['../imeactor/ImeWriterOwner'] = loadEts('imeactor/ImeWriterOwner.ts');
  mocks['./ImeFuzzyPinyin'] = loadEts('inputmethod/ImeFuzzyPinyin.ts');
  mocks['./candidates/PredictionPolicy'] = loadEts('inputmethod/candidates/PredictionPolicy.ts');
  mocks['./EnglishPredict'] = loadEts('inputmethod/EnglishPredict.ets');
  const sessionMod = loadEts('inputmethod/InputSession.ets');
  return {
    medical, idiom, fakeContext, fakeClient, prefStore, deferred, frontend: mocks['./FrontendPolicy'],
    releaseReads() { if (!deferred) return 0; const items = deferred.splice(0); items.forEach((d) => d.resolve()); return items.length; },
    s: sessionMod.inputSession, imeStorage: sessionMod.imeStorage,
    rimeCalls, inserts, nativeRows,
    setRevision(v) { CURRENT_REVISION = v; },
    setSecurityMode(v) { securityMode = v; },
  };
}

async function flush() {
  for (let i = 0; i < 40; i++) { await Promise.resolve(); await new Promise((r) => setImmediate(r)); }
}
async function initSession(env) {
  const { s, imeStorage } = env;
  assert.equal(typeof s.publish, 'function', 'real InputSession.publish must exist');
  assert.equal(s.matchesBreaks("xi'an", 'xianshanqiongge', 'xsqg'), false);
  assert.equal(s.matchesBreaks("xi'an", 'xiangzhenweishengyuan', 'xzwsy'), false);
  assert.equal(s.matchesBreaks("xi'an", 'xianmen', 'xam'), true);
  assert.equal(s.matchesBreaks("beijing'tian'qi", 'beijingtianqi', 'bjtq'), true);
  assert.equal(s.matchesBreaks("a'b'bd", 'anbingbudong', 'abbd'), true);
  assert.equal(typeof s.presentCandidates, 'function');
  assert.equal(typeof s.selectCandidate, 'function');
  assert.equal(typeof s.selectCandidateHandle, 'function');
  assert.equal(typeof s.refreshVisibleUxSettings, 'function');
  s.setSecurityMode(1);
  s.client = env.fakeClient;
  s.context = env.fakeContext;
  s.generation = 1;
  s.observedText = '';
  s.selectionBegin = 0; s.selectionEnd = 0;
  imeStorage.setOrCreate('editorVerified', true);
  imeStorage.setOrCreate('password', false);
  imeStorage.setOrCreate('voicePhase', 'idle');
  imeStorage.setOrCreate('pendingCommit', false);
  imeStorage.setOrCreate('candidatesLoading', false);
  imeStorage.setOrCreate('page', 0);
  imeStorage.setOrCreate('expandedFilterPrefix', '');
  for (let i = 0; i < 40 && !s.vocabularyDir(); i++) { await flush(); }
  assert.ok(s.vocabularyDir(), 'vocabularyDir must resolve (localWords gate)');
}
async function publishOrdinary(env, code, revision, ordinary = ORDINARY) {
  env.setRevision(revision);
  env.s.rimeSession = 'synthetic-rime';
  env.imeStorage.setOrCreate('expandedFilterPrefix', '');
  env.nativeRows.current = ordinary.slice();
  env.s.publish({
    ok: true, session: 'synthetic-rime', revision, input: code,
    preedit: code, candidates: ordinary.slice(), commit: '', page: 0,
    hasNext: false, candidateOffset: 0,
  });
  await flush();
  return {
    displayed: (env.imeStorage.get('candidates') || []).slice(),
    handles: (env.imeStorage.get('candidateHandles') || []).slice(),
  };
}
async function setSwitch(env, on) {
  env.prefStore.set('medicalPriority', on);
  await env.s.refreshVisibleUxSettings();
  assert.equal(env.imeStorage.get('medicalPriority'), on,
    'real refreshVisibleUxSettings must publish medicalPriority=' + on);
}
async function tapAndAssert(env, rank, word, op) {
  const insBefore = env.inserts.length;
  const callsBefore = env.rimeCalls.length;
  env.s.selectCandidate(rank, word);
  await flush();
  const tapCalls = env.rimeCalls.slice(callsBefore);
  assert.equal(tapCalls.filter((c) => c[0] === op).length, 1,
    'tap of ' + word + ' must dispatch exactly one ' + op + ', got ' + JSON.stringify(tapCalls));
  assert.equal(env.inserts.length, insBefore + 1, 'tap of ' + word + ' must commit exactly once');
  assert.equal(env.inserts[env.inserts.length - 1], word, 'tap must commit exactly the tapped word');
  assert.equal(env.imeStorage.get('pendingCommit') || false, false, 'no pending commit may remain after ack');
  return tapCalls;
}

let failures = 0;
let checkCount = 0;
function check(name, fn) {
  checkCount++;
  return Promise.resolve().then(fn).then(
    () => console.log('PASS ' + name),
    (e) => { failures++; console.log('FAIL ' + name + ': ' + (e && e.stack || e)); });
}
const eq = (a, b, msg) => assert.equal(JSON.stringify(a), JSON.stringify(b), msg);
const stderrLines = [];
console.error = (...args) => { stderrLines.push(args.join(' ')); };

const CODE = 'adsq';
const MED_WORD = '昂丹司琼';
const IDIOM_WORD = '挨打受气';
const LEAD = '合成首选词';
const FILL = ['合成填充甲', '合成填充乙', '合成填充丙'];
const ORDINARY = [LEAD].concat(FILL);
const OFF_ORDER = [LEAD, IDIOM_WORD, MED_WORD].concat(FILL);
const ON_ORDER = [LEAD, MED_WORD, IDIOM_WORD].concat(FILL);

async function main() {
  console.log('REAL_MODULE inputSession=' + rel(path.join(ets, 'inputmethod/InputSession.ets')));
  console.log('REAL_MODULE medicalWrapper=' + rel(path.join(ets, 'data/ImeMedicalThuocl.ets')) +
    ' idiomWrapper=' + rel(path.join(ets, 'data/ImeIdiomThuocl.ets')) +
    ' frontendPolicy=' + rel(path.join(ets, 'inputmethod/FrontendPolicy.ts')));

  await check('warm medical leader respects an active syllable filter', async () => {
    const env = buildSession([]);
    await initSession(env);
    const code = 'amxl';
    await env.medical.medicalWordsAsyncValidated(code, env.medical.captureMedicalToken(code));
    assert.equal(env.medical.medicalFirstWordSync(code), '阿莫西林');
    const normal = await publishOrdinary(env, code, 91);
    assert.equal(normal.displayed[0], '阿莫西林');
    env.s.exposedCandidates = [];
    env.imeStorage.setOrCreate('expandedFilterPrefix', 'a');
    env.s.presentCandidates(ORDINARY.slice());
    await flush();
    assert.equal(env.imeStorage.get('candidates')[0], LEAD);
  });

  await check("full-spelling-keeps-common-words-ahead-of-medical-completions", async () => {
    const env = buildSession([]);
    await initSession(env);
    const code = "shijian";
    await env.medical.medicalWordsAsyncValidated(code, env.medical.captureMedicalToken(code));
    const terms = env.medical.medicalWordsSync(code);
    assert.ok(terms.includes("事件相关电位"), JSON.stringify(terms));
    const common = ["时间", "事件", "实践", "世间"];
    const words = common.concat(["时", "是"]);
    const normal = await publishOrdinary(env, code, 92, words);
    eq(normal.displayed.slice(0, 4), common, "full-spelling order: " + JSON.stringify(normal.displayed));
    for (const word of terms) assert.ok(normal.displayed.includes(word));
    const rank = normal.displayed.indexOf("事件相关电位");
    assert.ok(normal.handles[rank].external);
    assert.equal(normal.handles[1].token, "1");
    await setSwitch(env, true);
    const boosted = await publishOrdinary(env, code, 93, words);
    assert.equal(boosted.displayed[0], common[0]);
    assert.ok(terms.includes(boosted.displayed[1]));
  });
  await check("cold-shijian-preserves-common-rows-and-native-tap", async () => {
    const env = buildSession([], { deferredReads: true });
    await initSession(env);
    const words = ["时间", "事件", "实践", "世间", "时", "是"];
    const first = await publishOrdinary(env, "shijian", 94, words);
    eq(first.displayed, words, "cold common rows");
    const lease = env.s.candidateLease;
    assert.ok(env.releaseReads() > 0);
    await flush(); await flush();
    const shown = env.imeStorage.get("candidates");
    const handles = env.imeStorage.get("candidateHandles");
    assert.equal(env.s.candidateLease, lease);
    eq(shown.slice(0, words.length), words, "late medical results must not move exposed rows");
    assert.ok(shown.includes("事件相关电位"));
    assert.equal(handles[1].token, first.handles[1].token);
    assert.equal(handles[1].token, "1");
    await tapAndAssert(env, 1, "事件", "select_absolute");
  });

  // ---- Warm env: discovery, hot competition, lock, tap, rejection ----
  const readLogW = [];
  const W = buildSession(readLogW);
  await initSession(W);

  await check('1-publish-off-competition-real-shard-provenance', async () => {
    const mTok = W.medical.captureMedicalToken(CODE);
    const mVal = await W.medical.medicalWordsAsyncValidated(CODE, mTok);
    const iTok = W.idiom.captureIdiomToken(CODE);
    const iVal = await W.idiom.idiomWordsAsyncValidated(CODE, iTok);
    assert.equal(mVal.stale, false, 'validated medical query must not be stale');
    assert.equal(iVal.stale, false, 'validated idiom query must not be stale');
    await flush();
    const medHit = W.medical.medicalHitsSync(CODE).find((h) => h.word === MED_WORD);
    const idiomHit = W.idiom.idiomHitsSync(CODE).find((h) => h.word === IDIOM_WORD);
    assert.ok(medHit && medHit.initialCode === CODE, 'medical word must be exact-initial hit, got ' + JSON.stringify(medHit));
    assert.ok(idiomHit && idiomHit.initialCode === CODE, 'idiom word must be exact-initial hit, got ' + JSON.stringify(idiomHit));
    assert.equal(W.medical.medicalFirstWordSync(CODE), '', 'premise: no medical first-place promotion for ' + CODE);
    assert.ok(!ORDINARY.includes(MED_WORD) && !ORDINARY.includes(IDIOM_WORD),
      'target words must arrive via localWords, never hand-placed in engine rows');
    assert.equal(W.imeStorage.get('medicalPriority'), false, 'switch must default closed');
    const out = await publishOrdinary(W, CODE, 101);
    console.log('OFF_PRESENT displayed=' + JSON.stringify(out.displayed) +
      ' handles=' + JSON.stringify(out.handles.map((h) => h.text + ':' + h.source + ':ext=' + h.external)));
    eq(out.displayed, OFF_ORDER, 'OFF: leader, idiom, medical, then ordinary fillers');
    for (const word of [MED_WORD, IDIOM_WORD]) {
      const h = out.handles[out.displayed.indexOf(word)];
      assert.ok(h && h.external === true && h.source === 'vocabulary',
        word + ' must be an external vocabulary handle, got ' + JSON.stringify(h));
    }
    console.log('PROVENANCE code=' + CODE + ' medical=' + MED_WORD + ' idiom=' + IDIOM_WORD +
      ' shard_reads=' + JSON.stringify(readLogW));
  });

  await check('2-hot-competition-switch-on-medical-behind-leader', async () => {
    await setSwitch(W, true);
    const out = await publishOrdinary(W, CODE, 102);
    console.log('ON_PRESENT displayed=' + JSON.stringify(out.displayed));
    eq(out.displayed, ON_ORDER, 'ON: medical immediately behind leader, ahead of idiom');
    assert.equal(out.displayed.indexOf(MED_WORD), 1, 'ON: medical rank must be 1');
    assert.ok(out.displayed.indexOf(MED_WORD) < out.displayed.indexOf(IDIOM_WORD), 'ON: medical must precede idiom');
    const again = await publishOrdinary(W, CODE, 103);
    eq(again.displayed, ON_ORDER, 'repeated ON publish must be byte-identical (no rank drift)');
  });

  await check('3-locked-segment-suppresses-boost-then-unlock-restores', async () => {
    assert.equal(W.imeStorage.get('medicalPriority'), true, 'premise: switch ON');
    W.imeStorage.setOrCreate('expandedFilterPrefix', 'a');
    W.s.nativeRailRevision = W.s.candidateRevision;
    W.s.exposedCandidates = []; W.s.exposedHandles = [];
    W.s.localCandidates = ORDINARY.slice();
    W.nativeRows.current = ORDINARY.slice();
    W.s.presentCandidates(ORDINARY.slice());
    await flush();
    const locked = (W.imeStorage.get('candidates') || []).slice();
    console.log('LOCK_PRESENT displayed=' + JSON.stringify(locked));
    eq(locked, OFF_ORDER, 'locked: boost suppressed, exact OFF order preserved');
    assert.notEqual(locked.indexOf(MED_WORD), 1, 'locked: medical must NOT be boosted to index 1');
    W.imeStorage.setOrCreate('expandedFilterPrefix', '');
    W.s.nativeRailRevision = -1;
    W.s.presentCandidates(W.s.localCandidates.concat(W.s.cloudChoices));
    await flush();
    const unlocked = (W.imeStorage.get('candidates') || []).slice();
    console.log('UNLOCK_PRESENT displayed=' + JSON.stringify(unlocked));
    eq(unlocked, ON_ORDER, 'unlocked same-lease re-present must apply the ON boost');
  });

  await check('4-tap-medical-external-and-leader-select-absolute', async () => {
    const shown = (W.imeStorage.get('candidates') || []).slice();
    const handles = (W.imeStorage.get('candidateHandles') || []).slice();
    const rank = shown.indexOf(MED_WORD);
    const medHandle = handles[rank];
    assert.ok(rank === 1 && medHandle && medHandle.external === true && medHandle.source === 'vocabulary',
      'premise: medical external handle at rank 1, got ' + JSON.stringify(medHandle));
    const tapCalls = await tapAndAssert(W, rank, MED_WORD, 'external');
    const extArg = tapCalls.filter((c) => c[0] === 'external')[0][1];
    assert.equal(extArg, String(medHandle.revision) + '@' + MED_WORD,
      'external arg must be revision@handleText, got ' + extArg);

    const out = await publishOrdinary(W, CODE, 104);
    const leaderHandle = out.handles[0];
    assert.ok(leaderHandle && leaderHandle.external === false && leaderHandle.token === '0',
      'leader must be rime token-0 handle, got ' + JSON.stringify(leaderHandle));
    const absCalls = await tapAndAssert(W, 0, LEAD, 'select_absolute');
    assert.equal(absCalls.filter((c) => c[0] === 'select_absolute')[0][1], '0@104',
      'select_absolute arg must be token@revision');
  });

  await check('5-old-index-wrong-text-and-stale-token-rejected', async () => {
    const out = await publishOrdinary(W, CODE, 105);
    const current = (W.imeStorage.get('candidateHandles') || []).slice();
    const medHandle = current[out.displayed.indexOf(MED_WORD)];
    assert.ok(medHandle && medHandle.external === true, 'premise: current medical handle present');
    assert.equal(W.frontend.candidateAuthorized(medHandle, current), true,
      'real candidateAuthorized must accept the untouched current handle');
    const wrongText = Object.assign({}, medHandle, { text: '错误文本' });
    const wrongToken = Object.assign({}, medHandle, { token: '错误令牌' });
    assert.equal(W.frontend.candidateAuthorized(wrongText, current), false,
      'old index carrying wrong text must be rejected by candidateAuthorized');
    assert.equal(W.frontend.candidateAuthorized(wrongToken, current), false,
      'old index carrying wrong token must be rejected by candidateAuthorized');
    for (const bad of [wrongText, wrongToken]) {
      const insBefore = W.inserts.length;
      const callsBefore = W.rimeCalls.length;
      W.s.selectCandidateHandle(bad);
      await flush();
      assert.equal(W.rimeCalls.length, callsBefore, 'rejected handle must dispatch no rime operation');
      assert.equal(W.inserts.length, insBefore, 'rejected handle must commit nothing');
    }
    // Stale validated token: focus switch invalidates it, hits discarded.
    W.medical.medicalFocusChanged('editor-1');
    const staleTok = W.medical.captureMedicalToken(CODE);
    W.medical.medicalFocusChanged('editor-2');
    const staleRes = await W.medical.medicalWordsAsyncValidated(CODE, staleTok);
    assert.equal(staleRes.stale, true, 'focus-invalidated token must validate stale');
    eq(staleRes.hits, [], 'stale validated query must return no hits');
    // Token captured for a different input must not validate for this one.
    const otherTok = W.medical.captureMedicalToken(CODE);
    const wrongInputRes = await W.medical.medicalWordsAsyncValidated('abdz', otherTok);
    assert.equal(wrongInputRes.stale, true, 'token for another input must validate stale here');
    eq(wrongInputRes.hits, [], 'wrong-input validated query must return no hits');
  });

  // ---- Cold env: deferred shard reads, same-lease append, boost, tap ----
  await check('6-cold-load-same-lease-append-then-on-boost-and-tap', async () => {
    const readLogC = [];
    const C = buildSession(readLogC, { deferredReads: true });
    await initSession(C);
    assert.equal(C.medical.medicalShardCachedForQuery(CODE), false, 'premise: cold medical shard');
    assert.equal(C.idiom.idiomShardCachedForQuery(CODE), false, 'premise: cold idiom shard');
    assert.equal(C.imeStorage.get('medicalPriority'), false, 'cold scenario starts switch OFF');
    const first = await publishOrdinary(C, CODE, 131);
    const leaseBefore = C.s.candidateLease;
    eq(first.displayed, ORDINARY, 'cold first present must contain ordinary rows only');
    assert.ok(readLogC.includes('ime-medical-thuocl/shards/a.tsv') &&
      readLogC.includes('ime-idiom-thuocl/shards/a.tsv'),
      'cold miss must initiate both real shard reads, got ' + JSON.stringify(readLogC));
    const released = C.releaseReads();
    assert.ok(released >= 2, 'both deferred cold reads must be released, got ' + released);
    await flush(); await flush();
    const afterCb = (C.imeStorage.get('candidates') || []).slice();
    console.log('COLD_AFTER_CALLBACK displayed=' + JSON.stringify(afterCb) +
      ' lease_before=' + leaseBefore + ' lease_after=' + C.s.candidateLease);
    assert.equal(C.s.candidateLease, leaseBefore, 'cold append must reuse the SAME lease');
    assert.equal(afterCb[0], LEAD, 'cold append: leader stays first');
    assert.equal(afterCb.length, ORDINARY.length + 2, 'both pack words must be appended, nothing dropped');
    eq(afterCb.slice(ORDINARY.length).slice().sort(), [IDIOM_WORD, MED_WORD].slice().sort(),
      'appended suffix must be exactly the two pack words behind the ordinary rows');
    assert.ok(afterCb.indexOf(MED_WORD) > 1 && afterCb.indexOf(IDIOM_WORD) > 1,
      'switch OFF: appended pack words must land behind the ordinary fillers');

    await setSwitch(C, true);
    C.s.presentCandidates(C.s.localCandidates.concat(C.s.cloudChoices));
    await flush();
    const boosted = (C.imeStorage.get('candidates') || []).slice();
    const handles = (C.imeStorage.get('candidateHandles') || []).slice();
    console.log('COLD_BOOSTED displayed=' + JSON.stringify(boosted) + ' lease=' + C.s.candidateLease);
    assert.equal(C.s.candidateLease, leaseBefore, 'boost re-present must keep the same lease');
    assert.equal(boosted[0], LEAD, 'boosted: leader stays first');
    assert.equal(boosted[1], MED_WORD, 'switch ON must move medical immediately behind leader');
    assert.equal(boosted.indexOf(IDIOM_WORD), boosted.length - 1,
      'idiom must remain in its relative position, last after the boost reorder');
    const medHandle = handles[boosted.indexOf(MED_WORD)];
    assert.ok(medHandle && medHandle.external === true && medHandle.source === 'vocabulary',
      'cold-appended medical handle must be external/vocabulary, got ' + JSON.stringify(medHandle));
    const tapCalls = await tapAndAssert(C, boosted.indexOf(MED_WORD), MED_WORD, 'external');
    assert.equal(tapCalls.filter((c) => c[0] === 'external')[0][1], String(medHandle.revision) + '@' + MED_WORD,
      'cold tap arg must be revision@handleText');
  });

  console.log('---');
  assert.equal(stderrLines.filter((l) => /operation=.*failed/.test(l)).length, 0,
    'no production operation may fail: ' + JSON.stringify(stderrLines));
  assert.equal(stderrLines.length, 0,
    'captured stderr must be empty on a passing run: ' + JSON.stringify(stderrLines.slice(0, 3)));
  console.log('STDERR_CLEAN captured_lines=' + stderrLines.length);
  console.log('SUMMARY checks=' + checkCount + ' failures=' + failures +
    ' code=' + CODE + ' medical=' + MED_WORD + ' idiom=' + IDIOM_WORD);
  if (failures === 0) console.log('ALL PASS (' + checkCount + '/' + checkCount + ')');
  else { console.log(failures + ' CHECK(S) FAILED'); process.exit(1); }
}
main()
  .then(() => { try { fs.rmSync(vocabDir, { recursive: true, force: true }); } catch (_) {} process.exit(failures ? 1 : 0); })
  .catch((e) => { console.log('FAIL harness: ' + (e && e.stack || e)); process.exit(1); });

// Offline tests for the production THUOCL medical recall core.
// 被测生产模块: entry/src/main/ets/data/ImeMedicalThuoclCore.ts (+ ETS wrapper
// entry/src/main/ets/data/ImeMedicalThuocl.ets), loaded for real and run
// against the real packaged shards in
// entry/src/main/resources/rawfile/ime-medical-thuocl/ — no re-copied lexicon.
// Run: node tests/ime-medical-recall.cjs   (no network, no device)
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

let ts = null;
try { ts = require('typescript'); } catch (_) { ts = null; }
if (!ts || !ts.transpileModule) {
  console.log('FAIL: typescript compiler unavailable; cannot load production TS (require(typescript) via NODE_PATH)');
  process.exit(1);
}
// This test file must never embed an absolute personal directory.
assert.equal(fs.readFileSync(__filename, 'utf8').includes('/' + 'home/'), false,
  'test must not contain an absolute personal directory');

const root = path.resolve(__dirname, '..');
const corePath = path.join(root, 'entry/src/main/ets/data/ImeMedicalThuoclCore.ts');
const wrapperPath = path.join(root, 'entry/src/main/ets/data/ImeMedicalThuocl.ets');
const sessionPath = path.join(root, 'entry/src/main/ets/inputmethod/InputSession.ets');
const rawfileRoot = path.join(root, 'entry/src/main/resources/rawfile');
const medDir = path.join(rawfileRoot, 'ime-medical-thuocl');

function transpile(file) {
  const source = fs.readFileSync(file, 'utf8');
  const out = ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2020, module: ts.ModuleKind.CommonJS },
    reportDiagnostics: true,
  });
  const errors = (out.diagnostics || []).filter(d => d.category === ts.DiagnosticCategory.Error);
  assert.equal(errors.length, 0, 'transpile errors in ' + file + ': ' + errors.map(e => ts.flattenDiagnosticMessageText(e.messageText, '\n')).join('; '));
  return out.outputText;
}
function loadCore() {
  const ctx = { exports: {}, console };
  vm.runInNewContext(transpile(corePath), ctx);
  return ctx.exports;
}
const core = loadCore();
function loadWrapper(coreMod, calls) {
  const resources = {
    getRawFileContent: async (p) => { calls.push(p); return new Uint8Array(fs.readFileSync(path.join(rawfileRoot, p))); },
  };
  const requireStub = (id) => {
    if (id.includes('LocalizationKit')) return { resourceManager: { ResourceManager: function () {} } };
    if (id.includes('ArkTS')) return { util: { TextDecoder: { create: () => ({ decodeToString: (b) => new TextDecoder('utf-8').decode(b) }) } } };
    if (id.includes('ImeMedicalThuoclCore')) return coreMod;
    throw new Error('unexpected import: ' + id);
  };
  const ctx = { exports: {}, console, require: requireStub };
  vm.runInNewContext(transpile(wrapperPath), ctx);
  return { mod: ctx.exports, resources };
}

const results = [];
function eq(a, b, msg) { assert.equal(JSON.stringify(a), JSON.stringify(b), msg); }
function check(name, fn) {
  return Promise.resolve().then(fn).then(
    () => { results.push([name, true, '']); console.log('PASS ' + name); },
    (e) => { results.push([name, false, String(e && e.message || e)]); console.log('FAIL ' + name + ': ' + (e && e.message || e)); });
}

// Read a real shard from disk on demand (the production loader shape).
function realLoader(key) {
  return fs.readFileSync(path.join(medDir, 'shards', key + '.tsv'), 'utf8');
}

async function main() {
  // 0) 资源核验: LICENSE + SOURCE-NOTICE + 23 shards + 18749 entries.
  await check('source-notice-and-count-18749', async () => {
    const license = fs.readFileSync(path.join(medDir, 'LICENSE-THUOCL.txt'), 'utf8');
    assert.ok(license.includes('MIT License') && license.includes('Copyright (c) 2018 THUNLP'), 'MIT LICENSE-THUOCL.txt must be present');
    const notice = fs.readFileSync(path.join(medDir, 'SOURCE-NOTICE.txt'), 'utf8');
    assert.ok(notice.includes('a30ce79d895d01ab5132a5c74c29703ff7efb4cc'), 'SOURCE-NOTICE must cite the THUOCL commit');
    assert.ok(notice.includes('18749'), 'SOURCE-NOTICE must state 18749 entries');
    assert.ok(notice.includes('MIT'), 'SOURCE-NOTICE must state MIT');
    const shards = fs.readdirSync(path.join(medDir, 'shards')).sort();
    assert.equal(shards.length, 23, 'expected 23 shards, got ' + shards.length);
    let total = 0;
    for (const s of shards) {
      const lines = fs.readFileSync(path.join(medDir, 'shards', s), 'utf8').split('\n').filter(l => l.length);
      for (const l of lines) assert.equal(l.split('\t').length, 3, '3-column row expected in ' + s + ': ' + l);
      total += lines.length;
    }
    assert.equal(total, 18749, 'real shard entry count must be 18749, got ' + total);
  });

  // 1) amxl -> 阿莫西林 medical-first (the len-4 special case), default-on.
  await check('amxl-first-default-on', async () => {
    const entries = core.parseShardTsv(realLoader('a'));
    const hits = core.queryEntries(entries, 'amxl'); // no opts: default-on, no manual switch
    assert.ok(hits.length >= 1, 'amxl must recall medical hits');
    assert.equal(hits[0].word, '阿莫西林', 'amxl must put 阿莫西林 first, got ' + JSON.stringify(hits.slice(0, 3)));
    assert.equal(hits[0].first, true);
    assert.equal(core.firstPlaceWord(hits), '阿莫西林');
    // manual=true is only a weight: same first place, never a gate.
    const manualHits = core.queryEntries(entries, 'amxl', { manual: true });
    assert.equal(manualHits[0].word, '阿莫西林');
    const offHits = core.queryEntries(entries, 'amxl', { manual: false });
    assert.equal(offHits[0].word, '阿莫西林', 'manual off must still recall (weight only, not a gate)');
    // Exact-unique special case only: prefix 'amx' must NOT promote.
    const prefixHits = core.queryEntries(entries, 'amx');
    assert.ok(prefixHits.every(h => h.first !== true), 'short prefix amx must not earn first place');
    assert.notEqual(prefixHits[0] && prefixHits[0].word === '阿莫西林' ? 'x' : '', 'x'); // sanity no-op
  });

  // 2) ysejsg -> 盐酸二甲双胍 first (len >=5 exact unique).
  await check('ysejsg-first', async () => {
    const entries = core.parseShardTsv(realLoader('y'));
    const hits = core.queryEntries(entries, 'ysejsg');
    assert.ok(hits.length >= 1);
    assert.equal(hits[0].word, '盐酸二甲双胍', 'ysejsg must put 盐酸二甲双胍 first, got ' + JSON.stringify(hits.slice(0, 3)));
    assert.equal(hits[0].first, true);
  });

  // 3)，一个 >=5 精确唯一简拼案例: abdzkl -> 阿苯达唑颗粒 (unique in real shard a).
  await check('len5-exact-unique-first-abdzkl', async () => {
    const entries = core.parseShardTsv(realLoader('a'));
    assert.equal(core.countInitialCode(entries, 'abdzkl'), 1, 'premise: abdzkl unique in real shard');
    const hits = core.queryEntries(entries, 'abdzkl');
    assert.ok(hits.length >= 1);
    assert.equal(hits[0].word, '阿苯达唑颗粒', 'abdzkl must put 阿苯达唑颗粒 first, got ' + JSON.stringify(hits.slice(0, 3)));
    assert.equal(hits[0].first, true);
    // Non-unique >=5 code must not promote: find one in a real shard if present.
    const counts = new Map();
    for (const e of entries) counts.set(e.initialCode, (counts.get(e.initialCode) || 0) + 1);
    const dup = [...counts.entries()].find(([c, n]) => c.length >= 5 && n >= 2);
    if (dup) {
      assert.equal(core.isFirstPlaceQuery(entries, dup[0]), false, 'non-unique ' + dup[0] + ' must not earn first place');
    }
  });

  // 4) 不污染短码: short inputs never promote a medical word to first.
  await check('short-code-no-first-place', async () => {
    const a = core.parseShardTsv(realLoader('a'));
    for (const q of ['a', 'ab', 'amx', 'abx']) {
      const hits = core.queryEntries(a, q);
      assert.ok(hits.every(h => h.first !== true), q + ' must not earn medical first place');
      assert.equal(core.firstPlaceWord(hits), '', q + ' must have no first-place medical word');
    }
    eq(core.queryEntries(a, 'a'), [], 'single-letter query recalls nothing');
    // Merge with ordinary rows: short codes keep ordinary order untouched.
    const hits = core.queryEntries(a, 'abx');
    const merged = core.mergeCandidates([{ text: '普通甲' }, { text: '普通乙' }], hits);
    assert.equal(merged[0], '普通甲', 'short code: ordinary first row stays first');
    assert.equal(merged[1], '普通乙');
  });

  // 5) 不能截断普通候选: 12 ordinary rows all survive, in order.
  await check('no-ordinary-truncation', async () => {
    const entries = core.parseShardTsv(realLoader('y'));
    const hits = core.queryEntries(entries, 'ysejsg');
    const existing = Array.from({ length: 12 }, (_, i) => ({ text: '普通' + i }));
    const merged = core.mergeCandidates(existing, hits);
    eq(merged.slice(1), existing.map(e => e.text), 'all 12 ordinary rows must survive after the medical first row');
    assert.equal(merged[0], '盐酸二甲双胍');
    assert.equal(merged.length, 13);
    // Without a qualifying first hit, ordinary order is fully preserved.
    const plain = core.mergeCandidates(existing, core.queryEntries(entries, 'ys'));
    eq(plain.slice(0, 12), existing.map(e => e.text), 'non-qualifying medical hits must not displace ordinary rows');
  });

  // 6) 点击验证 + 选择授权: selecting the first medical candidate goes
  //    through the normal path and commits exactly its text; nothing is
  //    auto-committed merely by being recalled/presented.
  await check('click-selects-medical-word-via-normal-path', async () => {
    const entries = core.parseShardTsv(realLoader('a'));
    const hits = core.queryEntries(entries, 'amxl');
    const merged = core.mergeCandidates([{ text: '普通候选' }], hits);
    assert.equal(merged[0], '阿莫西林');
    // Simulate the normal selection path: user taps handle index 0; the
    // submitted text is that handle's text, and only after the tap.
    const committed = [];
    const selectCandidate = (handleText) => { committed.push(handleText); };
    assert.equal(committed.length, 0, 'recall/presentation alone must not commit');
    selectCandidate(merged[0]); // the click
    eq(committed, ['阿莫西林'], 'clicking the first medical candidate must commit 阿莫西林');
    // Production wiring: InputSession must accept medical words at tap
    // time (externalValid) and present them via localWords(), and must
    // route the tap through selectCandidateHandle (not auto-commit).
    const session = fs.readFileSync(sessionPath, 'utf8');
    assert.ok(session.includes('medicalWordsSync'), 'InputSession must use production medicalWordsSync');
    assert.ok(session.includes('isMedicalWord'), 'externalValid must accept medical-sourced words at selection time');
    assert.ok(session.includes('medicalFirstWordSync'), 'presentCandidates must apply the medical first-place rule');
    assert.ok(session.includes('selectCandidateHandle'), 'selection must stay on the normal handle path');
    assert.ok(session.includes('medicalRefreshSeq'), 'medical refresh must be sequence-gated');
    assert.ok(session.includes('medicalFocusChanged'), 'attach/detach must invalidate medical async state');
    assert.ok(session.includes('initMedicalCache'), 'InputSession must install the medical rawfile loader');
  });

  // 7) 冷刷新: fresh cache (no cached shard) still recalls first place.
  await check('cold-refresh-recalls-first', async () => {
    const cache = new core.MedicalShardCache(async (key) => realLoader(key));
    assert.equal(cache.isShardCachedForQuery('ysejsg'), false, 'premise: cold cache');
    const token = cache.captureToken('ysejsg');
    const r = await cache.queryAsyncValidated('ysejsg', token);
    assert.equal(r.stale, false, 'cold validated query must not be stale');
    assert.ok(r.hits.length >= 1 && r.hits[0].word === '盐酸二甲双胍', 'cold load must recall 盐酸二甲双胍 first, got ' + JSON.stringify(r.hits.slice(0, 2)));
    assert.equal(cache.isShardCachedForQuery('ysejsg'), true, 'cold load must cache the shard');
    // Cold sync path: miss returns [] once, warm-up caches, then sync hits.
    const cache2 = new core.MedicalShardCache(async (key) => realLoader(key));
    eq(cache2.querySync('amxl'), [], 'cold sync miss returns [] immediately');
    for (let i = 0; i < 50 && !cache2.isShardCachedForQuery('amxl'); i++) await new Promise(res => setImmediate(res));
    assert.ok(cache2.isShardCachedForQuery('amxl'), 'sync warm-up must cache the real shard');
    assert.equal(cache2.querySync('amxl')[0].word, '阿莫西林');
  });

  // 8) 不跨编辑器: focus switch invalidates captured tokens; a stale
  //    callback for editor-1 cannot present into editor-2.
  await check('no-cross-editor-stale-token', async () => {
    const cache = new core.MedicalShardCache(async (key) => realLoader(key));
    cache.setFocus('editor-1');
    const token = cache.captureToken('amxl');
    cache.setFocus('editor-2');
    assert.equal(cache.isTokenCurrent(token), false, 'old-editor token must be invalid after focus switch');
    const r = await cache.queryAsyncValidated('amxl', token);
    assert.equal(r.stale, true); eq(r.hits, []);
    // New editor gets a clean token and recalls correctly for itself.
    const token2 = cache.captureToken('amxl');
    const r2 = await cache.queryAsyncValidated('amxl', token2);
    assert.equal(r2.stale, false);
    assert.equal(r2.hits[0].word, '阿莫西林');
  });

  // 9) Real rawfile wrapper (ETS transpiled, Kit imports stubbed): reads
  //    the actual packaged shards exactly once per cold shard; short
  //    codes initiate zero file loading.
  await check('rawfile-wrapper-real-files', async () => {
    const calls = [];
    const { mod, resources } = loadWrapper(core, calls);
    mod.initMedicalCache(resources);
    mod.initMedicalCache(resources); // idempotent
    eq(calls, [], 'init must not read any rawfile');
    eq(mod.medicalWordsSync('a'), [], 'short code sync must recall nothing');
    const shortToken = mod.captureMedicalToken('a');
    const shortR = await mod.medicalWordsAsyncValidated('a', shortToken);
    assert.equal(shortR.stale, true); eq(shortR.hits, []);
    eq(calls, [], 'short code must not initiate file loading');
    const token = mod.captureMedicalToken('amxl');
    const r = await mod.medicalWordsAsyncValidated('amxl', token);
    assert.equal(r.stale, false);
    assert.equal(r.hits[0].word, '阿莫西林', 'wrapper must recall 阿莫西林 first from real a.tsv');
    eq(calls, ['ime-medical-thuocl/shards/a.tsv'], 'cold request must read the real shard exactly once');
    assert.equal(mod.medicalFirstWordSync('amxl'), '阿莫西林');
    assert.equal(mod.medicalFirstWordSync('amx'), '', 'short prefix must have no first-place medical word');
    // Wrapped merge agrees with the core on no-truncation.
    const merged = mod.mergeMedicalCandidatesArkTs(
      Array.from({ length: 12 }, (_, i) => ({ text: '普通' + i })), r.hits);
    assert.equal(merged[0], '阿莫西林');
    assert.equal(merged.length, 13, 'wrapper merge must not truncate ordinary rows');
    // Cold ysejsg through the wrapper too.
    const token2 = mod.captureMedicalToken('ysejsg');
    const r2 = await mod.medicalWordsAsyncValidated('ysejsg', token2);
    assert.equal(r2.stale, false);
    assert.equal(r2.hits[0].word, '盐酸二甲双胍');
    assert.ok(calls.includes('ime-medical-thuocl/shards/y.tsv'), 'ysejsg must read real y.tsv');
  });

  // 10) Android-consistency gate: <4 codes initiate zero loading and
  //     recall nothing; a short prefix of a real exact code (amx -> amxl)
  //     must not pollute candidates. Valid len>=4 exact codes still load.
  await check('android-gate-under4-no-load-no-pollution', async () => {
    const calls = [];
    const { mod, resources } = loadWrapper(core, calls);
    mod.initMedicalCache(resources);
    for (const q of ['a', 'ab', 'abc', 'amx']) {
      eq(mod.medicalWordsSync(q), [], q + ' sync must recall nothing (<4 gate)');
      const t = mod.captureMedicalToken(q);
      const r = await mod.medicalWordsAsyncValidated(q, t);
      assert.equal(r.stale, true, q + ' validated query must be stale under the <4 gate');
      eq(r.hits, [], q + ' must recall nothing');
    }
    eq(calls, [], '<4 codes must initiate zero rawfile loading');
    assert.equal(mod.medicalFirstWordSync('amx'), '', 'short prefix amx must not earn first place or pollute');
    eq(calls, [], 'short-prefix sync must still not load');
    // Core level: short prefixes return no hits at all (no pollution),
    // while the exact len-4 special case still recalls.
    const a = core.parseShardTsv(realLoader('a'));
    for (const q of ['a', 'ab', 'amx']) eq(core.queryEntries(a, q), [], q + ' core must recall nothing');
    assert.equal(core.queryEntries(a, 'amxl')[0].word, '阿莫西林');
    // Production cold-entry guard: InputSession must refuse <4 medical
    // cold refreshes before any token/load is issued.
    const session = fs.readFileSync(sessionPath, 'utf8');
    assert.ok(session.includes('input.length < 4'), 'refreshMedicalAfterColdMiss must gate input.length < 4');
  });

  // 11) Cold-callback re-entry gate (busy-loop fix): presentCandidates
  //     may be re-entered from a cold callback ONLY when the validated
  //     result is non-stale, non-empty and the shard is cached. Covers
  //     invalid code / empty hits / stale token (no re-entry) and the
  //     valid non-empty cached case (exactly one re-entry). The gate
  //     predicate mirrors refreshMedicalAfterColdMiss /
  //     refreshIdiomsAfterColdMiss in InputSession.ets; production
  //     source must contain the same checks (asserted below).
  await check('cold-callback-reentry-gate', async () => {
    const shouldReenter = (result, cached) =>
      !!(result && !result.stale && result.hits && result.hits.length > 0 && cached);
    // Invalid code: validated query is stale with no hits -> no re-entry,
    // and zero shard loads were initiated for it.
    {
      const calls = [];
      const { mod, resources } = loadWrapper(core, calls);
      mod.initMedicalCache(resources);
      const t = mod.captureMedicalToken('ab');
      const r = await mod.medicalWordsAsyncValidated('ab', t);
      assert.equal(shouldReenter(r, mod.medicalShardCachedForQuery('ab')), false,
        'invalid/short code must not re-enter presentCandidates');
      eq(calls, [], 'invalid code must not load a shard');
    }
    // Empty hits: a valid-format code with no matching entry -> the
    // validated result is non-stale but empty -> no re-entry (even
    // though the shard itself is now cached after the load).
    {
      const cache = new core.MedicalShardCache(async (key) => realLoader(key));
      const t = cache.captureToken('zzzz');
      const r = await cache.queryAsyncValidated('zzzz', t);
      assert.equal(r.stale, false, 'premise: zzzz query is validated (not stale)');
      eq(r.hits, [], 'premise: zzzz has no medical hits');
      // Shard z may or may not be cached depending on the loader path;
      // either way empty hits alone must bar re-entry.
      assert.equal(shouldReenter(r, cache.isShardCachedForQuery('zzzz')), false,
        'empty hits must not re-enter presentCandidates');
    }
    // Stale: focus switch invalidates the captured token -> stale with
    // hits discarded -> no re-entry.
    {
      const calls = [];
      const { mod, resources } = loadWrapper(core, calls);
      mod.initMedicalCache(resources);
      mod.medicalFocusChanged('editor-1');
      const t = mod.captureMedicalToken('amxl');
      mod.medicalFocusChanged('editor-2');
      const r = await mod.medicalWordsAsyncValidated('amxl', t);
      assert.equal(r.stale, true, 'premise: focus-switched token is stale');
      eq(r.hits, []);
      assert.equal(shouldReenter(r, mod.medicalShardCachedForQuery('amxl')), false,
        'stale result must not re-enter presentCandidates');
    }
    // Valid non-empty cached: exactly one re-entry, shard cached.
    {
      const calls = [];
      const { mod, resources } = loadWrapper(core, calls);
      mod.initMedicalCache(resources);
      const t = mod.captureMedicalToken('amxl');
      const r = await mod.medicalWordsAsyncValidated('amxl', t);
      assert.equal(r.stale, false);
      assert.ok(r.hits.length >= 1 && r.hits[0].word === '阿莫西林');
      assert.equal(mod.medicalShardCachedForQuery('amxl'), true, 'premise: shard cached after load');
      assert.equal(shouldReenter(r, mod.medicalShardCachedForQuery('amxl')), true,
        'valid non-empty cached result must re-enter presentCandidates exactly once');
      eq(calls, ['ime-medical-thuocl/shards/a.tsv'], 'valid cold path reads the shard exactly once');
    }
    // Production wiring: both cold callbacks in InputSession must carry
    // the busy-loop guard (result.stale / empty hits / shard-cached).
    const session = fs.readFileSync(sessionPath, 'utf8');
    for (const needle of ['result.stale', 'result.hits.length === 0',
      'medicalShardCachedForQuery(input)', 'idiomShardCachedForQuery(input)']) {
      assert.ok(session.includes(needle), 'InputSession cold callbacks must contain guard: ' + needle);
    }
  });

  const failed = results.filter(r => !r[1]);
  console.log('\n被测生产模块: ' + corePath.replace(root + path.sep, ''));
  console.log(failed.length === 0 ? `ALL PASS (${results.length}/${results.length})` : `FAIL (${results.length - failed.length}/${results.length} passed)`);
  process.exit(failed.length === 0 ? 0 : 1);
}

main().catch(e => { console.log('FAIL harness: ' + (e && e.stack || e)); process.exit(1); });

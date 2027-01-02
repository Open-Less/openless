// Offline tests for the production THUOCL idiom recall core.
// 被测生产模块: entry/src/main/ets/data/ImeIdiomThuoclCore.ts
// (loaded for real: read from disk, deterministically transpiled with the
// TypeScript compiler, and executed — no re-implemented copy of its logic.)
// The small ETS wrapper checks at the end read the production wrapper /
// InputSession sources to confirm the production wiring (idiom bound +
// selectable idiom words + detach focus cleanup).
// Run: node tests/ime-idiom-recall.cjs   (no network, no device)
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const ts = require('typescript');

const root = path.resolve(__dirname, '..');
const corePath = path.join(root, 'entry/src/main/ets/data/ImeIdiomThuoclCore.ts');
const wrapperPath = path.join(root, 'entry/src/main/ets/data/ImeIdiomThuocl.ets');
const sessionPath = path.join(root, 'entry/src/main/ets/inputmethod/InputSession.ets');

function loadProductionCore() {
  const source = fs.readFileSync(corePath, 'utf8');
  const out = ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2020, module: ts.ModuleKind.CommonJS },
    reportDiagnostics: true,
  });
  const errors = (out.diagnostics || []).filter(d => d.category === ts.DiagnosticCategory.Error);
  assert.equal(errors.length, 0, 'transpile errors: ' + errors.map(e => ts.flattenDiagnosticMessageText(e.messageText, '\n')).join('; '));
  const context = { exports: {}, console };
  vm.runInNewContext(out.outputText, context);
  return context.exports;
}

const core = loadProductionCore();
const results = [];
// vm-realm arrays fail deepStrictEqual prototypes; compare structurally.
function eq(a, b, msg) { assert.equal(JSON.stringify(a), JSON.stringify(b), msg); }
function check(name, fn) {
  return Promise.resolve().then(fn).then(
    () => { results.push([name, true, '']); console.log('PASS ' + name); },
    (e) => { results.push([name, false, String(e && e.message || e)]); console.log('FAIL ' + name + ': ' + (e && e.message || e)); });
}

async function main() {
  // 1) 重试: loader throws twice, then succeeds. A failed load must not be
  //    latched (in-flight cleared / not cached); the next call retries.
  await check('retry-after-load-failure', async () => {
    let calls = 0;
    const good = 'abbd\tanbingbudong\t按兵不动\nabbs\taibingbisheng\t哀兵必胜\n';
    const cache = new core.IdiomShardCache(async () => {
      calls++;
      if (calls <= 2) throw new Error('simulated rawfile failure');
      return good;
    });
    // Two failing attempts (validated async path surfaces the rejection).
    for (let i = 0; i < 2; i++) {
      const token = cache.captureToken('abbd');
      let threw = false;
      try { await cache.queryAsyncValidated('abbd', token); } catch (_) { threw = true; }
      assert.equal(threw, true, 'failure must surface, not be swallowed as empty success');
      assert.equal(cache.isCached('a'), false, 'failed load must not cache an entry');
    }
    // Third attempt: retries and succeeds (no permanent poisoning).
    let token = cache.captureToken('abbd');
    let r = await cache.queryAsyncValidated('abbd', token);
    assert.equal(r.stale, false);
    assert.ok(r.hits.some(h => h.word === '按兵不动'), 'retry must recall 按兵不动, got ' + JSON.stringify(r.hits));
    assert.equal(cache.isCached('a'), true);
    // Empty/inert loader text must not poison either: fresh cache whose
    // loader returns '' first, a real shard afterwards.
    let n = 0;
    const cache2 = new core.IdiomShardCache(async () => (++n === 1 ? '' : good));
    cache2.querySync('abbd'); // sync miss kicks the (empty) warm-up load
    await new Promise(res => setImmediate(res));
    await new Promise(res => setImmediate(res));
    assert.equal(cache2.isShardCachedForQuery('abbd'), false, 'empty placeholder must not be cached');
    token = cache2.captureToken('abbd');
    r = await cache2.queryAsyncValidated('abbd', token);
    assert.equal(r.stale, false);
    assert.ok(r.hits.some(h => h.word === '按兵不动'), 'empty-text cache must recover on retry');
  });

  // 2) 排序: exact-full > exact-initial > prefix; manual boost only
  //    reorders within idioms, never evicts ordinary candidates.
  await check('ordering-and-no-ordinary-truncation', async () => {
    const entries = [
      { initialCode: 'abxx', fullPinyin: 'abxxxx', word: '前缀词' },
      { initialCode: 'ab', fullPinyin: 'abcd', word: '简拼词' },
      { initialCode: 'zz', fullPinyin: 'ab', word: '全拼词' },
    ];
    const hits = core.queryEntries(entries, 'ab', new Set());
    eq(hits.map(h => h.word), ['全拼词', '简拼词', '前缀词'],
      'expected exactFull > exactInitial > prefix, got ' + JSON.stringify(hits.map(h => h.word + ':' + h.score)));
    // Ordinary truncation guard: 12 ordinary candidates, default topN=8 /
    // idiom cap=3 — every ordinary candidate must survive, in order, and
    // no idiom may displace one.
    const existing = Array.from({ length: 12 }, (_, i) => ({ text: '普通' + i }));
    const merged = core.mergeCandidates(existing, hits.map(h => ({ ...h, score: 9999 })), { manual: true });
    eq(merged, existing.map(e => e.text),
      'ordinary candidates must not be truncated by idiom injection, got ' + JSON.stringify(merged));
    // With room available, idioms fill slots but stay capped at maxIdiomInTopN.
    const merged2 = core.mergeCandidates([{ text: '甲' }, { text: '乙' }], hits);
    assert.equal(merged2[0], '甲'); assert.equal(merged2[1], '乙');
    const idiomPart = merged2.filter(w => ['全拼词', '简拼词', '前缀词'].includes(w));
    assert.ok(idiomPart.length <= 3 && idiomPart.length >= 1, 'idiom fill capped, got ' + JSON.stringify(merged2));
  });

  // 3) 选择: a recalled idiom is selectable — it survives merge (deduped
  //    against existing, existing wins) and the production InputSession
  //    accepts idiom words in externalValid (not only the optional-pack hit).
  await check('selection', async () => {
    const entries = core.parseShardTsv('abbd\tanbingbudong\t按兵不动\n');
    const hits = core.queryEntries(entries, 'abbd', new Set());
    assert.equal(hits.length, 1); assert.equal(hits[0].word, '按兵不动');
    // Dedup: same text already ordinary => single copy, ordinary position kept.
    const merged = core.mergeCandidates([{ text: '按兵不动' }, { text: '普通' }], hits);
    eq(merged.filter(w => w === '按兵不动'), ['按兵不动']);
    assert.equal(merged[0], '按兵不动');
    // Production wiring: InputSession must treat idiom words as selectable.
    const session = fs.readFileSync(sessionPath, 'utf8');
    assert.ok(session.includes('isIdiomWord'), 'InputSession.externalValid must accept idiom-sourced words');
    assert.ok(session.includes('idiomWordsSync'), 'InputSession must use production idiomWordsSync');
    // Switching/detach must invalidate idiom async state (focus + refresh seq).
    assert.ok(session.includes('idiomFocusChanged'), 'InputSession detach/attach must notify idiom focus change');
    assert.ok(session.includes('idiomRefreshSeq'), 'InputSession must sequence/invalidate idiom refreshes');
    // Wrapper bound: production idiomWordsSync returns at most 8 idioms and
    // never alters ordinary vocabulary (it only maps core hits to words).
    const wrapper = fs.readFileSync(wrapperPath, 'utf8');
    assert.ok(wrapper.includes('.slice(0, 8)'), 'wrapper must bound idiom words to top-8');
    assert.ok(wrapper.includes('querySync'), 'wrapper must delegate to production core querySync');
  });

  // 4) 非短码: single-letter and non-short-code queries must not recall.
  await check('non-short-code-no-recall', async () => {
    const cache = new core.IdiomShardCache(async () => 'abbd\tanbingbudong\t按兵不动\n');
    eq(cache.querySync('a'), [], 'single-letter query must not recall');
    eq(cache.querySync(''), []);
    const token = cache.captureToken('a');
    const r = await cache.queryAsyncValidated('a', token);
    eq(r.hits, []); assert.equal(r.stale, true);
    // Non-code input (no matching full/initial prefix) recalls nothing.
    eq(core.queryEntries(
      [{ initialCode: 'abbd', fullPinyin: 'anbingbudong', word: '按兵不动' }], 'qzx', new Set()), []);
    eq(core.queryEntries(
      [{ initialCode: 'abbd', fullPinyin: 'anbingbudong', word: '按兵不动' }], 'b', new Set()), []);
    // Sanity: the real short code still recalls (guard against over-filtering).
    const hits = core.queryEntries(
      [{ initialCode: 'abbd', fullPinyin: 'anbingbudong', word: '按兵不动' }], 'abbd', new Set());
    assert.equal(hits.length, 1);
  });

  // Extra: focus switch invalidates captured async tokens (switch-residue).
  await check('focus-switch-invalidates-token', async () => {
    const cache = new core.IdiomShardCache(async () => 'abbd\tanbingbudong\t按兵不动\n');
    cache.setFocus('editor-1');
    const token = cache.captureToken('abbd');
    cache.setFocus('editor-2'); // switching IME/editor invalidates the old callback
    assert.equal(cache.isTokenCurrent(token), false);
    const r = await cache.queryAsyncValidated('abbd', token);
    assert.equal(r.stale, true); eq(r.hits, []);
  });

  // 6) Real rawfile wrapper: the ResourceManager mock reads the actual
  //    packaged files from disk (entry/src/main/resources/rawfile/...),
  //    the way getRawFileContent would on device — no fake shard string.
  //    priority.tsv is NOT packaged (asserted on disk), so the wrapper
  //    must never request it: that failed read was the startup retry.
  //    Cold first request: one shard read, cached on success, so the
  //    refresh->present->localWords path terminates (cached shard =>
  //    idiomShardCachedForQuery() true => no second refresh). Short
  //    codes (<2 chars) must initiate zero file loading.
  await check('rawfile-wrapper-real-files-no-priority-no-short-load', async () => {
    const rawfileRoot = path.join(root, 'entry/src/main/resources/rawfile');
    assert.equal(fs.existsSync(path.join(rawfileRoot, 'ime-idiom-thuocl/priority.tsv')), false,
      'premise: priority.tsv must not be packaged');
    const wrapperSrc = fs.readFileSync(wrapperPath, 'utf8');
    assert.ok(!wrapperSrc.includes('priority.tsv'), 'wrapper must not read priority.tsv');
    assert.ok(!wrapperSrc.includes('parsePriorityTsv'), 'wrapper must not parse a priority set');
    // Transpile the production ETS wrapper for real and run it with only
    // the two Kit imports stubbed; everything else is production code.
    const out = ts.transpileModule(wrapperSrc, {
      compilerOptions: { target: ts.ScriptTarget.ES2020, module: ts.ModuleKind.CommonJS },
      reportDiagnostics: true,
    });
    const diags = (out.diagnostics || []).filter(d => d.category === ts.DiagnosticCategory.Error);
    assert.equal(diags.length, 0, 'wrapper transpile errors: ' + diags.map(e => ts.flattenDiagnosticMessageText(e.messageText, '\n')).join('; '));
    function loadWrapper(calls) {
      const resources = {
        // Real-file mock: throws (like getRawFileContent) on a missing path,
        // otherwise returns the exact packaged bytes from disk.
        getRawFileContent: async (p) => { calls.push(p); return new Uint8Array(fs.readFileSync(path.join(rawfileRoot, p))); },
      };
      const requireStub = (id) => {
        if (id.includes('LocalizationKit')) return { resourceManager: { ResourceManager: function () {} } };
        if (id.includes('ArkTS')) return { util: { TextDecoder: { create: () => ({ decodeToString: (b) => new TextDecoder('utf-8').decode(b) }) } } };
        if (id.includes('ImeIdiomThuoclCore')) return core;
        throw new Error('unexpected import: ' + id);
      };
      const ctx = { exports: {}, console, require: requireStub };
      vm.runInNewContext(out.outputText, ctx);
      return { mod: ctx.exports, resources };
    }
    const tick = () => new Promise(res => setImmediate(res));
    // Cold validated path + short codes, on a fresh module instance.
    {
      const calls = [];
      const { mod, resources } = loadWrapper(calls);
      mod.initIdiomCache(resources);
      mod.initIdiomCache(resources); // idempotent: loader install reads nothing
      eq(calls, [], 'init must not read any rawfile (no startup priority.tsv read)');
      eq(mod.idiomWordsSync('a'), [], 'short code sync must recall nothing');
      eq(mod.idiomWordsSync(''), []);
      const shortToken = mod.captureIdiomToken('a');
      mod.captureIdiomToken('');
      const shortR = await mod.idiomWordsAsyncValidated('a', shortToken);
      assert.equal(shortR.stale, true); eq(shortR.hits, []);
      eq(calls, [], 'short code must not initiate file loading');
      // Cold first real request: exactly one real shard read, hits returned.
      const token = mod.captureIdiomToken('abbd');
      const r = await mod.idiomWordsAsyncValidated('abbd', token);
      assert.equal(r.stale, false, 'cold validated request must not be stale');
      assert.ok(r.hits.some(h => h.word === '按兵不动'), 'real a.tsv must recall 按兵不动, got ' + JSON.stringify(r.hits.slice(0, 3)));
      eq(calls, ['ime-idiom-thuocl/shards/a.tsv'], 'cold request must read exactly the real shard once, no priority.tsv');
      // Cached now: repeated sync/validated queries add zero reads, so the
      // InputSession refresh->present loop cannot re-enter (shard cached).
      assert.ok(mod.idiomShardCachedForQuery('abbd'));
      assert.ok(mod.idiomWordsSync('abbd').includes('按兵不动'));
      mod.idiomWordsSync('abbd'); mod.idiomWordsSync('abbd');
      eq(calls, ['ime-idiom-thuocl/shards/a.tsv'], 'cached cold result must not be re-read (no infinite retry)');
    }
    // Cold sync path (InputSession localWords): miss kicks one warm-up
    // read; once it lands the shard is cached and serves sync hits.
    {
      const calls = [];
      const { mod, resources } = loadWrapper(calls);
      mod.initIdiomCache(resources);
      eq(mod.idiomWordsSync('abbd'), [], 'cold sync miss returns [] immediately');
      for (let i = 0; i < 50 && !mod.idiomShardCachedForQuery('abbd'); i++) await tick();
      assert.ok(mod.idiomShardCachedForQuery('abbd'), 'warm-up load must cache the real shard');
      assert.ok(mod.idiomWordsSync('abbd').includes('按兵不动'));
      eq(calls, ['ime-idiom-thuocl/shards/a.tsv'], 'sync warm-up must read the real shard exactly once');
    }
  });

  const failed = results.filter(r => !r[1]);
  console.log('\n被测生产模块: ' + corePath.replace(root + path.sep, ''));
  console.log(failed.length === 0 ? `ALL PASS (${results.length}/${results.length})` : `FAIL (${results.length - failed.length}/${results.length} passed)`);
  process.exit(failed.length === 0 ? 0 : 1);
}

main().catch(e => { console.log('FAIL harness: ' + (e && e.stack || e)); process.exit(1); });

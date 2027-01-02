const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const ts = require('typescript');

const etsRoot = path.join(__dirname, '../entry/src/main/ets');
const source = ['ReadLibraryList', 'VocabPage', 'CorrectionsPage', 'StylePage']
  .map(name => fs.readFileSync(path.join(etsRoot, 'pages/library', `${name}.ets`), 'utf8'))
  .join('\n');
const helperSource = fs.readFileSync(path.join(etsRoot, 'common/AdaptivePanes.ets'), 'utf8');
const apiSource = fs.readFileSync(path.join(etsRoot, 'data/Api.ets'), 'utf8');
const catalogSource = fs.readFileSync(path.join(etsRoot, 'data/BuiltinPresets.ets'), 'utf8');
const compile = (text) => ts.transpileModule(text, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } }).outputText;
const runTs = (tsText, params) => {
  const exp = {};
  const js = compile(tsText).replace(/^Object\.defineProperty\(exports, "__esModule".*$/gm, '');
  new Function('exports', ...Object.keys(params), js)(exp, ...Object.values(params));
  return exp;
};
const { AdaptivePanes } = runTs(helperSource, {});
const { UPSTREAM_VOCAB_CATALOG } = runTs(catalogSource, {});
const mergeStart = apiSource.indexOf('export function mergeVocabPresetStore');
if (mergeStart < 0) throw new Error('mergeVocabPresetStore missing from Api.ets');
const mergeEnd = apiSource.indexOf('\n}', mergeStart) + 2;
const { mergeVocabPresetStore } = runTs(apiSource.slice(mergeStart, mergeEnd), { UPSTREAM_VOCAB_CATALOG });

// Extract readLibraryList with controllable nativeHost.
const fnStart = source.indexOf('async function readLibraryList');
const fnEnd = source.indexOf('\n}', fnStart) + 2;
const fnSrc = source.slice(fnStart, fnEnd);
let mode = 'ok';
const presetStore = {
  disabledBuiltinPresetIds: [UPSTREAM_VOCAB_CATALOG[0].id],
  overrides: [{ id: UPSTREAM_VOCAB_CATALOG[1].id, name: '覆写预设', description: '', sourceProject: 'test', url: '', format: 'tsv', phrases: ['覆写词'] }],
  custom: [{ id: 'custom-1', name: '自定义预设', description: 'c', sourceProject: 'user', url: '', format: 'tsv', phrases: ['自定义词'] }]
};
const nativeHost = { invokeAsync: (cmd) => {
  if (mode === 'hang') return new Promise(() => {});
  if (mode === 'err') return Promise.resolve(JSON.stringify({ ok: false, error: 'core busy' }));
  if (cmd === 'list_vocab_presets') return Promise.resolve(JSON.stringify({ ok: true, value: presetStore }));
  return Promise.resolve(JSON.stringify({ ok: true, value: cmd === 'list_vocab' ? [{ id: 'w1', phrase: '测试', enabled: true }] : cmd === 'list_style_packs' ? [{ id: 's1', name: '商务', prompt: 'p' }] : { preferences: { activeStylePackId: 's1' } } }));
} };
const { readLibraryList } = runTs('export ' + fnSrc, { nativeHost, NativeReply: Object, setTimeout, clearTimeout, Promise });

function makePage(structName, notify = () => {}, activateStylePack = async () => {}, setStylePackEnabled) {
  const start = source.indexOf('@Component\nexport struct ' + structName);
  const head = source.slice(start, source.indexOf('  build()', start))
    .replace('export struct ' + structName, 'export class ' + structName)
    .replace(/^@Component\n/gm, '')
    .replace(/@(StorageLink|Watch)\('[^']*'\)\s*/g, '')
    .replace(/@State\s+/g, '') + '\n}';
  const sandbox = {
    Scroller: class {}, PressFeedback: class {}, AdaptivePanes,
    Layout: { SM: 'sm', LG: 'lg', XL: 'xl' },
    Motion: { base: 200, quick: 120 }, Curve: { EaseInOut: 'ease' },
    Nav: { acquireOverlay() {}, releaseOverlay() {}, ownsOverlay: () => false },
    LoginSession: { resume() {} },
    LoginSnapshot: class { constructor() { this.busy=false; this.code=''; this.message=''; this.login=''; } },
    Store: { put() {} }, AppStorage: { get: () => 0 },
    Api: { activateStylePack, setStylePackEnabled, stylePacks: async () => { throw new Error('queued bridge should not be used'); }, vocabulary: async () => { throw new Error('queued bridge should not be used'); }, vocabularyPresets: async () => { throw new Error('queued bridge should not be used'); } },
    mergeVocabPresetStore,
    StyleEditing: {}, notify, readLibraryList,
    SHEET_CREATE: 'create', SHEET_ADD: 'add', SHEET_DETAIL: 'detail', SHEET_EDIT: 'edit',
    LEARNED_VOCAB_NOTE: '从手改中自动收集',
    SHEET_CONFIRM: 'confirm', SHEET_MARKET: 'market', SHEET_STYLE_CONTENT: 'style-content'
  };
  const Ctor = runTs(head, sandbox)[structName];
  const page = new Ctor();
  page.testApi = sandbox.Api;
  page.viewActive = true;
  page.getUIContext = () => ({ animateTo: (_o, cb) => cb() });
  return page;
}

(async () => {
  // 1. Timeout on hung bridge is bounded and surfaces an error instead of hanging forever.
  mode = 'hang';
  await assert.rejects(readLibraryList('list_vocab', 50), /读取超时/);
  mode = 'ok';
  const directRows = await readLibraryList('list_vocab');
  assert.ok(Array.isArray(directRows));
  assert.equal(directRows[0].id,'w1');
  assert.equal((await readLibraryList('get_settings_snapshot')).preferences.activeStylePackId,'s1');
  assert.doesNotMatch(source, /JSON\.parse\(await readLibraryList/);

  for (const delayed of ["correctionRules", "pendingCorrections"]) {
    for (const leave of [false, true]) {
      const page = makePage("CorrectionsPage");
      const api = page.testApi;
      let resolve, reject;
      const late = new Promise((yes, no) => { resolve = yes; reject = no; });
      api.correctionRules = async () => [{id: "new-rule"}];
      api.pendingCorrections = async () => [{id: "new-suggestion"}];
      const fresh = api[delayed];
      api[delayed] = () => late;
      const old = page.reload();
      await new Promise(done => setImmediate(done));
      api[delayed] = fresh;
      if (leave) {
        page.aboutToDisappear();
        reject(new Error("stale"));
      } else {
        await page.reload();
        resolve([{id: "old"}]);
      }
      await old;
      assert.equal(page.error, "");
      assert.equal(page.loading, false);
      if (!leave) {
        assert.equal(page.rules[0].id, "new-rule");
        assert.equal(page.pending[0].id, "new-suggestion");
      }
    }
  }
  for (const fail of [false, true]) {
    const page = makePage('StylePage');
    page.segment = 1; page.marketQuery = '旧词';
    page.getUIContext = () => ({ getFocusController: () => ({ clearFocus() {} }) });
    const old = Promise.withResolvers(), fresh = Promise.withResolvers();
    page.testApi.marketplace = query => query ? old.promise : fresh.promise;
    page.refreshMarketAuth = () => {};
    const pending = page.reloadMarket();
    page.closeMarketSearch();
    assert.equal(page.marketQuery, '');
    if (fail) old.reject(new Error('过期')); else old.resolve([{ id: 'old' }]);
    await pending;
    assert.equal(page.marketLoading, true);
    assert.equal(page.marketPacks.length, 0);
    assert.equal(page.marketError, '');
    fresh.resolve([{ id: 'all' }]);
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(page.marketPacks[0].id, 'all');
    assert.equal(page.marketLoading, false);
  }
  for (const unrelated of [false, true]) for (const clear of [false, true]) {
    const page = makePage('VocabPage');
    page.entries = ['a', 'b', 'c'].map(id => ({id, phrase:id}));
    page.selectedIds = clear ? [] : ['a', 'b', 'c']; page.selecting = !clear;
    page.reduceMotion = true;
    const calls = [];
    page.testApi.removeVocabulary = async id => {
      calls.push(id); if (calls.length === 2) throw new Error('offline');
    };
    await page.removeBatch(['a', 'b', 'c'], clear);
    assert.deepEqual(page.entries.map(e => e.id), ['b', 'c']);
    assert.deepEqual(page.selectedIds, clear ? [] : ['b', 'c']);
    assert.match(page.error, /已删除 1 项/);
    assert.equal(page.busy, false);
    if (unrelated) page.error = '预设加载失败';
    await page.removeBatch(['b', 'c'], clear);
    assert.deepEqual(calls, ['a', 'b', 'b', 'c']);
    assert.equal(page.entries.length, 0);
    assert.equal(page.selectedIds.length, 0);
    assert.equal(page.error, unrelated ? '预设加载失败' : '');
  }
  for (const stage of ['away', 'reopen', 'fade', 'collapse']) {
    const notices = [], pending = Promise.withResolvers(), finishes = [];
    const page = makePage('VocabPage', message => notices.push(message));
    page.entries = [{id:'a', phrase:'原词'}]; page.selectedIds = ['a']; page.selecting = true;
    page.reduceMotion = false; page.testApi.removeVocabulary = () => pending.promise;
    page.getUIContext = () => ({ animateTo(options, apply) { apply(); finishes.push(options.onFinish); } });
    const removing = page.removeBatch(['a']);
    if (stage === 'fade' || stage === 'collapse') {
      pending.resolve(); await new Promise(resolve => setImmediate(resolve));
      if (stage === 'collapse') finishes.shift()();
    }
    page.aboutToDisappear();
    if (stage !== 'away') page.viewActive = true;
    page.entries = [{id:'a', phrase:'新词'}]; page.selectedIds = ['a'];
    pending.resolve(); await new Promise(resolve => setImmediate(resolve));
    assert.equal(page.busy, false, stage);
    while (finishes.length) finishes.shift()();
    await removing;
    assert.equal(page.entries[0].phrase, '新词');
    assert.deepEqual(page.selectedIds, ['a']);
    assert.deepEqual(page.fadingIds, []); assert.deepEqual(page.collapsingIds, []);
    if (stage === 'reopen' || stage === 'away') assert.deepEqual(notices, []);
  }
  for (const fail of [false, true]) {
    const page = makePage('VocabPage');
    page.entries = [{id:'a', phrase:'原词', enabled:true}]; page.selectedId = 'a';
    const old = Promise.withResolvers(), invoke = nativeHost.invokeAsync;
    nativeHost.invokeAsync = cmd => cmd === 'list_vocab' ? old.promise : Promise.resolve(JSON.stringify({ok:true, value:presetStore}));
    page.testApi.setVocabularyEnabled = async () => { if (fail) throw new Error('offline'); };
    try {
      const reading = page.reload();
      await page.setEnabled(false);
      old.resolve(JSON.stringify({ok:true, value:[{id:'a', phrase:'原词', enabled:true}, {id:'b', phrase:'新词', enabled:true}]}));
      await reading;
      assert.equal(page.entries[0].enabled, fail);
      assert.equal(page.entries[1].phrase, '新词');
      assert.ok(page.presets.some(p => p.id === 'custom-1'));
      assert.equal(page.loading, false);
      await page.reload();
      assert.equal(page.entries[0].enabled, true);
    } finally { nativeHost.invokeAsync = invoke; }
  }
  for (const leave of [false, true]) for (const fail of [false, true]) {
    const messages = [], calls = [], pending = Promise.withResolvers();
    const page = makePage('VocabPage', message => messages.push(message));
    page.entries = [{ id: 'a', phrase: '测试', enabled: true }, { id: 'b', phrase: '其他', enabled: true }];
    page.selectedId = 'a';
    page.testApi.setVocabularyEnabled = (id, enabled) => { calls.push([id, enabled]); return pending.promise; };
    const toggle = page.setEnabled(false); await page.setEnabled(false);
    if (leave) { page.aboutToDisappear(); page.viewActive = true; page.selectedId = 'b'; }
    if (fail) pending.reject(new Error('offline')); else pending.resolve();
    await toggle;
    assert.equal(page.entries[0].enabled, leave || fail);
    assert.equal(page.entries[1].enabled, true);
    assert.equal(page.busy, false);
    assert.equal(messages.length, leave ? 0 : 1);
    assert.equal(page.error, fail && !leave ? 'offline' : '');
    page.selectedId = 'missing'; await page.setEnabled(true);
    assert.deepEqual(calls, [['a', false]]);
  }
  for (const leave of [false, true]) for (const fail of [false, true]) {
    const messages = [], pending = Promise.withResolvers();
    const page = makePage('VocabPage', message => messages.push(message));
    page.draft = '第一词'; page.sheetOpen = true;
    const sent = []; page.testApi.addVocabulary = text => { sent.push(text); return pending.promise; };
    page.reload = async () => {};
    const saving = page.add(); await page.add();
    if (leave) { page.aboutToDisappear(); page.viewActive = true; page.draft = '第二词'; }
    if (fail) pending.reject(new Error('offline')); else pending.resolve();
    await saving;
    assert.deepEqual(sent, ['第一词']);
    assert.equal(page.draft, leave ? '第二词' : fail ? '第一词' : '');
    assert.equal(page.sheetOpen, leave || fail);
    assert.equal(page.busy, false);
    if (leave) { assert.deepEqual(messages, []); assert.equal(page.error, ''); }
  }
  for (const leave of [false, true]) for (const fail of [false, true]) {
    const messages = [], pending = Promise.withResolvers();
    const page = makePage('VocabPage', message => messages.push(message));
    page.entries = [{ id: 'a', phrase: '原文' }];
    page.selectedId = 'a'; page.startEditPhrase(); page.editDraft = '首次';
    page.sheetOpen = true; page.testApi.updateVocabulary = () => pending.promise;
    page.reload = async () => { page.entries[0].phrase = '首次'; };
    const save = page.saveEditedPhrase();
    if (leave) { page.aboutToDisappear(); page.viewActive = true; }
    page.editDraft = '继续输入';
    if (fail) pending.reject(new Error('offline')); else pending.resolve();
    await save;
    assert.equal(page.editDraft, '继续输入');
    assert.equal(page.sheetOpen, true);
    assert.equal(page.editingPhrase, true);
    assert.equal(page.busy, false);
    if (leave) assert.deepEqual(messages, []);
    else {
      assert.equal(page.editOriginalPhrase, fail ? '原文' : '首次');
      const updates = [];
      page.testApi.updateVocabulary = async (id, text) => updates.push([id, text]);
      await page.saveEditedPhrase();
      assert.deepEqual(updates, [['a', '继续输入']]);
      assert.equal(page.sheetOpen, false);
    }
  }
  for (const change of ['rename', 'missing', 'cancel', 'leave', 'same']) {
    const page = makePage('VocabPage');
    page.entries = [{ id: 'a', phrase: '旧词' }];
    page.isWide = () => true;
    page.selectEntry('a'); page.editDraft = '草稿';
    page.selectEntry('gone');
    assert.equal(page.selectedId, 'a');
    assert.equal(page.editDraft, '草稿');
    const updates = []; page.reload = async () => {};
    page.testApi.updateVocabulary = async (id, text) => updates.push([id, text]);
    if (change === 'rename') page.entries[0].phrase = '外部修改';
    if (change === 'missing') page.entries = [];
    if (change === 'cancel') page.editingPhrase = false;
    if (change === 'leave') page.aboutToDisappear();
    await page.saveEditedPhrase();
    assert.deepEqual(updates, change === 'same' ? [['a', '草稿']] : [], change);
    if (change === 'rename') assert.equal(page.editDraft, '草稿');
  }
  for (const clear of [false, true]) for (const rename of [true, false]) {
    const page = makePage('VocabPage');
    page.entries = [{ id: 'a', phrase: '甲' }, { id: 'b', phrase: '乙' }];
    page.selecting = !clear; page.selectedIds = ['a', 'b'];
    page.openConfirmDialog = () => {}; page.applyConfirmedRemoval = async () => {};
    const removed = [];
    page.testApi.removeVocabulary = async id => removed.push(id);
    if (clear) page.confirmClear(); else page.confirmBatchDelete();
    if (rename) page.entries[1].phrase = '丙';
    else page.entries.reverse();
    page.acceptConfirm(); page.acceptConfirm();
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(removed, rename ? [] : ['a', 'b']);
    assert.equal(page.deleteConfirmOpen, false);
  }
  for (const change of ['renamed', 'missing', 'left', 'same']) {
    const page = makePage('VocabPage');
    page.entries = [{ id: 'word', phrase: '原词' }];
    page.selectedId = 'word';
    page.openConfirmDialog = () => {}; page.closeSheet = () => {};
    page.applyConfirmedRemoval = async () => {};
    const calls = [];
    page.testApi.removeVocabulary = async id => calls.push(id);
    page.confirmRemoveSelected();
    assert.equal(page.deleteConfirmOpen, true);
    if (change === 'renamed') page.entries = [{ id: 'word', phrase: '新词' }];
    if (change === 'missing') page.entries = [];
    if (change === 'left') page.viewActive = false;
    page.acceptConfirm(); page.acceptConfirm();
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(calls, change === 'same' ? ['word'] : [], change);
    assert.equal(page.deleteConfirmOpen, false);
  }
  {
    const page = makePage('VocabPage');
    page.entries = [{ id: 'manual', phrase: '测试' }, { id: 'learned', phrase: '示例', note: '从手改中自动收集' }];
    page.source = 2; page.selecting = true; page.query = '';
    page.toggleSelection('learned');
    assert.deepEqual(page.selectedIds, []);
    page.toggleSelection('manual');
    assert.deepEqual(page.selectedIds, ['manual']);
    page.selectedIds = ['manual', 'moved', 'gone'];
    const previous = page.selectedIds.slice();
    const invoke = nativeHost.invokeAsync;
    nativeHost.invokeAsync = async cmd => JSON.stringify({ ok: true, value: cmd === 'list_vocab' ? [
      { id: 'manual', phrase: '测试' }, { id: 'moved', phrase: '示例', note: '从手改中自动收集' }
    ] : presetStore });
    try { await page.reload(); } finally { nativeHost.invokeAsync = invoke; }
    assert.deepEqual(page.selectedIds, ['manual']);
    const removed = [];
    page.testApi.removeVocabulary = async id => removed.push(id);
    await page.removeBatch(previous);
    await page.removeBatch(['manual'], true);
    await page.removeBatch(['manual', 'manual'], true);
    assert.deepEqual(removed, []);
    page.applyConfirmedRemoval = async () => {};
    await page.removeBatch(['manual']);
    assert.deepEqual(removed, ['manual']);
    page.selecting = false; page.selectedIds = [];
    page.toggleAll();
    assert.deepEqual(page.selectedIds, []);
    page.toggleSelection('manual');
    assert.deepEqual(page.selectedIds, []);
  }
  assert.ok(source.includes('ErrorNote({ message: this.marketError,'), 'do not prefix the market error twice');
  for (const oldFails of [false, true]) for (const newFails of [false, true]) {
    const page = makePage('StylePage');
    page.segment = 1; page.marketQuery = '旧词';
    const delayed = Promise.withResolvers(), requests = [];
    page.refreshMarketAuth = () => {};
    page.testApi.marketplace = async (query, sort, limit) => {
      requests.push([query, limit]);
      if (requests.length === 2) return delayed.promise;
      if (requests.length === 3 && newFails) throw new Error('fresh error');
      return Array.from({ length: limit }, (_, i) => ({ id: query + i }));
    };
    await page.reloadMarket();
    page.loadMoreMarket();
    page.onSearchInput('');
    await new Promise(resolve => setImmediate(resolve));
    if (oldFails) delayed.reject(new Error('late error'));
    else delayed.resolve([{ id: 'stale' }]);
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(page.marketLoading, false);
    assert.equal(page.marketRetryMore, false);
    assert.equal(page.marketLimit, 50);
    if (newFails) {
      assert.equal(page.marketPacks.length, 0);
      assert.match(page.marketError, /fresh error/);
      page.retryMarket();
      await new Promise(resolve => setImmediate(resolve));
    }
    assert.deepEqual(requests, [['旧词', 50], ['旧词', 100], ['', 50], ...(newFails ? [['', 50]] : [])]);
    assert.equal(page.marketError, '');
    assert.equal(page.marketPacks[0].id, '0');
    assert.equal(page.marketPacks.length, 50);
    assert.equal(page.marketHasMore, true);
  }
  for (const retry of ['more', 'error']) {
    const page = makePage('StylePage');
    page.segment = 1;
    const limits = [];
    page.refreshMarketAuth = () => {};
    page.testApi.marketplace = async (_, sort, limit) => {
      limits.push(limit);
      if (limits.length === 2) throw new Error('offline');
      return Array.from({ length: limit }, (_, i) => ({ id: String(i) }));
    };
    await page.reloadMarket();
    page.loadMoreMarket();
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(page.marketPacks.length, 50);
    assert.match(page.marketError, /offline/);
    if (retry === 'more') page.loadMoreMarket();
    else page.retryMarket();
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(limits, [50, 100, 100]);
    assert.equal(page.marketPacks.length, 100);
    assert.equal(page.marketError, '');
  }
  {
    const page = makePage('StylePage');
    page.segment = 1;
    page.marketLoadedKey = page.marketKey('旧', page.marketSort);
    page.marketPacks = [{ id: 'old' }]; page.marketHasMore = true; page.marketError = 'old';
    const calls = [];
    page.testApi.marketplace = async query => { calls.push(query); return [{ id: query }]; };
    page.refreshMarketAuth = () => {};
    page.onSearchInput('新');
    assert.equal(page.marketPacks.length, 0);
    assert.equal(page.marketHasMore, false);
    assert.equal(page.marketLoading, true);
    assert.equal(page.marketError, '');
    page.onSearchInput('新词');
    await new Promise(resolve => setTimeout(resolve, 350));
    assert.deepEqual(calls, ['新词']);
    assert.equal(page.marketPacks[0].id, '新词');
    page.onSearchInput('离页');
    page.aboutToDisappear();
    await new Promise(resolve => setTimeout(resolve, 350));
    assert.deepEqual(calls, ['新词']);
    assert.equal(page.marketLoading, false);
  }
  for (const fail of [false, true]) {
    const page = makePage('StylePage');
    const late = Promise.withResolvers();
    const entered = Promise.withResolvers();
    page.testApi.marketplaceDetail = () => { entered.resolve(); return late.promise; };
    page.marketSelectedId = 'same';
    page.marketView = 'detail';
    const old = page.loadMarketDetail('same');
    await entered.promise;
    page.aboutToDisappear();
    assert.equal(page.marketDetailLoading, false);
    page.viewActive = true;
    page.marketView = 'list';
    page.testApi.marketplaceDetail = async id => ({id, name: 'fresh'});
    let fresh;
    const load = page.loadMarketDetail.bind(page);
    page.loadMarketDetail = id => (fresh = load(id));
    page.selectMarketPack({id: 'same'});
    assert.ok(fresh);
    await fresh;
    if (fail) late.reject(new Error('stale'));
    else late.resolve({id: 'same', name: 'stale'});
    await old;
    assert.equal(page.marketDetailData.name, 'fresh');
    assert.equal(page.marketDetailError, '');
  }
  for (const cached of [false, true]) {
    const page = makePage('StylePage');
    page.segment = 1; page.marketView = 'detail'; page.marketSelectedId = 'same';
    page.marketDetailData = cached ? {id: 'same'} : undefined;
    page.onLoginSnapshot = page.reload = page.reloadMarket = () => {};
    const requested = [];
    page.loadMarketDetail = id => requested.push(id);
    page.aboutToDisappear();
    page.aboutToAppear();
    assert.deepEqual(requested, cached ? [] : ['same']);
  }
  for (const phase of ['current', 'closed', 'changed', 'reopened']) {
    for (const failed of [false, true]) {
      const notes = [];
      const page = makePage('StylePage', text => notes.push(text));
      const download = Promise.withResolvers();
      page.marketView = 'detail'; page.marketSelectedId = 'a';
      page.marketDetailName = () => 'A';
      page.testApi.downloadMarketplacePack = () => download.promise;
      const action = page.downloadMarketDetail();
      if (phase === 'closed') page.marketView = 'list';
      if (phase === 'changed') page.marketSelectedId = 'b';
      if (phase === 'reopened') { page.aboutToDisappear(); page.viewActive = true; }
      if (failed) download.reject(new Error('offline'));
      else download.resolve('saved');
      await action;
      assert.equal(page.busy, false);
      assert.deepEqual(notes, phase === 'current' ? [failed ? '下载失败：offline' : 'saved'] : [], phase);
    }
  }
  for (const next of [null, 'a', 'b']) {
    const page = makePage('StylePage');
    const calls = [];
    const loads = [];
    const load = page.loadMarketDetail.bind(page);
    page.loadMarketDetail = id => { loads.push(load(id)); };
    page.testApi.marketplaceDetail = async id => { calls.push(id); return {id}; };
    page.selectMarketPack({id: 'a'});
    page.marketView = 'list';
    if (next) page.selectMarketPack({id: next});
    await Promise.all(loads);
    assert.deepEqual(calls, next ? [next] : []);
    assert.equal(loads.length, next === 'b' ? 2 : 1);
    assert.equal(page.marketDetailData?.id, next ?? undefined);
    assert.equal(page.marketDetailLoading, false);
    assert.equal(page.marketDetailError, '');
  }
  for (const method of ['install', 'like']) {
    for (const reopen of [true, false]) {
      for (const fail of [false, true]) {
        const notes = [];
        const page = makePage('StylePage', text => notes.push(text));
        const pending = Promise.withResolvers();
        page.testApi.installMarketplacePack = page.testApi.likePack = () => pending.promise;
        page.marketPacks = [{ id: 'a' }];
        page.marketInstalled = () => false;
        let reloads = 0;
        page.reload = async () => { reloads++; };
        const action = page[method]('a');
        if (reopen) { page.aboutToDisappear(); page.viewActive = true; page.error = 'new'; }
        if (fail) pending.reject(new Error('offline'));
        else pending.resolve({alreadyLiked: true, likeCount: 7});
        await action;
        assert.equal(page.busy, false);
        assert.equal(notes.length, reopen ? 0 : 1, method);
        assert.equal(page.error, reopen ? 'new' : fail ? 'offline' : '');
        assert.equal(reloads, !reopen && !fail && method === 'install' ? 1 : 0);
        const liked = !reopen && !fail && method === 'like';
        assert.equal(page.likedIds.includes('a'), liked);
        assert.equal(page.confirmedLikeCounts.get('a'), liked ? 7 : undefined);
      }
    }
  }
  // 2. StylePage loads packs directly via read-only bridge and clears loading.
  mode = 'ok';
  const style = makePage('StylePage');
  await style.reload();
  assert.equal(style.packs.length, 1);
  assert.equal(style.active, 's1');
  assert.equal(style.loading, false);
  assert.equal(style.error, '');

  // 3. StylePage surfaces backend errors and clears loading (never stuck).
  mode = 'err';
  await style.reload();
  assert.equal(style.error, 'core busy');
  assert.equal(style.loading, false);

  // 4. VocabPage loads entries directly and leaves '正在读取词典' state.
  mode = 'ok';
  const vocab = makePage('VocabPage');
  await vocab.reload();
  assert.equal(vocab.entries.length, 1);
  assert.equal(vocab.entries[0].phrase, '测试');
  assert.equal(vocab.loading, false);
  // Real native VocabPresetStore (object, not array) merges builtins + override + custom.
  assert.ok(vocab.presets.some((p) => p.id === 'custom-1' && p.phrases[0] === '自定义词'), 'custom preset must survive');
  assert.ok(vocab.presets.some((p) => p.id === UPSTREAM_VOCAB_CATALOG[1].id && p.phrases[0] === '覆写词'), 'override with phrases wins');
  assert.ok(!vocab.presets.some((p) => p.id === UPSTREAM_VOCAB_CATALOG[0].id), 'disabled builtin must stay filtered');
  assert.equal(vocab.presets.length, UPSTREAM_VOCAB_CATALOG.length - 1 + 1);
  assert.deepEqual(mergeVocabPresetStore({}), UPSTREAM_VOCAB_CATALOG.map((c) => ({ id: c.id, name: c.name, description: c.description, sourceProject: c.sourceProject, url: c.url, format: c.format, phrases: [] })));

  // 5. Portrait always single column (incl. 1600x2560 portrait tablet, width >= 698).
  style.phoneLayout = true; style.bp = 'lg'; style.stylesPageWidth = 1400;
  assert.equal(style.isWide(), false, 'portrait tablet with wide measured shell must stay single-column');
  vocab.phoneLayout = true; vocab.bp = 'lg';
  assert.equal(vocab.isWide(), false);
  style.phoneLayout = true; style.bp = 'sm'; style.stylesPageWidth = 0;
  assert.equal(style.isWide(), false);

  // 6. Landscape non-portrait wide shell still splits; portrait tablet corrected on rotate.
  style.phoneLayout = false; style.bp = 'lg'; style.stylesPageWidth = 1000; style.foldHalf = false;
  assert.equal(style.isWide(), true);
  style.phoneLayout = true; // rotate back to portrait
  assert.equal(style.isWide(), false);

  // 7. revision watcher triggers reload.
  let reloaded = 0;
  style.reload = async () => { reloaded++; };
  style.busy = false; style.viewActive = true;
  style.onBackendRevision();
  assert.equal(reloaded, 1);

  mode = 'ok';
  for (const [name,field,cmd] of [['StylePage','packs','list_style_packs'],['VocabPage','entries','list_vocab']]) {
    const page = makePage(name);
    const original = nativeHost.invokeAsync;
    await page.reload();
    const previous = page[field];
    assert.equal(previous.length,1);
    const row = previous[0];
    if (field === 'entries') page.selectedIds = [row.id];
    for (const ok of ['false',1,{},null]) {
      nativeHost.invokeAsync = key => key === cmd ? Promise.resolve(JSON.stringify({ok,value:[]})) : original(key);
      await page.reload();
      assert.equal(page[field],previous,`${name}: invalid success flag cannot clear loaded rows`);
      assert.match(page.error,/格式异常/);
      if (field === 'entries') assert.deepEqual(page.selectedIds,[row.id]);
      else assert.equal(page.active,row.id);
      assert.equal(page.loading,false);
    }
    for (const value of [null,undefined,{},'bad',false,[null],[row,null],[row,row],[{...row,enabled:'false'}],[{...row,enabled:1}],
      [{...row,id:' '}],[{...row,id:12}],[{id:'missing'}],[{...row,name:12,phrase:12}]]) {
      nativeHost.invokeAsync = key => key === cmd ? Promise.resolve(JSON.stringify({ok:true,value})) : original(key);
      await page.reload();
      assert.equal(page[field],previous,`${name}: invalid result cannot clear loaded rows`);
      assert.match(page.error,/格式异常/);
      if (field === 'entries') assert.deepEqual(page.selectedIds,[row.id]);
      else assert.equal(page.active,row.id);
      assert.equal(page.loading,false);
    }
    nativeHost.invokeAsync = key => key === cmd ? Promise.resolve(JSON.stringify({ok:true,value:[]})) : original(key);
    await page.reload();
    assert.equal(page[field].length,0);
    assert.equal(page.error,'');
    nativeHost.invokeAsync = original;
  }
  assert.doesNotMatch(source,/index < this\.filtered\(\)\.length/);
  {
    const page = makePage('StylePage');
    const original = nativeHost.invokeAsync;
    const snapshot = value => key => key === 'get_settings_snapshot' ?
      Promise.resolve(JSON.stringify({ok:true,value})) : original(key);
    try {
      await page.reload();
      for (const value of [{}, {preferences:null}, {preferences:[]}, {preferences:'bad'},
        ...[false,0,null,{},[]].map(activeStylePackId=>({preferences:{activeStylePackId}}))]) {
        nativeHost.invokeAsync = snapshot(value);
        await page.reload();
        assert.equal(page.active,'s1','malformed settings must not replace the current style');
        assert.equal(page.packs[0].id,'s1');assert.equal(page.loading,false);assert.match(page.error,/重试/);
      }
      for (const preferences of [{},{activeStylePackId:''},{activeStylePackId:'s2'}]) {
        nativeHost.invokeAsync = snapshot({preferences});
        await page.reload();
        assert.equal(page.active,preferences.activeStylePackId ?? '');assert.equal(page.error,'');
      }
    } finally { nativeHost.invokeAsync = original; }
  }
  const bulk = makePage('VocabPage');
  Object.assign(bulk,{selecting:true,busy:false,source:0,query:'match',selectedIds:[]});
  bulk.entries=Array.from({length:10000},(_,i)=>({id:String(i),phrase:i%2?'match':'other'}));
  let scans=0; const filterBulk=bulk.filtered.bind(bulk);
  bulk.filtered=()=>{scans++;return filterBulk();};
  bulk.toggleAll(); assert.equal(scans,1); assert.equal(bulk.selectedIds.length,5000);
  assert.ok(bulk.selectedIds.every(id=>Number(id)%2===1));
  const firstIndex = bulk.selectionIndex();
  for (const entry of bulk.entries) {
    assert.equal(bulk.selectionIndex() === firstIndex,true);
    assert.equal(firstIndex.has(entry.id),Number(entry.id)%2===1);
  }
  bulk.toggleAll(); assert.equal(scans,2); assert.equal(bulk.selectedIds.length,0);
  assert.equal(bulk.selectionIndex().size,0);
  bulk.selectedIds=['1']; assert.ok(bulk.selectionIndex().has('1'));
  bulk.selectedIds=['3']; assert.ok(!bulk.selectionIndex().has('1') && bulk.selectionIndex().has('3'));
  bulk.exitSelection(); assert.equal(bulk.selectionIndex().size,0);
  assert.doesNotMatch(source,/this\.selectedIds\.(push|pop|splice|shift|unshift|sort|reverse|fill)\(/);
  bulk.query='not present'; assert.equal(bulk.allSelected(),false);
  for (const [name, field, cmd] of [['StylePage', 'packs', 'get_settings_snapshot'], ['VocabPage', 'entries', 'list_vocab_presets']]) {
    mode = 'ok';
    const page = makePage(name);
    const original = nativeHost.invokeAsync;
    const pending = Promise.withResolvers();
    nativeHost.invokeAsync = key => key === cmd ? pending.promise : original(key);
    const old = page.reload();
    await new Promise(resolve => setImmediate(resolve));
    nativeHost.invokeAsync = original;
    assert.equal(page[field].length, 1, name);
    assert.equal(page.loading, false);
    await page.reload();
    mode = 'err';
    await page.reload();
    pending.resolve(JSON.stringify({ ok: true, value: { preferences: { activeStylePackId: 'old' } } }));
    await old;
    assert.equal(page.error, 'core busy');
    if (field === 'packs') assert.equal(page.active, 's1');
    else assert.ok(page.presets.some(p => p.id === 'custom-1'));
  }
  mode = 'ok';
  for (const [name, cmd, success] of [
    ['StylePage', 'list_style_packs', false], ['StylePage', 'get_settings_snapshot', false],
    ['VocabPage', 'list_vocab', true], ['VocabPage', 'list_vocab', false],
    ['VocabPage', 'list_vocab_presets', false]
  ]) {
    const page = makePage(name);
    const original = nativeHost.invokeAsync;
    const pending = Promise.withResolvers();
    nativeHost.invokeAsync = key => key === cmd ? pending.promise : original(key);
    const loading = page.reload();
    await new Promise(resolve => setImmediate(resolve));
    nativeHost.invokeAsync = original;
    page.error = '创建失败';
    pending.resolve(success ? await original(cmd) : JSON.stringify({ ok: false, error: '读取超时' }));
    await loading;
    assert.equal(page.error, '创建失败');
    await page.reload();
    assert.equal(page.error, '');
  }
  const cached = vocab.presets;
  const originalRead = nativeHost.invokeAsync;
  nativeHost.invokeAsync = key => key === 'list_vocab_presets'
    ? Promise.resolve(JSON.stringify({ ok: false, error: '读取超时' })) : originalRead(key);
  try {
    await vocab.reload();
    assert.equal(vocab.presets, cached);
    assert.equal(vocab.entries[0].phrase, '测试');
    assert.equal(vocab.loading, false);
    assert.match(vocab.error, /预设读取失败/);
  } finally {
    nativeHost.invokeAsync = originalRead;
  }
  await vocab.reload();
  assert.equal(vocab.error, '');
  assert.notEqual(vocab.presets, cached);
  for (const [name, list, detail, field] of [
    ['StylePage', 'list_style_packs', 'get_settings_snapshot', 'packs'],
    ['VocabPage', 'list_vocab', 'list_vocab_presets', 'entries']
  ]) {
    for (const delayed of [list, detail]) {
      for (const fail of [false, true]) {
        const page = makePage(name);
        let finish;
        const waiting = new Promise(resolve => { finish = resolve; });
        const original = nativeHost.invokeAsync;
        let intercepted = false;
        nativeHost.invokeAsync = key => {
          if (key !== delayed || intercepted) return original(key);
          intercepted = true;
          return waiting;
        };
        try {
          const first = page.reload();
          await new Promise(resolve => setImmediate(resolve));
          assert.equal(intercepted, true, delayed);
          await page.reload();
          const latest = page[field];
          const settings = page.presets ?? page.active;
          const value = delayed === list ? [{id: 'old'}] :
            name === 'StylePage' ? {preferences: {activeStylePackId: 'old'}} : {custom: []};
          finish(JSON.stringify(fail ? {ok: false, error: 'stale'} : {ok: true, value}));
          await first;
          assert.equal(page[field], latest);
          assert.equal(page.presets ?? page.active, settings);
          assert.equal(page.error, '');
          assert.equal(page.loading, false);
        } finally {
          nativeHost.invokeAsync = original;
        }
      }
    }
  }
  mode = 'err';
  for (const market of [false, true]) {
    const page = makePage('StylePage');
    page.active = 'old';
    page.installedMarketPack = () => ({ id: 'new', enabled: true });
    if (market) await page.marketPrimaryAction();
    else await page.activate('new');
    assert.equal(page.active, 'new');
    assert.equal(page.error, 'core busy');
    assert.equal(page.busy, false);
  }
  mode = 'ok';
  for (const reopen of [false, true]) {
    const notices = [];
    const page = makePage('StylePage', text => notices.push(text));
    page.installedMarketPack = () => ({ id: 'new', enabled: true });
    let finish;
    page.reload = () => new Promise(resolve => { finish = resolve; });
    const action = page.marketPrimaryAction();
    await new Promise(resolve => setImmediate(resolve));
    page.aboutToDisappear();
    page.viewActive = reopen;
    finish();
    await action;
    assert.deepEqual(notices, []);
    assert.equal(page.busy, false);
  }
  for (const market of [false, true]) {
    for (const fail of [false, true]) {
      const notices = [];
      let settle;
      const pending = new Promise((resolve, reject) => {
        settle = () => fail ? reject(new Error('old failure')) : resolve();
      });
      const page = makePage('StylePage', text => notices.push(text), () => pending);
      page.installedMarketPack = () => ({ id: 'old', enabled: true });
      const action = market ? page.marketPrimaryAction() : page.activate('old');
      page.aboutToDisappear();
      page.viewActive = true;
      page.active = 'current';
      page.error = 'current error';
      settle();
      await action;
      assert.equal(page.active, 'current');
      assert.equal(page.error, 'current error');
      assert.deepEqual(notices, []);
      assert.equal(page.busy, false);
    }
  }
  for (const visit of ['stay', 'leave', 'reopen']) {
    const activated = [];
    let finish;
    const enabled = new Promise(resolve => { finish = resolve; });
    const page = makePage('StylePage', () => {}, async id => activated.push(id), () => enabled);
    page.installedMarketPack = () => ({ id: 's1', enabled: false });
    const action = page.marketPrimaryAction();
    if (visit !== 'stay') page.aboutToDisappear();
    if (visit === 'reopen') page.viewActive = true;
    finish();
    await action;
    assert.deepEqual(activated, visit === 'stay' ? ['s1'] : [], visit);
    assert.equal(page.busy, false);
  }
  const hidden = makePage('StylePage');
  hidden.aboutToDisappear();
  const invoke = nativeHost.invokeAsync;
  let reads = 0;
  mode = 'ok';
  nativeHost.invokeAsync = key => { reads++; return invoke(key); };
  try {
    await hidden.reload();
    assert.equal(reads, 0);
    hidden.viewActive = true;
    await hidden.reload();
    assert.equal(reads, 2);
    assert.equal(hidden.active, 's1');
  } finally {
    nativeHost.invokeAsync = invoke;
  }
  console.log('library loading + portrait single-column checks passed');
})().catch((err) => { console.error(err); process.exit(1); });

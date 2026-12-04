import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';
const read = (name) => readFileSync(new URL('../../harmony/entry/src/main/ets/' + name, import.meta.url), 'utf8');
const source = read('pages/LibraryPages.ets');
const tick = () => new Promise((resolve) => setImmediate(resolve));
function compile(text, globals = {}) {
  const exports = {};
  const clean = text.replace(/^import[\s\S]*?from '[^']+';\n/gm, '').replace(/^@Component\n/gm, '')
    .replace(/@(StorageLink|Watch)\('[^']*'\)\s*/g, '').replace(/@State\s+/g, '');
  const result = ts.transpileModule(clean, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS }, reportDiagnostics: true });
  assert.equal(result.diagnostics.length, 0);
  vm.runInNewContext(result.outputText, { exports, console, ...globals });
  return exports;
}
const remote = (id) => ({ id: String(id), name: '风格' + id, description: '简介', authorLogin: 'author', tags: ['工作'], downloadCount: 5 });
function harness(overrides = {}) {
  const calls = [];
  const timers = new Map();
  let nextTimer = 0;
  const backend = { remote: Array.from({ length: 120 }, (_, index) => remote(index)), local: [], active: '' };
  const api = {
    marketplaceAuthStatus: async () => ({ signedIn: false }),
    marketplace: async (query, sort, limit) => { calls.push(['list', query, sort, limit]); return backend.remote.slice(0, limit); },
    marketplaceDetail: async (id) => { calls.push(['detail', id]); return { ...remote(id), prompt: '真实完整提示词', state: 'published' }; },
    stylePacks: async () => backend.local,
    settings: async () => ({ preferences: { activeStylePackId: backend.active } }),
    installMarketplacePack: async (id) => { calls.push(['install', id]); backend.local = [{ id: 'installed-' + id, enabled: true, originPackId: id, originAuthorLogin: 'author' }]; },
    ...overrides,
  };
  const { StyleEditing } = compile(read('data/StyleEditing.ets'));
  const start = source.indexOf('@Component\nexport struct StylePage');
  const head = source.slice(start, source.indexOf('  build()', start)).replace('export struct StylePage', 'export class StylePage') + '\n}';
  const { StylePage } = compile(head, { Api: api, StyleEditing, Scroller: class {}, notify() {},
    SHEET_CREATE: 'create', SHEET_DETAIL: 'detail', SHEET_MARKET: 'market',
    Layout: { LG: 'lg', XL: 'xl' },
    setTimeout: (callback, delay) => { const id = ++nextTimer; timers.set(id, { callback, delay }); return id; },
    clearTimeout: (id) => timers.delete(id),
  });
  const page = new StylePage(); page.viewActive = true; page.segment = 1;
  return { page, backend, calls, timers };
}

test('market native layout matches compact rows, bottom search and isolated sorting/tag menu', () => {
  const root = source.slice(source.indexOf('  marketRoot()'), source.indexOf('  filterRow()' , source.indexOf('  marketRoot()')));
  assert.match(root, /Refresh\(\{ refreshing: \$\$this\.marketRefreshing/);
  assert.match(root, /onRefreshing\(\(\) => this\.reloadMarket\(\)\)/);
  assert.ok(root.indexOf('this.marketListBody()') < root.indexOf('PinnedSearchBar('));
  assert.match(root, /placeholder: '搜索风格市场…'/);
  assert.match(root, /加载更多/);
  assert.match(root, /onClick\(\(\) => Nav\.back\(\)\)/);
  assert.match(read('components/AppShell.ets'), /Nav\.isSecondary\(this\.route\) && this\.route !== Nav\.MARKET/, 'market owns its single inline back toolbar');
  assert.match(root, /marketCategories\(\)/);
  const card = read('components/library/MarketStyleCard.ets');
  assert.match(card, /minHeight: 92/);
  assert.match(card, /width\(74\)\.height\(32\)/);
  assert.match(card, /this\.active \? '使用中' : \(this\.installed \? '已安装' : '获取'\)/);
  assert.doesNotMatch(card, /SymbolGlyph|Image\(/, 'prototype marketplace rows have no leading placeholder icon');
  const stylesRoot = source.slice(source.indexOf('  stylesRoot()'), source.indexOf('  marketRoot()'));
  assert.doesNotMatch(stylesRoot, /新建风格|设置文字模型|style-market-open/);
  assert.match(stylesRoot, /app\.media\.style_edit/);
  assert.match(stylesRoot, /app\.media\.style_import/);
  assert.match(read('components/library/InstalledStyleCard.ets'), /app\.media\.style_sparkles/);
});

test('load more uses the real limit contract, resets on refresh and never invents offset/cursor', async () => {
  const h = harness(); await h.page.reloadMarket();
  assert.equal(h.page.marketPacks.length, 50); assert.equal(h.page.marketHasMore, true);
  h.page.loadMoreMarket(); await tick();
  assert.equal(h.page.marketPacks.length, 100);
  h.page.loadMoreMarket(); await tick();
  assert.equal(h.page.marketPacks.length, 120); assert.equal(h.page.marketHasMore, false);
  assert.deepEqual(h.calls.filter(([kind]) => kind === 'list').map((row) => row[3]), [50, 100, 150]);
  await h.page.reloadMarket(); assert.equal(h.page.marketLimit, 50);
  const api = read('data/Api.ets');
  const method = api.slice(api.indexOf('  static async marketplace('), api.indexOf('  static async installMarketplacePack('));
  assert.doesNotMatch(method, /offset|cursor/);
  assert.match(method, /limit: bounded/);
});

test('duplicate IDs and server result caps cannot cause duplicate cards or endless more requests', async () => {
  const h = harness({ marketplace: async () => Array.from({ length: 50 }, () => remote('same')) });
  await h.page.reloadMarket(); assert.equal(h.page.marketPacks.length, 1);
  h.page.loadMoreMarket(); await tick();
  assert.equal(h.page.marketPacks.length, 1); assert.equal(h.page.marketHasMore, false);
});

test('search is debounced and old responses cannot replace a later query; tags use actual data only', async () => {
  const pending = new Map();
  const h = harness({ marketplace: (query) => new Promise((resolve) => pending.set(query, resolve)) });
  h.page.onSearchInput('old');
  assert.equal(h.timers.size, 1);
  const oldTimer = [...h.timers.values()][0]; assert.equal(oldTimer.delay, 300); oldTimer.callback(); await tick();
  h.page.onSearchInput('new');
  const timer = [...h.timers.values()].at(-1); timer.callback(); await tick();
  pending.get('new')([{ ...remote('new'), tags: ['真实分类'] }]); await tick();
  pending.get('old')([remote('old')]); await tick();
  assert.equal(h.page.marketQuery, 'new'); assert.equal(h.page.marketPacks[0].id, 'new');
  assert.deepEqual(Array.from(h.page.marketCategories()), ['真实分类']);
  h.page.marketCategory = '不存在'; assert.equal(h.page.visibleMarket().length, 0);
  h.page.marketCategory = ''; assert.equal(h.page.visibleMarket().length, 1);
});

test('installation only refreshes the confirmed local snapshot and keeps market search/list/selection intact', async () => {
  const h = harness(); await h.page.reloadMarket();
  h.page.marketQuery = '我的搜索'; h.page.marketSelectedId = '0';
  const list = h.page.marketPacks;
  await h.page.install('0');
  assert.equal(h.page.marketPacks, list); assert.equal(h.page.marketQuery, '我的搜索'); assert.equal(h.page.marketSelectedId, '0');
  assert.equal(h.page.marketInstalled(remote('0')), true);
  h.page.active = 'installed-0'; assert.equal(h.page.marketActive(remote('0')), true);
  await h.page.install('0'); assert.equal(h.calls.filter(([kind]) => kind === 'install').length, 1);
  assert.equal(h.calls.filter(([kind]) => kind === 'list').length, 1);
});

test('market detail uses real Core prompt and ignores stale detail or abandoned market routes', async () => {
  const pending = new Map();
  const h = harness({ marketplaceDetail: (id) => new Promise((resolve) => pending.set(id, resolve)) });
  h.page.marketPacks = [remote('a'), remote('b')];
  h.page.selectMarketPack('a'); h.page.selectMarketPack('b');
  pending.get('b')({ ...remote('b'), prompt: 'B real prompt', state: 'published' }); await tick();
  pending.get('a')({ ...remote('a'), prompt: 'A stale prompt', state: 'published' }); await tick();
  assert.equal(h.page.marketDetailData.prompt, 'B real prompt');
  h.page.selectMarketPack('a'); h.page.segment = 0; h.page.onStyleSection();
  pending.get('a')({ ...remote('a'), prompt: 'ignored after exit', state: 'published' }); await tick();
  assert.notEqual(h.page.marketDetailData?.prompt, 'ignored after exit');
  assert.equal(h.page.sheetOpen, false);
});

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import { uiTestGlobals } from './harmony-ui-test-globals.mjs';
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
  vm.runInNewContext(result.outputText, { exports, console, ...uiTestGlobals, ...globals });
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
    stylePacks: async () => structuredClone(backend.local),
    activateStylePack: async (id) => { calls.push(['activate', id]); backend.active = id; },
    setStylePackEnabled: async (id, enabled) => { calls.push(['enable', id, enabled]); backend.local.find((pack) => pack.id === id).enabled = enabled; },
    copyText: async (text) => calls.push(['copy', text]),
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
  page.getUIContext = () => ({ getFocusController: () => ({ clearFocus: () => calls.push(['clearFocus']) }) });
  return { page, backend, calls, timers };
}

test('market native layout matches compact rows, bottom search and isolated sorting/tag menu', () => {
  const root = source.slice(source.indexOf('  marketRoot()'), source.indexOf('  filterRow()' , source.indexOf('  marketRoot()')));
  assert.match(root, /Refresh\(\{ refreshing: \$\$this\.marketRefreshing/);
  assert.match(root, /onRefreshing\(\(\) => this\.reloadMarket\(\)\)/);
  assert.ok(root.indexOf('this.marketListBody()') < root.indexOf('MarketSearchBar('));
  assert.match(read('components/library/MarketSearchBar.ets'), /@Prop placeholder: string = '搜索风格市场…'/);
  assert.match(root, /加载更多/);
  assert.doesNotMatch(source.slice(source.indexOf('export struct StylePage')), /按最新|按热度|热门排序|分类筛选/);
  assert.match(source, /private marketSort: string = ''/);
  assert.match(root, /onScrollEdge\(\(edge: Edge\) => \{ if \(edge === Edge.Bottom\) this.loadMoreMarket\(\); \}\)/);
  assert.match(root, /onClick\(\(\) => Nav\.back\(\)\)/);
  assert.match(read('components/AppShell.ets'), /Nav\.isSecondary\(this\.route\) && this\.route !== Nav\.MARKET/, 'market owns its single inline back toolbar');
  assert.doesNotMatch(root, /bindMenu|marketOptions|排序、分类与账户/, 'no extra top-right menu');
  assert.match(root, /Row\(\)\.width\(44\)\.height\(44\)/, 'trailing slot is empty like the prototype');
  const card = read('components/library/MarketStyleCard.ets');
  assert.match(card, /minHeight: 92/);
  assert.match(card, /width\(74\)\.height\(32\)/);
  assert.match(card, /this\.active \? '使用中' : \(this\.installed \? '已安装' : '获取'\)/);
  assert.doesNotMatch(card.slice(0, card.indexOf('.onClick(() => this.onOpen())')), /SymbolGlyph|Image\(/,
    'marketplace rows have no leading placeholder icon');
  assert.match(card, /SymbolGlyph\(symbolOf\(this\.liked \? 'heart_fill' : 'heart'\)\)/);
  const stylesRoot = source.slice(source.indexOf('  stylesRoot()'), source.indexOf('  marketRoot()'));
  assert.doesNotMatch(stylesRoot, /新建风格|设置文字模型|style-market-open/);
  assert.match(stylesRoot, /SymbolGlyph\(symbolOf\('edit'\)\)/);
  assert.match(stylesRoot, /SymbolGlyph\(symbolOf\('download'\)\)/);
  assert.match(read('components/library/InstalledStyleCard.ets'), /SymbolGlyph\(symbolOf\('style'\)\)/);
});

test('market clear cancels a pending query and immediately requests the unfiltered list', () => {
  const h = harness();
  h.page.onSearchInput('学术');
  assert.equal(h.timers.size, 1);
  h.page.marketSearchExpanded = true;
  h.page.closeMarketSearch();
  assert.equal(h.page.marketQuery, ''); assert.equal(h.page.marketSearchExpanded, false);
  assert.equal(h.calls.at(-1)[0], 'clearFocus');
  assert.equal(h.timers.size, 0);
  assert.ok(h.calls.some(call => call[0] === 'list' && call[1] === ''), 'clear requests the complete listing');
});

test('market detail is a retained mobile page with summary/content cards and one full-width action', async () => {
  const h = harness(); await h.page.reloadMarket();
  const list = h.page.marketPacks; h.page.marketQuery = '工作';
  h.page.selectMarketPack('0'); await tick();
  assert.equal(h.page.marketView, 'detail'); assert.equal(h.page.sheetOpen, false);
  assert.equal(h.page.marketQuery, '工作'); assert.equal(h.page.marketPacks, list);
  h.page.openMarketContent(1); assert.equal(h.page.marketView, 'content');
  const detail = source.slice(source.indexOf('  marketDetailBody()'), source.indexOf('  marketDetailHeader('));
  assert.match(detail, /Surface\(/); assert.match(detail, /Group\(\)/);
  assert.match(detail, /title: '语音提示词'/); assert.match(detail, /title: '使用示例'/);
  assert.match(detail, /market-detail-primary/); assert.match(detail, /height\(48\)/);
  assert.match(detail, /onTap: \(\) => this.like\(this.marketSelectedId\)/);
  assert.doesNotMatch(detail, /TonalButton|marketDetailData\.prompt/, 'no desktop prompt dump or side-action toolbar');
});

test('primary action transitions only after Core: install → use → current; repeated current use is inert', async () => {
  const h = harness(); await h.page.reloadMarket(); h.page.selectMarketPack('0'); await tick();
  assert.equal(h.page.marketPrimaryLabel(), '下载并安装');
  await h.page.marketPrimaryAction(); assert.equal(h.page.marketPrimaryLabel(), '使用此风格');
  await h.page.marketPrimaryAction(); assert.equal(h.page.marketPrimaryLabel(), '当前使用');
  await h.page.marketPrimaryAction();
  assert.equal(h.calls.filter(([kind]) => kind === 'install').length, 1);
  assert.equal(h.calls.filter(([kind]) => kind === 'activate').length, 1);
  const failed = harness({ activateStylePack: async () => { throw new Error('not allowed'); } });
  failed.backend.local = [{ id: 'local', enabled: false, originPackId: '0', originAuthorLogin: 'author' }];
  await failed.page.reloadMarket(); await failed.page.reload(); failed.page.selectMarketPack('0'); await tick();
  await failed.page.marketPrimaryAction();
  assert.equal(failed.page.marketPrimaryLabel(), '使用此风格');
  assert.equal(failed.page.active, ''); assert.match(failed.page.error, /not allowed/);
});

test('content copies real remote prompt/local examples only, and summary survives a late list replacement', async () => {
  const h = harness(); await h.page.reloadMarket(); h.page.selectMarketPack('0'); await tick();
  h.page.marketPacks = [remote('other')];
  assert.equal(h.page.marketDetailName(), '风格0');
  h.page.marketContentTab = 0; await h.page.copyMarketContent();
  assert.deepEqual(h.calls.at(-1), ['copy', '真实完整提示词']);
  h.page.marketContentTab = 1;
  assert.equal(h.page.marketContentText(), '', 'unavailable remote examples are not fabricated');
  const before = h.calls.length; await h.page.copyMarketContent(); assert.equal(h.calls.length, before);
  h.backend.local = [{ id: 'local', enabled: true, originPackId: '0', originAuthorLogin: 'author',
    examples: [{ title: '真实示例', input: '口述原文', output: '真实结果' }] }];
  await h.page.reload(); await h.page.copyMarketContent();
  assert.match(h.calls.at(-1)[1], /口述原文[\s\S]*真实结果/);
});

test('hardware back pops market content/detail/list one level without losing the originating route', () => {
  const storage = new Map([['route', 'market'], ['marketView', 'content'], ['mobileReturn-market', 'vocab']]);
  const { Nav } = compile(read('components/Nav.ets'), {
    AppStorage: { get: (key) => storage.get(key) }, Store: { put: (key, value) => storage.set(key, value) },
  });
  Nav.back(); assert.equal(storage.get('marketView'), 'detail'); assert.equal(storage.get('route'), 'market');
  Nav.back(); assert.equal(storage.get('marketView'), 'list'); assert.equal(storage.get('route'), 'market');
  Nav.back(); assert.equal(storage.get('route'), 'vocab');
});

test('a pending account request cannot delay the public first screen or overwrite a newer generation', async () => {
  let finishAuth;
  const h = harness({ marketplaceAuthStatus: () => new Promise((resolve) => { finishAuth = resolve; }) });
  await h.page.reloadMarket();
  assert.equal(h.page.marketLoading, false);
  assert.equal(h.page.marketLoadedKey, h.page.marketKey('', ''));
  assert.equal(h.page.marketPacks.length, 50);
  h.page.marketGeneration++;
  finishAuth({ signedIn: true });
  await tick();
  assert.equal(h.page.signedIn, false);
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
  assert.equal(h.page.visibleMarket().length, 1);
});

test('returning before debounce reloads a different query and only reuses a successful keyword/sort pair', async () => {
  let fail = false;
  const requests = [];
  const h = harness({ marketplace: async (query, sort) => {
    requests.push([query, sort]);
    if (fail) throw new Error('offline');
    return [remote(query + sort)];
  } });
  const visit = (segment) => { h.page.segment = segment; h.page.onStyleSection(); };
  await h.page.reloadMarket();
  h.page.onSearchInput('  学术  ');
  visit(0);
  assert.equal(h.timers.size, 0);
  visit(1);
  assert.equal(h.page.marketPacks.length, 0, 'old query is not shown during the new fetch');
  await tick();
  assert.equal(h.page.marketPacks[0].id, '学术');
  visit(0); visit(1);
  assert.deepEqual(requests, [['', ''], ['学术', '']]);
  fail = true;
  visit(0); h.page.marketSort = 'downloads'; visit(1); await tick();
  assert.equal(h.page.marketLoadedKey, undefined);
  fail = false;
  visit(0); visit(1); await tick();
  assert.deepEqual(requests.slice(-2), [['学术', 'downloads'], ['学术', 'downloads']]);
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

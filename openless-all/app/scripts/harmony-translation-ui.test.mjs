import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';
const read = (name) => readFileSync(new URL('../../harmony/entry/src/main/ets/' + name, import.meta.url), 'utf8');
function compile(text, globals = {}) {
  const exports = {};
  const clean = text.replace(/^import[\s\S]*?from '[^']+';\n/gm, '').replace(/^@Component\n/gm, '')
    .replace(/@(StorageLink|Watch)\('[^']*'\)\s*/g, '').replace(/@State\s+/g, '');
  const result = ts.transpileModule(clean, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS }, reportDiagnostics: true });
  assert.equal(result.diagnostics.length, 0);
  vm.runInNewContext(result.outputText, { exports, console, ...globals });
  return exports;
}

test('Dock indicator maps secondary routes to their return tab and uses 340ms primary-switch timing', () => {
  const dock = read('components/ProductNavigation.ets');
  const start = dock.indexOf('  private activeIndex()');
  const method = dock.slice(start, dock.indexOf('  private primaryActive(', start));
  const { Dock } = compile('export class Dock { ' + method + ' }', {
    Nav: { DOCK_MAIN: ['overview', 'vocab', 'style', 'settings'],
      isSecondary: (route) => ['settings-models', 'market', 'translation', 'history'].includes(route),
      backTarget: (route) => ({ 'settings-models': 'settings', market: 'vocab', translation: 'overview', history: 'settings' }[route]),
      rootOf: (route) => ({ 'settings-models': 'settings', market: 'style', translation: 'style', history: 'overview' }[route] ?? route) },
  });
  const page = new Dock();
  for (const [route, index] of [['overview', 0], ['vocab', 1], ['style', 2], ['settings', 3],
    ['settings-models', 3], ['market', 1], ['translation', 0], ['history', 3]]) {
    page.route = route;
    assert.equal(page.activeIndex(), index, route);
  }
  assert.match(dock, /selected: this\.activeIndex\(\)/);
  assert.match(dock, /private primaryActive\(id: string\): boolean \{\s*return Nav\.rootOf\(this\.route\) === id;/);
  assert.match(read('common/Theme.ets'), /static readonly indicator: number = 340;/);
  const thumb = read('components/Kit.ets');
  assert.match(thumb, /Motion\.indicator/);
  assert.match(thumb, /animateTo\(\{ duration: Motion\.indicator/);
  assert.doesNotMatch(dock, /indexOf\(this\.route\)/, 'secondary routes must not become -1');
});

test('market keeps list errors separate from local style errors and tolerates auth-status failure', async () => {
  const source = read('pages/LibraryPages.ets');
  const start = source.indexOf('  private async reloadMarket(');
  const end = source.indexOf('  private loadMoreMarket()', start);
  const method = source.slice(start, end);
  const calls = [];
  const Api = {
    marketplaceAuthStatus: async () => { throw new Error('auth unavailable'); },
    marketplace: async () => { calls.push('list'); return [{ id: 'a', name: 'A', description: '', authorLogin: 'x', tags: [], downloadCount: 0, likeCount: 0 }]; },
  };
  const { Page } = compile('export class Page { marketSearchTimer = -1; ' + method + '\n}', { Api });
  const page = new Page();
  page.viewActive = true; page.marketGeneration = 0; page.marketPacks = []; page.marketLimit = 50;
  page.marketQuery = ''; page.marketSort = 'popular'; page.loginBusy = false; page.error = 'local style failure';
  page.marketError = '';
  await page.reloadMarket();
  assert.equal(calls.length, 1);
  assert.equal(page.marketError, '', 'auth status failure must not fake a market network error');
  assert.equal(page.error, 'local style failure', 'local error remains independent');
  assert.equal(page.marketPacks.length, 1);
  assert.doesNotMatch(source.slice(source.indexOf('  marketListRoot()'), source.indexOf('  marketDetailBody()')), /this\.error\.length/);
  assert.doesNotMatch(source.slice(source.indexOf('  marketListRoot()'), source.indexOf('  marketDetailBody()')), /bindMenu|marketOptions/, 'extra top-right menu removed');
});

test('translation filters the shortlist and add-language catalogue independently and clears both', () => {
  const source = read('pages/ToolPages.ets');
  const helpers = source.slice(source.indexOf('  private visibleLanguages()'), source.indexOf('  build()'));
  const { Page } = compile('export class Page { ' + helpers + '\n}');
  const page = new Page();
  page.config = { catalog: [{ nativeName: '日本語', code: 'ja' }, { nativeName: 'English', code: 'en' },
    { nativeName: 'Deutsch', code: 'de' }] };
  page.targets = ['日本語', 'English'];
  page.query = ' JA '; page.pickerQuery = 'deut';
  page.getUIContext = () => ({ getFocusController: () => ({ clearFocus() {} }) });
  assert.deepEqual(Array.from(page.visibleLanguages()), ['日本語']);
  assert.deepEqual(Array.from(page.visibleCatalog(), x => x.code), ['de']);
  page.closeSearch();
  assert.deepEqual(Array.from(page.visibleLanguages()), page.targets);
  assert.equal(page.visibleCatalog().length, 1);
  page.pickerQuery = '';
  assert.equal(page.visibleCatalog().length, 3);
  assert.match(source, /placeholder: '搜索目标语言…', value: \$query/);
  assert.match(source, /value: \$pickerQuery, placeholder: '搜索可添加的语言…'/);
  assert.match(source, /onPickerDisappear\(\): void \{\s*this\.pickerOpen = false;\s*this\.pickerQuery = ''/);
});

test('translation page follows mobile target-language list, output config and bottom search', () => {
  const source = read('pages/ToolPages.ets');
  const start = source.indexOf('@Component\nexport struct TranslationPage');
  const page = source.slice(start, source.indexOf('@Component\nexport struct QaPage'));
  assert.match(page, /MarketSearchBar\(\{ placeholder: '搜索目标语言…'/);
  assert.ok(page.indexOf('Group({ radius: 24 })') < page.indexOf('MarketSearchBar('));
  assert.match(page, /Text\('默认输出语言'\)/);
  assert.match(page, /ForEach\(this\.visibleLanguages\(\)/);
  assert.match(page, /symbolOf\('check'\)/);
  assert.match(page, /Text\('翻译模型'\)/);
  assert.match(page, /Text\(this\.modelStatus\)\.fontSize\(Type\.body\)/);
  assert.match(page, /onClick\(\(\) => Nav\.go\(Nav\.CREDENTIALS\)\)/);
  assert.doesNotMatch(page, /文字处理渠道|配置文字模型|未验证模型的目标语言支持/);
  assert.doesNotMatch(page, /当前翻译配置|启用翻译目标/);
  assert.match(page, /SymbolGlyph\(symbolOf\('edit'\)\)/);
  assert.match(read('components/Icons.ets'), /id === 'edit'\) return \$r\('sys.symbol.square_and_pencil'\)/);
  for (const mode of ['base', 'dark']) {
    const svg = readFileSync(new URL('../../harmony/entry/src/main/resources/' + mode + '/media/style_edit.svg', import.meta.url), 'utf8');
    assert.match(svg, /data-l="pencil"/); assert.match(svg, /<path/); assert.doesNotMatch(svg, /<circle/);
  }
  assert.match(page, /id\('translation-edit'\)/);
  assert.match(page, /onClick\(\(\) => this.toggleEditing\(\)\)/);
  assert.doesNotMatch(page, /bindMenu|translation-more/);
  assert.match(page, /id\('translation-default-language'\)/);
  assert.match(page, /bindSheet\(\$\$this.pickerOpen/);
  assert.match(page, /id\('translation-add-language'\)/);
  assert.match(page, /onClick\(\(\) => this.openPicker\(\)\)/);
  assert.match(page, /Api.saveTranslationTarget\(target, revision\)/);
  assert.doesNotMatch(page, /setDefaultPolishMode|writePolishMode/);
  assert.doesNotMatch(page, /tryCard\(|resultCard\(|usageCard\(/, 'remove desktop trial/result cards');
  assert.doesNotMatch(page, /\/translationEnabled/, 'do not invent a backend field');
});

test('market first load shows native progress and reports the original failure without a UI retry', async () => {
  const source = read('pages/LibraryPages.ets');
  const start = source.indexOf('  private async reloadMarket(');
  const end = source.indexOf('  private loadMoreMarket()', start);
  const method = source.slice(start, end);
  const timers = new Map(); let nextTimer = 0; let attempts = 0;
  const Api = {
    marketplace: async () => {
      attempts++;
      if (attempts === 1) throw new Error('transient');
      return [{ id: 'a', name: 'A', description: '', authorLogin: 'x', tags: [], downloadCount: 0, likeCount: 0 }];
    },
    marketplaceAuthStatus: async () => ({ signedIn: false }),
  };
  const { Page } = compile('export class Page { marketSearchTimer = -1; ' + method + '\n}', {
    Api, setTimeout: (callback, delay) => { const id = ++nextTimer; timers.set(id, { callback, delay }); return id; },
    clearTimeout: (id) => timers.delete(id),
  });
  const page = new Page(); page.viewActive = true; page.marketPacks = []; page.marketQuery = ''; page.marketSort = 'popular';
  page.marketLimit = 50; page.marketGeneration = 0; page.loginBusy = false; page.marketError = '';
  page.marketLoading = false;
  await page.reloadMarket();
  assert.match(page.marketError, /transient/); assert.equal(timers.size, 0);
  assert.equal(page.marketLoading, false);
  await page.reloadMarket();
  assert.equal(attempts, 2); assert.equal(page.marketPacks.length, 1);
  assert.equal(page.marketError, ''); assert.equal(page.marketLoading, false);

  const badApi = { marketplace: async () => { throw new Error('offline'); }, marketplaceAuthStatus: async () => ({ signedIn: false }) };
  const { Page: Bad } = compile('export class Page { marketSearchTimer = -1; ' + method + '\n}', {
    Api: badApi, setTimeout: (callback, delay) => { const id = ++nextTimer; timers.set(id, { callback, delay }); return id; },
    clearTimeout: (id) => timers.delete(id),
  });
  const bad = new Bad(); bad.viewActive = true; bad.marketPacks = []; bad.marketQuery = ''; bad.marketSort = 'popular';
  bad.marketLimit = 50; bad.marketGeneration = 0; bad.loginBusy = false; bad.marketError = '';
  await bad.reloadMarket();
  assert.equal(timers.size, 0);
  assert.match(bad.marketError, /offline/); assert.equal(bad.marketLoading, false);
  const list = source.slice(source.indexOf('  marketListBody()'), source.indexOf('  marketDetailBody()'));
  assert.match(list, /LoadingProgress\(\)/); assert.match(list, /正在加载风格市场/); assert.doesNotMatch(list, /正在重新连接/);
  assert.doesNotMatch(list, /Skeleton\(/, 'first load no longer looks like an error placeholder');
  const header = source.slice(source.indexOf('  marketListRoot()'), source.indexOf('  marketListBody()'));
  assert.doesNotMatch(header, /bindMenu|marketOptions|symbolOf\('more'\)/, 'no extra top-right entry');
});

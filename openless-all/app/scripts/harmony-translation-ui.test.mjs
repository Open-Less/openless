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
  const start = source.indexOf('  private marketKey(');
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
  // Real-source slice: languageMatches() references LANGUAGE_ALIASES, defined
  // outside TranslationPage (with its LanguageAliasEntry interface) in ToolPages.ets.
  const aliasStart = source.indexOf('interface LanguageAliasEntry');
  const aliasEnd = source.indexOf('/** One dictation result', aliasStart);
  assert.ok(aliasStart >= 0 && aliasEnd > aliasStart, 'LANGUAGE_ALIASES slice must exist in ToolPages.ets');
  const aliases = source.slice(aliasStart, aliasEnd);
  // Environment globals for the sliced helpers: setSearchExpanded calls
  // getUIContext().animateTo({curve: curves.cubicBezierCurve(...)}, cb) — ArkUI
  // runs the completion callback, so the stub executes it. Nav releases the picker.
  // onPickerDisappear is outside this slice, so Nav also needs ownsOverlay-free release only.
  const { Page } = compile(aliases + '\nexport class Page { ' + helpers + '\n}', {
    curves: { cubicBezierCurve: (...args) => ({ args }) },
    Nav: { releaseOverlay: () => {} },
  });
  const page = new Page();
  page.config = { catalog: [{ nativeName: '日本語', code: 'ja' }, { nativeName: 'English', code: 'en' },
    { nativeName: 'Deutsch', code: 'de' }, { nativeName: '简体中文', code: 'zh-Hans' },
    { nativeName: '한국어', code: 'ko' }, { nativeName: 'Français', code: 'fr' }] };
  page.targets = ['日本語', 'English', '简体中文'];
  page.query = ' JA '; page.pickerQuery = 'deut';
  page.getUIContext = () => ({ animateTo: (_opts, cb) => cb(), getFocusController: () => ({ clearFocus() {} }) });
  assert.deepEqual(Array.from(page.visibleLanguages()), ['日本語']);
  assert.deepEqual(Array.from(page.visibleCatalog(), x => x.code), ['de']);
  page.closeSearch();
  assert.deepEqual(Array.from(page.visibleLanguages()), page.targets);
  assert.equal(page.visibleCatalog().length, 1);
  page.pickerQuery = '';
  assert.equal(page.visibleCatalog().length, 6);
  // Chinese/English aliases from the real LANGUAGE_ALIASES table (zh -> primary subtag of zh-Hans):
  // search the shortlist (query) and the add-language catalogue (pickerQuery) independently.
  page.query = '中文';
  assert.deepEqual(Array.from(page.visibleLanguages()), ['简体中文'], 'Chinese alias 中文 matches zh-Hans shortlist entry');
  page.pickerQuery = 'chinese';
  assert.deepEqual(Array.from(page.visibleCatalog(), x => x.code), ['zh-Hans'], 'English alias chinese matches zh-Hans catalogue entry');
  page.query = '英语'; page.pickerQuery = 'german';
  assert.deepEqual(Array.from(page.visibleLanguages()), ['English'], 'Chinese alias 英语 matches en shortlist entry');
  assert.deepEqual(Array.from(page.visibleCatalog(), x => x.code), ['de'], 'English alias german matches de catalogue entry');
  page.query = ''; page.pickerQuery = '';
  assert.deepEqual(Array.from(page.visibleLanguages()), page.targets);
  assert.equal(page.visibleCatalog().length, 6);
  // Independent clearing (old assertions preserved): closeSearch clears only the
  // shortlist query; pickerQuery clears only on picker disappear/cancel (see below).
  page.query = ' JA '; page.pickerQuery = 'deut';
  page.closeSearch();
  assert.equal(page.query, '');
  assert.equal(page.pickerQuery, 'deut', 'closeSearch must not clear pickerQuery');
  assert.deepEqual(Array.from(page.visibleCatalog(), x => x.code), ['de']);
  assert.match(source, /placeholder: '搜索目标语言…', value: \$query/);
  // Kit.SearchField is a @Prop value + onInput callback (Kit.ets: @Prop value;
  // onInput: (value: string) => void), so the real call is `value: this.pickerQuery`
  // with an onInput assignment — never the invalid $pickerQuery two-way binding.
  assert.match(source, /SearchField\(\{ value: this\.pickerQuery, placeholder: '搜索可添加的语言…',\s*onInput: \(value: string\) => \{ this\.pickerQuery = value; \} \}\)/);
  assert.doesNotMatch(source, /\$pickerQuery/, 'SearchField value is a Prop, not a $$ binding');
  assert.match(source, /onPickerDisappear\(\): void \{\s*this\.pickerOpen = false;\s*this\.pickerQuery = ''/);
  assert.match(source, /cancelPicker\(\): void \{[\s\S]*?this\.pickerOpen = false;\s*this\.pickerQuery = '';/);
  assert.match(source, /private openPicker\(clear: boolean = false\): void \{[\s\S]*?this\.pickerQuery = '';/);
});

test('translation page follows mobile target-language list, output config and bottom search', () => {
  const source = read('pages/ToolPages.ets');
  const start = source.indexOf('@Component\nexport struct TranslationPage');
  const page = source.slice(start, source.indexOf('@Component\nexport struct QaPage'));
  assert.match(page, /MarketSearchBar\(\{ placeholder: '搜索目标语言…'/);
  // Group container now uses the sky fill variant; still precedes the bottom search.
  assert.ok(page.indexOf("Group({ fill: 'sky'") < page.indexOf('MarketSearchBar('));
  assert.match(page, /Text\('默认输出语言'\)/);
  assert.match(page, /ForEach\(this\.visibleLanguages\(\)/);
  // Selected rows now render the shared CheckMark component (Kit) instead of a raw glyph.
  assert.match(page, /CheckMark\(/);
  assert.match(page, /Text\('翻译模型'\)/);
  assert.match(page, /Text\(this\.modelStatus\)\.fontSize\(Type\.body\)/);
  // Translation model row now opens the developer/advanced settings screen.
  assert.match(page, /Nav\.go\('settings-advanced'\)/);
  assert.doesNotMatch(page, /文字处理渠道|配置文字模型|未验证模型的目标语言支持/);
  assert.doesNotMatch(page, /当前翻译配置|启用翻译目标/);
  // Edit affordance is now the bundled edit_pencil / translation_close images.
  assert.match(page, /app\.media\.edit_pencil/);
  assert.match(page, /app\.media\.translation_close/);
  assert.match(read('components/Icons.ets'), /id === 'edit'\) return \$r\('sys.symbol.square_and_pencil'\)/);
  for (const mode of ['base', 'dark']) {
    const svg = readFileSync(new URL('../../harmony/entry/src/main/resources/' + mode + '/media/style_edit.svg', import.meta.url), 'utf8');
    assert.match(svg, /<path/); assert.doesNotMatch(svg, /<circle/); assert.match(svg, /stroke-width="1\.85"/);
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
  const start = source.indexOf('  private marketKey(');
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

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
const tick = () => new Promise((resolve) => setImmediate(resolve));

test('Dock indicator maps every secondary route to its owning root and uses 340ms spring timing', () => {
  const dock = read('components/ProductNavigation.ets');
  const start = dock.indexOf('  private activeIndex()');
  const method = dock.slice(start, dock.indexOf('  private primaryActive(', start));
  const { Dock } = compile('export class Dock { ' + method + ' }', {
    Nav: { DOCK_MAIN: ['overview', 'vocab', 'style', 'settings'],
      rootOf: (route) => ({ 'settings-models': 'settings', market: 'style', translation: 'style', history: 'overview' }[route] ?? route) },
  });
  const page = new Dock();
  for (const [route, index] of [['overview', 0], ['vocab', 1], ['style', 2], ['settings', 3],
    ['settings-models', 3], ['market', 2], ['translation', 2], ['history', 0]]) {
    page.route = route;
    assert.equal(page.activeIndex(), index, route);
  }
  assert.match(dock, /selected: this\.activeIndex\(\)/);
  assert.match(dock, /private primaryActive\(id: string\): boolean \{\s*return Nav\.rootOf\(this\.route\) === id;/);
  assert.match(read('common/Theme.ets'), /static readonly indicator: number = 340;/);
  const thumb = read('components/Kit.ets');
  assert.match(thumb, /Motion\.indicator/);
  assert.match(thumb, /this\.reduceMotion \? 0 : Motion\.indicator/);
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
  assert.doesNotMatch(source.slice(source.indexOf('  marketListRoot()'), source.indexOf('  marketOptions()')), /this\.error\.length/);
  assert.doesNotMatch(source.slice(source.indexOf('  marketOptions()'), source.indexOf('  filterRow()')), /content: '刷新'/, 'extra refresh option removed');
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
  assert.match(page, /title: '翻译模型'/);
  assert.match(page, /SectionTitle\(\{ title: '当前翻译配置'/);
  assert.match(page, /writeString\('\/translationTargetLanguage', language\)/);
  assert.match(page, /this\.writePolishMode\(MODES\[index\]\)/);
  assert.doesNotMatch(page, /tryCard\(|resultCard\(|usageCard\(/, 'remove desktop trial/result cards');
  assert.doesNotMatch(page, /\/translationEnabled/, 'do not invent a backend field');
});

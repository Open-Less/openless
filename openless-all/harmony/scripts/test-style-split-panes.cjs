const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const ts = require('typescript');

const etsRoot = path.join(__dirname, '../entry/src/main/ets');
const source = fs.readFileSync(path.join(etsRoot, 'pages/library/StylePage.ets'), 'utf8');
const helperSource = fs.readFileSync(path.join(etsRoot, 'common/AdaptivePanes.ets'), 'utf8');
const compile = (text) => ts.transpileModule(text, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } }).outputText;
const evaluate = (js, params) => {
  const exp = {};
  new Function('exports', ...Object.keys(params), js)(exp, ...Object.values(params));
  return exp;
};
const { AdaptivePanes } = evaluate(compile(helperSource), {});

const rootBlock = source.slice(source.indexOf('  stylesRoot()'), source.indexOf('  marketRoot()'));
assert.match(source, /@StorageLink\('foldHalf'\) foldHalf: boolean = false;/);
assert.match(source, /AdaptivePanes\.directory\(this\.stylesPageWidth, this\.foldHalf\)/);
assert.match(rootBlock, /Row\(\{ space: 24 \}\)/, 'split columns keep the 24vp gutter');
assert.match(rootBlock, /this\.stylesDirectoryWidth\(\)/);
assert.match(rootBlock, /id\('installed-style-split'\)/);
assert.match(rootBlock, /id\('installed-style-detail-pane'\)/);
assert.match(rootBlock, /id\('installed-style-list'\)/, 'narrow single-column branch retained');
assert.match(rootBlock, /onAreaChange\(/, 'measures shell width excluding rail');

const start = source.indexOf('@Component\nexport struct StylePage');
const head = source.slice(start, source.indexOf('  build()', start))
  .replace('export struct StylePage', 'export class StylePage')
  .replace(/^@Component\n/gm, '')
  .replace(/@(StorageLink|Watch)\('[^']*'\)\s*/g, '')
  .replace(/@State\s+/g, '') + '\n}';
const sandbox = {
  Scroller: class {}, AdaptivePanes,
  Layout: { LG: 'lg', XL: 'xl' }, Nav: { acquireOverlay() {}, releaseOverlay() {}, ownsOverlay() { return false; } },
  LoginSession: { resume() {} }, LoginSnapshot: class { constructor() { this.busy=false; this.code=''; this.message=''; this.login=''; } }, Api: {}, StyleEditing: {}, notify() {},
  SHEET_CREATE: 'create', SHEET_DETAIL: 'detail', SHEET_EDIT: 'edit',
  SHEET_CONFIRM: 'confirm', SHEET_MARKET: 'market', SHEET_STYLE_CONTENT: 'style-content'
};
const { StylePage } = evaluate(compile(head), sandbox);
const page = new StylePage();
page.packs = [{ id: 'p1', name: '商务', kind: 'custom', enabled: true, prompt: 'Prompt' }];

// Narrow window: single column + detail sheet, editing state preserved.
page.stylesPageWidth = 600;
assert.equal(page.stylesDirectoryWidth(), 0);
assert.equal(page.isWide(), false);
page.stylesEditing = true;
page.selectPack('p1');
assert.equal(page.selectedId, 'p1');
assert.equal(page.sheetOpen, true);
assert.equal(page.stylesEditing, true);

// Wide window: directory split with inline detail pane, no sheet.
page.sheetOpen = false;
page.phoneLayout = false; page.bp = 'lg'; page.stylesPageWidth = 900;
const expectedDir = AdaptivePanes.directory(900, false);
assert.ok(expectedDir > 0);
assert.equal(page.stylesDirectoryWidth(), expectedDir);
assert.equal(page.isWide(), true);
page.selectPack('p1');
assert.equal(page.sheetOpen, false);
assert.equal(page.selectedId, 'p1');
assert.equal(page.stylesEditing, true);

// Half-fold: directory() reserves right half for detail; narrow half-fold falls back.
page.stylesPageWidth = 1000;
page.foldHalf = true;
const halfDir = page.stylesDirectoryWidth();
assert.equal(halfDir, AdaptivePanes.directory(1000, true));
assert.ok(halfDir < (1000 + AdaptivePanes.RAIL) / 2 && halfDir + 24 > (1000 + AdaptivePanes.RAIL) / 2, 'columns sit on either side of the crease');
page.stylesPageWidth = 650;
assert.equal(page.stylesDirectoryWidth(), 0);
assert.equal(page.isWide(), false);
page.selectPack('p1');
assert.equal(page.sheetOpen, true);
assert.equal(page.stylesEditing, true);

console.log('style split panes: narrow/half-fold fallback, 24vp gutter, and editing state preservation OK');
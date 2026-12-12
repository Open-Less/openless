import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import vm from 'node:vm';
import { uiTestGlobals, navigationGlobals } from './harmony-ui-test-globals.mjs';
import ts from 'typescript';

const root = new URL('../../harmony/entry/src/main/ets/', import.meta.url);
const read = (path) => readFileSync(new URL(path, root), 'utf8');
function method(source, name) {
  const syncStart = source.indexOf('  private ' + name + '(');
  const start = syncStart >= 0 ? syncStart : source.indexOf('  private async ' + name + '(');
  assert.ok(start >= 0, name);
  const open = source.indexOf('{', start);
  let depth = 1;
  let end = open + 1;
  while (depth && end < source.length) {
    if (source[end] === '{') depth++;
    if (source[end] === '}') depth--;
    end++;
  }
  return source.slice(start, end);
}
function compile(source, globals = {}) {
  const exports = {};
  vm.runInNewContext(ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText, { exports, ...uiTestGlobals, ...navigationGlobals(globals.Store, globals.AppStorage), ...globals });
  return exports;
}

test('history document uses the sole shell back bar and pops its ID before the route', () => {
  const state = new Map([['route', 'overview']]);
  const { Nav } = compile(read('components/Nav.ets').replace(/^import .*;\n/gm, ''), {
    AppStorage: { get: key => state.get(key) }, Store: { put: (key, value) => state.set(key, value) },
  });
  const shell = read('components/AppShell.ets');
  const { Shell } = compile('export class Shell {' + method(shell, 'backLabel') + '}', { Nav });
  Nav.go(Nav.STYLE); Nav.go(Nav.HISTORY); state.set('detailId', 'record-A');
  const view = new Shell(); view.route = Nav.HISTORY; view.detailId = 'record-A';
  assert.equal(view.backLabel(), Nav.label(Nav.HISTORY));
  assert.equal(Nav.back(), true); assert.equal(state.get('detailId'), '');
  assert.equal(state.get('route'), Nav.HISTORY, 'back from document must preserve the history list');
  view.detailId = ''; assert.equal(view.backLabel(), Nav.label(Nav.STYLE));
  assert.equal(Nav.back(), true); assert.equal(state.get('route'), Nav.STYLE);
  assert.equal((shell.match(/PageBackBar\(\{/g) ?? []).length, 1);
  assert.match(shell, /PageBackBar\(\{ label: this\.backLabel\(\), onTap: \(\) => Nav\.back\(\)/);
  const detail = read('components/history/HistoryDetail.ets');
  assert.doesNotMatch(detail, /PageBackBar\(|symbolOf\('chevron_left'\)/);
  assert.doesNotMatch(detail, /expandSafeArea|safeAreaPadding|systemTopVp/, 'no second system inset');
  assert.match(read('components/Kit.ets'), /SymbolGlyph\(symbolOf\('chevron_left'\)\)/, 'reuse the canonical secondary-page glyph');
});

test('language tiles preserve rounded borders and masks for both selected states', () => {
  const tools = read('pages/ToolPages.ets');
  const picker = tools.slice(tools.indexOf('  languagePicker()'), tools.indexOf('@Component\nexport struct QaPage'));
  for (const radius of [11, 16]) {
    assert.match(picker, new RegExp(String.raw`border\(\{ width: 1, radius: ${radius},[^\n]+\}\)\s*\.clip\(true\)`));
  }
  assert.match(picker, /GridItem\(\)[\s\S]*\}\.borderRadius\(16\)\.clip\(true\)/);
  assert.match(picker, /padding\(16\)\.borderRadius\(28\)\.clip\(true\)/);
  assert.match(picker, /height\(54\)/);
  assert.match(picker, /width\(22\)\.height\(22\)/);
});

test('final DESIGN_SPEC maps four stable roots and all global menu tasks to native navigation', () => {
  const state = new Map([['route', 'overview']]);
  const { Nav } = compile(read('components/Nav.ets').replace(/^import .*;\n/gm, ''), {
    AppStorage: { get: (key) => state.get(key) },
    Store: { put: (key, value) => state.set(key, value) },
  });
  assert.deepEqual(Array.from(Nav.DOCK_MAIN), ['overview', 'vocab', 'style', 'settings']);
  for (const origin of Nav.DOCK_MAIN) {
    for (const destination of [Nav.HISTORY, Nav.TRANSLATION, Nav.MARKET]) {
      Nav.go(origin);
      Nav.go(destination);
      assert.equal(Nav.isSecondary(destination), true);
      assert.equal(Nav.backTarget(destination), origin);
      assert.equal(Nav.back(), true);
      assert.equal(state.get('route'), origin);
    }
  }
  Nav.go(Nav.MARKET);
  assert.equal(state.get('styleSection'), 1);
  Nav.openPrimary(Nav.STYLE);
  assert.equal(state.get('styleSection'), 0);
  const navigation = read('components/ProductNavigation.ets');
  assert.match(navigation, /this\.action\('风格市场', Nav\.MARKET\)/);
  assert.doesNotMatch(navigation, /this\.expanded\(\)/);
});

test('secondary tasks, overlays and soft keyboard cannot expose a compact dock', () => {
  const source = read('components/AppShell.ets');
  const { Shell } = compile('export class Shell { ' + method(source, 'dockHidden') + ' }', {
    Nav: { isSecondary: (route) => ['history', 'market', 'translation', 'credentials'].includes(route) },
  });
  const shell = new Shell();
  shell.usesRail = () => false;
  for (const route of ['overview', 'vocab', 'style', 'settings', 'history', 'market', 'translation', 'credentials']) {
    shell.route = route;
    shell.overlayOpen = false;
    shell.keyboardVisible = false;
    assert.equal(shell.dockHidden(), !['overview', 'vocab', 'style', 'settings'].includes(route));
    shell.overlayOpen = true;
    assert.equal(shell.dockHidden(), true);
    shell.overlayOpen = false;
    shell.keyboardVisible = true;
    assert.equal(shell.dockHidden(), true);
  }
});

test('vocabulary validates trimmed case-insensitive duplicates, edit identity and length before IPC', () => {
  const source = read('pages/LibraryPages.ets');
  const { Vocabulary } = compile('export class Vocabulary { ' + method(source, 'phraseError') + ' }');
  const vocab = new Vocabulary();
  vocab.entries = [{ id: 'one', phrase: 'OpenLess' }, { id: 'two', phrase: '鸿蒙' }];
  assert.equal(vocab.phraseError(' openless '), '词条已存在');
  assert.equal(vocab.phraseError('OpenLess', 'one'), '');
  assert.equal(vocab.phraseError('鸿蒙', 'one'), '词条已存在');
  assert.equal(vocab.phraseError(' '), '请输入词条');
  assert.equal(vocab.phraseError('词'.repeat(21)), '词条最多 20 字符');
  assert.equal(vocab.phraseError('新词'), '');
  for (const [name, call] of [['add', 'Api.addVocabulary'], ['saveEditedPhrase', 'Api.updateVocabulary']]) {
    const start = source.indexOf('  private async ' + name + '(');
    const body = source.slice(start, source.indexOf('\n  private ', start + 1));
    assert.ok(body.indexOf('this.phraseError(') < body.indexOf(call));
  }
});

test('vocabulary edit save and inline error both use live validation excluding the edited identity', () => {
  const source = read('pages/LibraryPages.ets');
  const start = source.indexOf('if (this.editingPhrase)');
  const editor = source.slice(start, source.indexOf("Text(this.detailPhrase())", start));
  assert.match(editor, /usable: !this\.busy && this\.phraseError\(this\.editDraft, this\.selectedId\)\.length === 0/);
  assert.match(editor, /if \(this\.phraseError\(this\.editDraft, this\.selectedId\)\.length > 0\)/);
  assert.match(editor, /Text\(this\.phraseError\(this\.editDraft, this\.selectedId\)\)/);
});

test('vocabulary deletion requires native confirmation; cancel, stale selection, repeats and errors are safe', async () => {
  const source = read('pages/LibraryPages.ets');
  const calls = [];
  let finish;
  let fail = false;
  const { Nav } = navigationGlobals();
  const { Vocabulary } = compile('export class Vocabulary { ' +
    ['openConfirmation', 'dismissConfirm', 'acceptConfirm', 'confirmRemoveSelected', 'removeSelected', 'finishRemoval', 'applyConfirmedRemoval']
      .map((name) => method(source, name)).join('\n') + ' }', {
    Nav, Store: { put() {} }, Motion: { base: 340, quick: 160 }, Curve: { EaseInOut: 0, EaseOut: 1 },
    notify: () => {},
    Api: { removeVocabulary: async (id) => {
      calls.push(id);
      if (fail) throw new Error('storage unavailable');
      await new Promise((resolve) => { finish = resolve; });
    } },
  });
  const vocab = new Vocabulary();
  vocab.selectedId = 'one';
  vocab.viewActive = true;
  vocab.entries = [{ id: 'one' }];
  vocab.selectedIds = [];
  vocab.getUIContext = () => ({ animateTo: (options, action) => { action(); options.onFinish?.(); } });
  vocab.busy = false;
  vocab.detailPhrase = () => 'OpenLess';
  vocab.closeSheet = () => calls.push('close');
  vocab.reload = async () => calls.push('reload');
  let dialogs = 0;
  vocab.openConfirmDialog = () => { dialogs++; };
  vocab.confirmController = { close() { Nav.releaseOverlay('vocab-confirm'); } };
  vocab.confirmRemoveSelected();
  assert.equal(calls.length, 0, 'opening the dialog never persists a deletion');
  vocab.confirmRemoveSelected();
  assert.equal(dialogs, 1, 'only one confirmation is shown');
  vocab.dismissConfirm();
  assert.equal(vocab.deleteConfirmOpen, false);
  vocab.confirmRemoveSelected();
  vocab.dismissConfirm();
  assert.equal(calls.length, 0, 'outside/back dismissal does not delete');
  vocab.confirmRemoveSelected();
  vocab.selectedId = 'two';
  vocab.acceptConfirm();
  assert.equal(calls.length, 0, 'confirmation cannot target a different selection');
  vocab.selectedId = 'one';
  vocab.confirmRemoveSelected();
  vocab.acceptConfirm();
  assert.equal(vocab.busy, true);
  vocab.acceptConfirm();
  assert.deepEqual(calls, ['one'], 'busy gate prevents duplicate IPC');
  finish();
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(vocab.busy, false);
  assert.equal(vocab.selectedId, '');
  assert.deepEqual(calls, ['one', 'close']);
  assert.equal(vocab.entries.length, 0, 'confirmed deletion updates without a flickering reload');
  fail = true;
  vocab.selectedId = 'two';
  vocab.confirmRemoveSelected();
  vocab.acceptConfirm();
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(vocab.selectedId, 'two', 'failure keeps the entry selected for retry');
  assert.equal(vocab.busy, false);
  assert.equal(vocab.error, 'storage unavailable');
  assert.match(source, /label: '删除词条'[\s\S]*?onTap: \(\) => \{\s*this\.confirmRemoveSelected\(\)/);
});

test('history rejects inverted calendar dates without silently exchanging endpoints', () => {
  const source = read('pages/HistoryPage.ets');
  const { History } = compile('export class History { ' +
    method(source, 'rangeStart') + method(source, 'rangeEnd') + method(source, 'pickDate') + ' }', {
    notify: () => {},
  });
  const history = new History();
  history.startDate = new Date(2026, 10, 25);
  history.endDate = new Date(2026, 10, 29);
  let dialog;
  history.getUIContext = () => ({ showDatePickerDialog: (options) => { dialog = options; } });
  history.pickDate(true);
  dialog.onDateAccept(new Date(2026, 11, 1));
  assert.equal(history.startDate.getDate(), 25);
  history.pickDate(false);
  dialog.onDateAccept(new Date(2026, 10, 24));
  assert.equal(history.endDate.getDate(), 29);
  history.pickDate(false);
  dialog.onDateAccept(new Date(2026, 10, 30));
  assert.equal(history.endDate.getDate(), 30);
  assert.equal(history.rangeEnd(), new Date(2026, 11, 1).getTime());
});

test('market install refreshes confirmed local badges without reloading the market query or list', () => {
  const source = read('pages/LibraryPages.ets');
  const start = source.indexOf('await Api.installMarketplacePack(id)');
  assert.ok(start > 0);
  const success = source.slice(start, source.indexOf('} catch (error)', start));
  assert.match(success, /await this\.reload\(\)/);
  assert.doesNotMatch(success, /reloadMarket|marketQuery\s*=|marketPacks\s*=/);
  assert.match(source, /MarketSearchBar\(\{ value: \$marketQuery/, 'market pins the native expandable search bar below its scrolling list');
  const history = read('pages/HistoryPage.ets');
  assert.match(history, /this\.listPane\(\)\s*\}\.width\('100%'\)\.layoutWeight\(1\)\.clip\(true\)\s*if \(!this\.selecting\) this\.historySearch\(\)/, 'search stays pinned below the compact list');
  assert.match(history, /\}\s*if \(this\.selecting\) this\.batchActions\(\)/, 'wide and compact layouts share batch actions');
});

test('flat dark App and IME palettes have no blue canvas or raised keyboard shadow', () => {
  const resources = JSON.parse(readFileSync(new URL('../../harmony/entry/src/main/resources/dark/element/color.json', import.meta.url))).color;
  const colors = Object.fromEntries(resources.map(({ name, value }) => [name, value]));
  assert.equal(colors.c_bg, '#000000');
  assert.equal(colors.c_card, '#1C1C1E');
  assert.equal(colors.ime_key_shadow, '#00000000');
  assert.equal(colors.ime_panel_selected, '#3A3A3C');
});

test('API 23 component ancestry forbids Blank under Stack across all native views', () => {
  function walk(directory) {
    return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
      const path = join(directory, entry.name);
      return entry.isDirectory() ? walk(path) : path.endsWith('.ets') ? [path] : [];
    });
  }
  for (const path of walk(root.pathname)) {
    const frames = [];
    const lines = readFileSync(path, 'utf8').replace(/\/\*[\s\S]*?\*\//g, '').split('\n');
    for (const [index, line] of lines.entries()) {
      const code = line.replace(/'(?:\\.|[^'\\])*'|"(?:\\.|[^"\\])*"|\/\/.*$/g, '');
      if (/\bBlank\(/.test(code)) {
        const parent = frames.findLast((frame) => frame !== null);
        assert.notEqual(parent, 'Stack', `${path}:${index + 1}: Blank requires a linear-layout parent`);
      }
      const component = /\b(Stack|Row|Column|Flex|List|Grid|Scroll|Button|Tabs)\s*\(/.exec(code)?.[1] ?? null;
      for (const char of code) {
        if (char === '{') frames.push(component);
        if (char === '}') frames.pop();
      }
    }
  }
});

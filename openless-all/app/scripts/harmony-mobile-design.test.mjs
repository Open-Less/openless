import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';

const root = new URL('../../harmony/entry/src/main/ets/', import.meta.url);
const read = (path) => readFileSync(new URL(path, root), 'utf8');
function method(source, name) {
  const start = source.indexOf('  private ' + name + '(');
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
  }).outputText, { exports, ...globals });
  return exports;
}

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
  assert.match(navigation, /bindMenu\(this\.moreMenu/);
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
  assert.match(source, /this\.segment === 1 && !this\.isWide\(\)/, 'compact market pins search below the list');
  assert.match(read('pages/HistoryPage.ets'), /this\.listPane\(\)\s*Column\(\) \{\s*this\.historySearch\(\)/);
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

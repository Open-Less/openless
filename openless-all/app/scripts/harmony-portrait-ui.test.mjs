import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import { uiTestGlobals, navigationGlobals } from './harmony-ui-test-globals.mjs';
import ts from 'typescript';
const read = (file) => readFileSync(new URL('../../harmony/entry/src/main/ets/' + file, import.meta.url), 'utf8');
function compile(source, globals = {}) {
  const exports = {};
  const clean = source.replace(/^import[\s\S]*?from '[^']+';\n/gm, '').replace(/^@Component\n/gm, '')
    .replace(/@(StorageLink|Watch)\('[^']*'\)\s*/g, '').replace(/@State\s+/g, '');
  const result = ts.transpileModule(clean, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS }, reportDiagnostics: true });
  assert.equal(result.diagnostics.length, 0);
  vm.runInNewContext(result.outputText, { exports, console, ...uiTestGlobals, ...navigationGlobals(globals.Store, globals.AppStorage), ...globals });
  return exports;
}
const overview = read('pages/OverviewPage.ets');
function home(Api) {
  const head = overview.slice(0, overview.indexOf('  build()')).replace('export struct OverviewPage', 'export class OverviewPage') + '\n}';
  const { OverviewPage } = compile(head, { Api });
  const page = new OverviewPage(); page.viewActive = true;
  return page;
}
function vocabulary(Api = {}) {
  const source = read('pages/LibraryPages.ets');
  const start = source.indexOf('@Component\nexport struct VocabPage');
  const head = source.slice(start, source.indexOf('  build()', start)).replace('export struct VocabPage', 'export class VocabPage') + '\n}';
  let page;
  const { VocabPage } = compile(head, {
    Api, SHEET_ADD: 'add', SHEET_DETAIL: 'detail', LEARNED_VOCAB_NOTE: '从手改中自动收集',
    ConfirmDialog: (options) => options,
    CustomDialogController: class {
      constructor(options) { this.options = options; }
      open() { this.visible = true; }
      close() { this.visible = false; this.options.builder.onGone(); }
    },
    DialogAlignment: { Center: 0 }, AppStorage: { get: () => false },
    Motion: { base: 340, quick: 160 }, Curve: { EaseInOut: 0, EaseIn: 1, Friction: 2 },
    Palette: { danger: () => 'red' }, notify() {},
    Store: { put(key, value) { if (key === 'vocabSelecting') page.selecting = value; } },
  });
  page = new VocabPage(); page.viewActive = true;
  page.getUIContext = () => ({ animateTo: (options, action) => { action(); options.onFinish?.(); } });
  page.entries = [{ id: 'one', phrase: 'OpenLess', enabled: true }, { id: 'two', phrase: '鸿蒙', enabled: true }];
  return page;
}
const tick = () => new Promise((resolve) => setImmediate(resolve));

test('portrait home is three native swipe pages, three live metrics and four routed shortcuts', () => {
  assert.match(overview, /Swiper\(\)/);
  assert.match(overview, /autoPlay\(false\)\.loop\(false\)/);
  assert.match(overview, /GridRow\(\{ columns: 2, gutter: 12 \}/);
  assert.match(overview, /this\.heroCarousel\(\)[\s\S]*this\.statistics\(\)[\s\S]*this\.shortcuts\(\)/);
  assert.equal((overview.match(/this\.statistic\('/g) ?? []).length, 3);
  assert.doesNotMatch(overview, /VoiceSessionCard|startDictation|stopDictation|FloatingCapsule|Dashboard/);
  const prefix = overview.slice(0, overview.indexOf('/** Final mobile home')) + '\nexport { HOME_HEROES, HOME_SHORTCUTS };';
  const { HOME_HEROES, HOME_SHORTCUTS } = compile(prefix);
  assert.equal(HOME_HEROES.length, 3);
  assert.deepEqual(Array.from(HOME_SHORTCUTS, (item) => item.title), ['语音设置', '键盘设置', '智能辅助与快捷', '添加键盘']);
  const { Nav } = compile(read('components/Nav.ets'));
  for (const entry of [...HOME_HEROES, ...HOME_SHORTCUTS]) assert.equal(Nav.known(entry.route), true);
});

test('home metrics use Core snapshots and ignore negative/nonfinite values and late reads', async () => {
  let finish;
  const page = home({ activity: () => new Promise((resolve) => { finish = resolve; }), history: async () => [{ id: 'a' }] });
  page.updateMetrics([{ chars: 120, durationMs: 60000 }, { chars: -10, durationMs: NaN }], [{}, {}]);
  assert.equal(page.totalChars, 120); assert.equal(page.totalRecords, 2); assert.equal(page.savedMinutes, 2);
  const pending = page.reload();
  page.aboutToDisappear(); finish([{ chars: 999, durationMs: 0 }]); await pending;
  assert.equal(page.totalChars, 120, 'unmounted home must not accept a late snapshot');
});

test('word tap edits immediately; selection toggles do not open the editor', () => {
  const page = vocabulary();
  page.selectEntry('one');
  assert.equal(page.editingPhrase, true); assert.equal(page.editDraft, 'OpenLess'); assert.equal(page.sheetOpen, true);
  page.sheetOpen = false; page.enterSelection(); page.selectEntry('two');
  assert.equal(page.sheetOpen, false); assert.deepEqual(Array.from(page.selectedIds), ['two']);
  page.toggleAll(); assert.equal(page.allSelected(), true);
  page.toggleAll(); assert.equal(page.selectedIds.length, 0);
  page.exitSelection(); assert.equal(page.selecting, false);
  const source = read('pages/LibraryPages.ets');
  assert.match(source, /\.id\('vocab-more'\)/); assert.match(source, /bindMenu\(this\.vocabularyMenu\)/);
  assert.doesNotMatch(source, /bottomActions\(\)/);
});

test('batch deletion requires native confirmation; cancel and stale selections never persist', async () => {
  const calls = [];
  const page = vocabulary({ removeVocabulary: async (id) => calls.push(id) });
  page.enterSelection(); page.toggleAll(); page.confirmBatchDelete();
  assert.equal(calls.length, 0); page.confirmController.options.builder.onCancel(); assert.equal(page.deleteConfirmOpen, false);
  page.confirmBatchDelete(); page.confirmController.options.cancel(); assert.equal(calls.length, 0);
  page.confirmBatchDelete(); page.toggleSelection('one'); page.acceptConfirm(); await tick();
  assert.equal(calls.length, 0, 'changed selection invalidates the confirmation');
  page.toggleAll(); page.confirmBatchDelete(); page.acceptConfirm(); await tick();
  assert.deepEqual(calls, ['one', 'two']); assert.equal(page.entries.length, 0); assert.equal(page.selecting, false);
});

test('partial batch failure only removes confirmed IDs and retains failed selections for retry', async () => {
  const calls = [];
  let finish;
  const page = vocabulary({ removeVocabulary: async (id) => {
    calls.push(id); if (id === 'one') await new Promise((resolve) => { finish = resolve; });
    else throw new Error('disk full');
  } });
  page.enterSelection(); page.toggleAll();
  const pending = page.removeBatch(['one', 'two']);
  await page.removeBatch(['one', 'two']);
  assert.deepEqual(calls, ['one']); finish(); await pending;
  assert.deepEqual(Array.from(page.entries, (entry) => entry.id), ['two']);
  assert.deepEqual(Array.from(page.selectedIds), ['two']); assert.equal(page.selecting, true); assert.equal(page.busy, false);
  assert.match(page.error, /已删除 1 项.*disk full/);
});

test('dictionary More exposes presets and clear snapshots all IDs, independent of filters', async () => {
  const source = read('pages/LibraryPages.ets');
  const menu = source.slice(source.indexOf('  vocabularyMenu()'), source.indexOf('  selectionFooter()'));
  assert.deepEqual([...menu.matchAll(/MenuItem\(\{ content: '([^']+)'/g)].map((match) => match[1]), ['词库预设', '选择词条', '清空']);
  assert.match(menu, /openSheet\(SHEET_PRESETS\)/);
  const calls = [];
  const page = vocabulary({ removeVocabulary: async (id) => calls.push(id) });
  page.query = 'OpenLess';
  page.confirmClear();
  assert.equal(page.confirmKind, 'all');
  assert.deepEqual(Array.from(page.confirmIds), ['one', 'two']);
  assert.equal(page.confirmController.visible, true);
  page.dismissConfirm();
  assert.equal(calls.length, 0);
  page.confirmClear();
  // A word added after the prompt is not part of the user's confirmed snapshot.
  page.entries.push({ id: 'new', phrase: '保留新词', enabled: true });
  page.confirmController.options.builder.onConfirm();
  await tick();
  assert.deepEqual(calls, ['one', 'two']);
  assert.deepEqual(Array.from(page.entries, (entry) => entry.id), ['new']);
  assert.equal(page.confirmController, undefined, 'native disappearance releases the controller');
  assert.equal(page.deleteConfirmOpen, false);
});

test('custom native confirmation shares geometry, safe default focus and back dismissal for all operations', () => {
  const source = read('components/ConfirmDialog.ets');
  assert.match(source, /@CustomDialog/);
  assert.match(source, /controller\?: CustomDialogController/);
  assert.match(source, /AlertDialog as SystemAlertDialog/);
  assert.match(source, /SystemAlertDialog\(/);
  assert.match(source, /primaryButton: \{ value: '取消', action: \(\) => this\.onCancel\(\)/);
  assert.match(source, /secondaryButton: \{ value: this\.confirmLabel, action: \(\) => this\.onConfirm\(\)/);
  assert.doesNotMatch(source, /borderRadius|\.shadow|Text\(|Button\(/, 'system component owns dialog geometry and focus');
  const vocabularySource = read('pages/LibraryPages.ets').split('@Component\nexport struct CorrectionsPage')[0];
  assert.doesNotMatch(vocabularySource, /showAlertDialog/);
  assert.match(vocabularySource, /customStyle: true/);
  const page = vocabulary();
  page.confirmClear();
  page.onOverlayBack();
  assert.equal(page.deleteConfirmOpen, false);
  assert.equal(page.confirmController, undefined);
});

test('word forms wrap compact content, retain live validation and do not nest expanding detail scrolls', () => {
  const source = read('pages/LibraryPages.ets').split('@Component\nexport struct CorrectionsPage')[0];
  const sheet = source.slice(source.indexOf('  sheetHost()'));
  assert.match(sheet, /height: SheetSize\.FIT_CONTENT/);
  const form = sheet.slice(sheet.indexOf('  sheetBody()'));
  assert.doesNotMatch(form, /SheetSize\.MEDIUM|this\.detailBody\(false\)|Scroll\(\)|layoutWeight\(1\)\s*\.scrollBar/);
  assert.match(sheet, /Scroll\(\)[\s\S]*maxHeight: 320/, 'preset browser is bounded');
  assert.match(sheet, /this\.formError\(\)\.length === 0/);
  assert.match(sheet, /Text\(this\.formError\(\)\)/);
  assert.doesNotMatch(sheet, /备注|draftNote|detailNote/);
  assert.equal((sheet.match(/TextInput\(/g) ?? []).length, 1, 'only the phrase input is visible');
  assert.match(source, /Api\.addVocabulary\(phrase\)/);
});

test('home icons share one stroke system and no surplus text is rendered below statistics', () => {
  const statistics = overview.slice(overview.indexOf('  statistics()'), overview.indexOf('  shortcutIcon('));
  assert.doesNotMatch(statistics, /估算|每分钟|副标题/);
  assert.match(overview, /\.width\(30\)\.height\(30\)/);
  for (const name of ['voice', 'keyboard', 'typing', 'install']) {
    const svg = readFileSync(new URL('../../harmony/entry/src/main/resources/base/media/home_shortcut_' + name + '.svg', import.meta.url), 'utf8');
    assert.match(svg, /viewBox="0 0 24 24"/);
    assert.match(svg, /stroke-width="1\.85"/);
    assert.match(svg, /stroke-linecap="round" stroke-linejoin="round"/);
  }
});

test('light surfaces share soft resource shadows while dark mode has no gray shadow haze', () => {
  const colors = (mode) => Object.fromEntries(JSON.parse(readFileSync(new URL('../../harmony/entry/src/main/resources/' + mode + '/element/color.json', import.meta.url), 'utf8')).color.map(({ name, value }) => [name, value]));
  assert.equal(colors('base').c_card_shadow, '#0C204480');
  assert.equal(colors('dark').c_card_shadow, '#00000000');
  assert.equal(colors('dark').c_float_shadow, '#00000000');
  for (const path of ['components/Kit.ets', 'pages/OverviewPage.ets', 'components/library/LibraryPresentation.ets', 'components/history/HistoryPreviewCard.ets']) {
    assert.match(read(path), /\.shadow\(cardShadow\(\)\)/, path);
  }
});

test('system back exits selection one level, and busy deletion blocks navigation', () => {
  const state = new Map([['route', 'vocab'], ['vocabSelecting', true]]);
  const { Nav } = compile(read('components/Nav.ets'), { AppStorage: { get: (key) => state.get(key) }, Store: { put: (key, value) => state.set(key, value) } });
  assert.equal(Nav.back(), true); assert.equal(state.get('route'), 'vocab'); assert.equal(state.get('vocabSelecting'), false);
  state.set('vocabBatchBusy', true); Nav.go('settings');
  assert.equal(state.get('route'), 'vocab'); assert.equal(Nav.back(), true);
});

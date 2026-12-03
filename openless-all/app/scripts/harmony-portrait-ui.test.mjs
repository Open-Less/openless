import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';
const read = (file) => readFileSync(new URL('../../harmony/entry/src/main/ets/' + file, import.meta.url), 'utf8');
function compile(source, globals = {}) {
  const exports = {};
  const clean = source.replace(/^import[\s\S]*?from '[^']+';\n/gm, '').replace(/^@Component\n/gm, '')
    .replace(/@(StorageLink|Watch)\('[^']*'\)\s*/g, '').replace(/@State\s+/g, '');
  const result = ts.transpileModule(clean, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS }, reportDiagnostics: true });
  assert.equal(result.diagnostics.length, 0);
  vm.runInNewContext(result.outputText, { exports, console, ...globals });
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
    Palette: { danger: () => 'red' }, notify() {},
    Store: { put(key, value) { if (key === 'vocabSelecting') page.selecting = value; } },
  });
  page = new VocabPage(); page.viewActive = true;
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
  assert.deepEqual(Array.from(HOME_SHORTCUTS, (item) => item.title), ['语音设置', '键盘设置', '打字设置', '添加键盘']);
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
  let dialog;
  page.getUIContext = () => ({ showAlertDialog: (options) => { dialog = options; } });
  page.enterSelection(); page.toggleAll(); page.confirmBatchDelete();
  assert.equal(calls.length, 0); dialog.primaryButton.action(); assert.equal(page.deleteConfirmOpen, false);
  page.confirmBatchDelete(); dialog.cancel(); assert.equal(calls.length, 0);
  page.confirmBatchDelete(); page.toggleSelection('one'); dialog.secondaryButton.action(); await tick();
  assert.equal(calls.length, 0, 'changed selection invalidates the confirmation');
  page.toggleAll(); page.confirmBatchDelete(); dialog.secondaryButton.action(); await tick();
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

test('system back exits selection one level, and busy deletion blocks navigation', () => {
  const state = new Map([['route', 'vocab'], ['vocabSelecting', true]]);
  const { Nav } = compile(read('components/Nav.ets'), { AppStorage: { get: (key) => state.get(key) }, Store: { put: (key, value) => state.set(key, value) } });
  assert.equal(Nav.back(), true); assert.equal(state.get('route'), 'vocab'); assert.equal(state.get('vocabSelecting'), false);
  state.set('vocabBatchBusy', true); Nav.go('settings');
  assert.equal(state.get('route'), 'vocab'); assert.equal(Nav.back(), true);
});

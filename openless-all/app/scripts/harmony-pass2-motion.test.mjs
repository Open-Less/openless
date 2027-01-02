// Execute production controllers with deterministic native animation/lifecycle ports.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';
import { navigationGlobals } from './harmony-ui-test-globals.mjs';
const read = file => readFileSync(new URL('../../harmony/entry/src/main/ets/' + file, import.meta.url), 'utf8');
function method(source, name) {
  const match = new RegExp('(?:private )?(?:async )?' + name + '\\([^)]*\\)(?::[^\\{]+)?\\{').exec(source);
  assert.ok(match, name);
  let end = match.index + match[0].length, depth = 1;
  for (; depth; end++) {
    if (source[end] === '{') depth++;
    if (source[end] === '}') depth--;
  }
  return source.slice(match.index, end).replace(/^private /, '');
}
function controller(source, names, globals = {}) {
  const exports = {};
  vm.runInNewContext(ts.transpileModule('export class Controller {\n' + names.map(name => method(source, name)).join('\n') + '\n}', {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText, { exports, ...globals });
  return new exports.Controller();
}
function navHarness() {
  const storage = new Map([['route', 'vocab']]);
  const AppStorage = { get: key => storage.get(key), setOrCreate: (key, value) => storage.set(key, value) };
  const Store = { put: (key, value) => storage.set(key, value) };
  return { storage, AppStorage, Store, ...navigationGlobals(Store, AppStorage) };
}
const history = read('pages/HistoryPage.ets');
for (const failAt of [-1, 37, 0]) {
  test(`history 100-ID batch: confirmed-only commit without an animation callback, failure index ${failAt}`, async () => {
    const entries = Array.from({ length: 100 }, (_, index) => ({ id: String(index) }));
    const calls = [], animations = [];
    const page = controller(history, ['confirmDelete', 'finishRemoval', 'applyConfirmedRemoval'], {
      Api: { deleteHistoryEntry: async id => { if (id === String(failAt)) throw Error('denied'); calls.push(id); return { cleanupFailed: false }; } },
      Store: { put() {} }, notify() {}, Motion: { quick: 160, base: 340 }, Curve: { EaseOut: 0, EaseInOut: 0 },
    });
    Object.assign(page, {
      pageActive: true, entries, detailId: '', deleteOpen: true, deleteId: '0', clearTarget: false,
      deleteIds: entries.map(entry => entry.id), selectedIds: entries.map(entry => entry.id),
      readGeneration: 0, mutationBusy: false, busy: false, reduceMotion: false,
      audio: { stop: async () => {} }, dismissConfirm() { this.deleteOpen = false; },
      getUIContext: () => ({ animateTo(options, change) { animations.push(options.duration); change(); options.onFinish?.(); } }),
    });
    await page.confirmDelete();
    assert.equal(calls.length, failAt < 0 ? 100 : failAt);
    assert.equal(animations.length, 0, 'business completion never waits for view animation');
    assert.deepEqual(Array.from(page.entries, entry => entry.id), entries.filter(entry => !calls.includes(entry.id)).map(entry => entry.id));
    assert.equal(page.mutationBusy, false);
    if (failAt >= 0) {
      assert.equal(page.error, 'denied');
      assert.ok(page.selectedIds.includes(String(failAt)), 'failed IDs remain selected and retryable');
    }
  });
}
test('history reduced-motion removal never schedules animation', async () => {
  const page = controller(history, ['finishRemoval', 'applyConfirmedRemoval']);
  Object.assign(page, { reduceMotion: true, entries: [{ id: 'a' }, { id: 'b' }] });
  await page.applyConfirmedRemoval(['a']);
  assert.deepEqual(Array.from(page.entries, entry => entry.id), ['b']);
});

test('cold-start market and normal market navigation initialize the same native section', () => {
  const { Nav, storage } = navHarness();
  storage.set('detailId', 'stale'); storage.set('marketView', 'detail');
  Nav.start(Nav.MARKET);
  assert.equal(storage.get('route'), Nav.MARKET);
  assert.equal(storage.get('marketView'), 'list');
  assert.equal(storage.get('styleSection'), 1);
  assert.equal(storage.get('detailId'), '');
  Nav.go(Nav.STYLE);
  assert.equal(storage.get('styleSection'), 0);
  Nav.go(Nav.MARKET);
  assert.equal(storage.get('styleSection'), 1);
  Nav.start('missing-route');
  assert.equal(storage.get('route'), Nav.OVERVIEW);
});

test('main-app motion preference is loaded at boot and published only after storage confirms', async () => {
  const source = read('common/Appearance.ets').replace(/^import[^\n]*\n/gm, '');
  const exports = {};
  const { AppStorage, storage } = navHarness();
  let cached = true, disk = true, failNext = false, allowFlush;
  const prefs = {
    get: async () => cached,
    put: async (_, value) => { cached = value; },
    flush: async () => {
      if (failNext) { failNext = false; throw Error('disk'); }
      if (allowFlush) await allowFlush;
      disk = cached;
    },
  };
  vm.runInNewContext(ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText, { exports, AppStorage, preferences: { getPreferences: async () => prefs } });
  await exports.Appearance.loadMotion({});
  assert.equal(storage.get('reduceMotion'), true);
  let release;
  allowFlush = new Promise(resolve => { release = resolve; });
  const pending = exports.Appearance.saveMotion({}, false);
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(storage.get('reduceMotion'), true);
  release(); await pending;
  assert.equal(disk, false); assert.equal(storage.get('reduceMotion'), false);
  failNext = true;
  await assert.rejects(exports.Appearance.saveMotion({}, true), /保存失败/);
  assert.equal(disk, false); assert.equal(storage.get('reduceMotion'), false);
});

test('independent modal owners cannot clear each other; navigation stays blocked through exit', () => {
  const { Nav, storage } = navHarness();
  Nav.acquireOverlay('sheet'); Nav.acquireOverlay('confirm');
  Nav.releaseOverlay('confirm'); Nav.releaseOverlay('confirm');
  assert.equal(storage.get('overlayOpen'), true);
  Nav.go('style'); assert.equal(storage.get('route'), 'vocab');
  Nav.back(); assert.equal(storage.get('overlayBackRequest'), 1);
  Nav.releaseOverlay('sheet');
  assert.equal(storage.get('overlayOpen'), false);
  Nav.go('style'); assert.equal(storage.get('route'), 'style');
});
const library = read('pages/LibraryPages.ets');
for (const name of ['VocabPage', 'CorrectionsPage', 'StylePage']) {
  const start = library.indexOf('export struct ' + name);
  assert.ok(start >= 0, name);
  const next = library.indexOf('export struct ', start + 1);
  const source = library.slice(start, next < 0 ? undefined : next);
  test(`${name}: native sheet owns modal until onDisappear and rejects exit-time reopening`, () => {
    const { Nav, storage } = navHarness();
    const page = controller(source, ['onSheetOwnership', 'openSheet', 'closeSheet', 'onOverlayBack'], { Nav });
    let open = false;
    Object.defineProperty(page, 'sheetOpen', { get: () => open, set(value) { open = value; page.onSheetOwnership(); } });
    page.busy = false;
    page.openSheet('add');
    assert.equal(storage.get('overlayOpen'), true);
    page.onOverlayBack();
    assert.equal(page.sheetOpen, false);
    assert.equal(storage.get('overlayOpen'), true, 'native closing sheet still hides Dock and blocks navigation');
    page.openSheet('edit');
    assert.equal(page.sheetOpen, false, 'old onDisappear cannot clear a new session');
    const disappear = source.match(/onDisappear: \(\) => \{([\s\S]*?)\n        \}/);
    assert.ok(disappear);
    const gone = controller('gone(): void {' + disappear[1] + '\n}', ['gone'], { Nav });
    Object.defineProperty(gone, 'sheetOpen', { set(value) { page.sheetOpen = value; } });
    gone.gone();
    assert.equal(storage.get('overlayOpen'), false);
    page.openSheet('edit'); assert.equal(page.sheetOpen, true);
  });
}

test('theme generation owns animations, never saved commits, and reconciles on leave', async () => {
  const source = read('pages/SettingsPage.ets');
  const { AppStorage, storage } = navHarness();
  const animations = [], applied = [];
  let releaseSave;
  const page = controller(source, ['applyTheme', 'aboutToDisappear', 'reconcileTheme'], {
    AppStorage, notify() {}, Curve: { EaseOut: 0, EaseInOut: 0 }, Appearance: { apply: (_context, theme) => applied.push(theme) },
  });
  Object.assign(page, {
    viewActive: true, themeGeneration: 0, themeChanging: false, themeMode: 'system', micGeneration: 0, prefs: { themeMode: 'system' },
    writeString: (_pointer, theme) => new Promise(resolve => { releaseSave = saved => { if (saved) page.prefs.themeMode = theme; resolve(saved); }; }), themeLabel: value => value,
    clearSyncSecrets() {}, stopMicTest() {}, onOverlayBack() {},
    getUIContext: () => ({ getHostContext: () => ({}), animateTo(options, change) { change(); animations.push(options); } }),
  });
  const pending = page.applyTheme('dark');
  await page.applyTheme('light');
  assert.equal(page.themeMode, 'dark', 'preference write and both animation phases are mutually exclusive');
  releaseSave(true); await pending;
  const staleFadeOut = animations[0].onFinish;
  page.themeMode = 'system'; // A concurrent refresh must not change the callback target.
  staleFadeOut();
  assert.deepEqual(applied, ['dark']);
  assert.equal(page.themeChanging, true, 'lock remains held until fade-in completion');
  animations[1].onFinish(); assert.equal(page.themeChanging, false);
  page.aboutToDisappear(); assert.equal(storage.get('appearanceOpacity'), 1);
  page.viewActive = true; page.themeMode = 'dark';
  page.writeString = async (_pointer, theme) => { page.prefs.themeMode = theme; return true; };
  await page.applyTheme('light');
  assert.equal(storage.get('appearanceOpacity'), 0.45);
  staleFadeOut();
  assert.equal(storage.get('appearanceOpacity'), 0.45, 'expired callback cannot brighten a newer generation');
  const currentFadeOut = animations[2].onFinish;
  page.aboutToDisappear();
  currentFadeOut();
  assert.equal(storage.get('appearanceOpacity'), 1);
  assert.deepEqual(applied, ['dark', 'light', 'light'], 'saved theme commits immediately and cancellation reconciles it; stale callbacks do nothing');
  page.viewActive = true;
  page.writeString = (_pointer, theme) => new Promise(resolve => { releaseSave = saved => { if (saved) page.prefs.themeMode = theme; resolve(saved); }; });
  const late = page.applyTheme('dark');
  page.aboutToDisappear();
  releaseSave(true);
  await late;
  assert.equal(applied.at(-1), 'dark', 'save resolving after teardown must still apply the persisted preference');
  assert.equal(storage.get('appearanceOpacity'), 1);
});

test('credential exit invalidates requests immediately but preserves form until native disappearance', () => {
  const { Nav, storage } = navHarness();
  const page = controller(read('pages/CredentialsPage.ets'), ['resetEditor', 'beginEditor', 'finishClose', 'editorDisappeared', 'currentEditor'], { Nav });
  Object.assign(page, { pageActive: true, editorGeneration: 0, editorOpen: false, drafts: new Map(), savedFields: new Map(), savedSecrets: new Set() });
  assert.equal(page.beginEditor('llm'), true);
  const generation = page.editorGeneration;
  page.editorName = 'Retained form'; page.drafts.set('api_key', 'test-only-key');
  page.finishClose();
  assert.equal(page.currentEditor(generation), false);
  assert.equal(page.editorName, 'Retained form');
  assert.equal(page.drafts.get('api_key'), 'test-only-key');
  assert.equal(storage.get('overlayOpen'), true);
  assert.equal(page.beginEditor('asr'), false, 'do not start another session during native exit');
  page.editorDisappeared();
  assert.equal(page.editorName, ''); assert.equal(page.drafts.size, 0);
  assert.equal(storage.get('overlayOpen'), false);
  page.beginEditor('asr'); page.editorName = 'New session';
  page.editorDisappeared();
  assert.equal(page.editorName, 'New session', 'late old callback cannot clear an open editor');
});

for (const reduced of [false, true]) {
  test(`history document opens and returns while retaining the list, reduced=${reduced}`, () => {
    const { Nav, Store, storage } = navHarness();
    storage.set('route', 'history');
    const animations = [];
    const page = controller(history, ['selectEntry', 'onDetailChange'], {
      Store, Motion: { base: 340 }, Curve: { Friction: 0 },
    });
    const put = Store.put;
    Store.put = (key, value) => {
      put(key, value);
      if (key === 'detailId') { page.detailId = value; page.onDetailChange(); }
    };
    Object.assign(page, {
      detailId: '', presentedDetailId: '', reduceMotion: reduced,
      audio: { stop() {} }, invalidateDetailActions() {}, dismissConfirm() {},
      getUIContext: () => ({ animateTo(options, change) { animations.push(options.duration); change(); } }),
    });
    page.selectEntry({ id: 'record-a' });
    assert.equal(page.presentedDetailId, 'record-a');
    assert.equal(Nav.back(), true);
    assert.equal(page.presentedDetailId, '');
    assert.deepEqual(animations, reduced ? [0, 0] : [340, 340]);
    assert.match(history, /visibility\(this\.detailOpen\(\) \? Visibility\.Hidden : Visibility\.Visible\)/);
    assert.match(history, /this\.detailComponent\(\)\s*\}\.width\('100%'\)\.height\('100%'\)\s*\.transition\(TransitionEffect\.OPACITY\.animation\(\{ duration: this\.reduceMotion \? 0 : Motion\.quick/);
  });
}

test('history comparison expands/collapses locally and reduced motion is immediate', () => {
  const source = read('components/history/HistoryDetail.ets');
  const durations = [];
  const page = controller(source, ['toggleComparison'], { Motion: { base: 340 }, Curve: { EaseInOut: 0 } });
  Object.assign(page, { recordId: 'a', expandedId: '', reduceMotion: false,
    getUIContext: () => ({ animateTo(options, change) { durations.push(options.duration); change(); } }),
  });
  page.toggleComparison(); assert.equal(page.expandedId, 'a');
  page.toggleComparison(); assert.equal(page.expandedId, '');
  page.reduceMotion = true;
  page.toggleComparison(); assert.equal(page.expandedId, 'a');
  assert.deepEqual(durations, [340, 340, 0]);
  assert.match(source, /transition\(TransitionEffect\.OPACITY/);
});

test('release manifest declares the approved clipboard permission and extension data group exactly once', () => {
  const manifest = JSON.parse(readFileSync(new URL('../../harmony/entry/src/main/module.json5', import.meta.url), 'utf8').replace(/^\s*\/\/.*$/gm, ''));
  assert.equal(manifest.module.requestPermissions.filter(item => item.name === 'ohos.permission.READ_PASTEBOARD').length, 1);
  const ime = manifest.module.extensionAbilities.find(item => item.type === 'inputMethod');
  assert.deepEqual(ime.dataGroupIds, ['group.1516753898738609157']);
});

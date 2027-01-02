import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';
import { navigationGlobals } from './harmony-ui-test-globals.mjs';
const read = file => readFileSync(new URL('../../harmony/entry/src/main/ets/' + file, import.meta.url), 'utf8');
const tick = () => new Promise(resolve => setImmediate(resolve));
const deferred = () => { let resolve, reject; const promise = new Promise((a, b) => { resolve = a; reject = b; }); return { promise, resolve, reject }; };
function compile(source, globals = {}) {
  const exports = {};
  vm.runInNewContext(ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } }).outputText, { exports, ...globals });
  return exports;
}
function method(source, name) {
  const match = new RegExp('(?:private )?(?:async )?' + name + '\\([^)]*\\)(?::[^\\{]+)?\\{').exec(source);
  assert.ok(match, name);
  let end = match.index + match[0].length, depth = 1;
  for (; depth; end++) { if (source[end] === '{') depth++; if (source[end] === '}') depth--; }
  return source.slice(match.index, end).replace(/^private /, '');
}
function controller(source, names, globals = {}) {
  const { Page } = compile('export class Page { ' + names.map(name => method(source, name)).join('\n') + ' }', globals);
  return new Page();
}
function navHarness() {
  const state = new Map([['route', 'history']]);
  const AppStorage = { get: key => state.get(key), setOrCreate: (key, value) => state.set(key, value) };
  const Store = { put: (key, value) => state.set(key, value) };
  return { state, ...navigationGlobals(Store, AppStorage) };
}
const settings = read('pages/SettingsPage.ets');
for (const [flag, owner] of [['language', 'language'], ['mic', 'mic'], ['clear', 'clear'], ['syncDelete', 'syncDelete'], ['server', 'server'], ['password', 'password'], ['logout', 'logout'], ['restore', 'restore']]) {
  test(`settings ${flag} lease survives close/back until its own native disappearance`, () => {
    const { Nav, state } = navHarness();
    const page = controller(settings, ['onSettingsOverlay', 'onOverlayBack'], { Nav });
    Object.assign(page, { viewActive: true, clearSyncSecrets() {} });
    page[flag + 'Open'] = true; page.onSettingsOverlay();
    assert.equal(Nav.ownsOverlay('settings-' + owner), true);
    Nav.acquireOverlay('another-sheet');
    page.onOverlayBack(); page.onSettingsOverlay();
    assert.equal(page[flag + 'Open'], false);
    assert.equal(Nav.ownsOverlay('settings-' + owner), true, 'closing state cannot release an exit animation');
    Nav.back(); assert.equal(state.get('route'), 'history');
    const options = settings.slice(settings.indexOf('.bindSheet($$this.' + flag + 'Open'));
    const body = options.match(/onDisappear: \(\) => \{([^}]+)\}/)[1];
    const gone = controller('gone(): void {' + body + '}', ['gone'], { Nav });
    Object.assign(gone, { clearSyncSecrets() {} }); gone.gone();
    assert.equal(Nav.ownsOverlay('settings-' + owner), false);
    assert.equal(state.get('overlayOpen'), true, 'a different sheet is still exiting');
    Nav.releaseOverlay('another-sheet'); assert.equal(state.get('overlayOpen'), false);
  });
}

test('history menu/style and delete confirmation overlap without unblocking navigation', () => {
  const source = read('pages/HistoryPage.ets');
  const { Nav, state } = navHarness();
  const page = controller(source, ['onSheetOpen', 'onOverlayBack'], { Nav });
  Object.assign(page, { menuOpen: true, styleOpen: true }); page.onSheetOpen();
  page.onOverlayBack(); assert.equal(page.styleOpen, false);
  page.onOverlayBack(); assert.equal(page.menuOpen, false);
  Nav.acquireOverlay('history-confirm');
  for (const flag of ['menu', 'style']) {
    const body = source.slice(source.indexOf('.bindSheet($$this.' + flag + 'Open')).match(/onDisappear: \(\) => \{([^}]+)\}/)[1];
    controller('gone(): void {' + body + '}', ['gone'], { Nav, MENU_MORE: 'more' }).gone();
  }
  assert.equal(state.get('overlayOpen'), true);
  Nav.releaseOverlay('history-confirm'); assert.equal(state.get('overlayOpen'), false);
});

test('bridge refuses foreign consumers/stops and foreign cancellation cannot cancel the owner', async () => {
  const source = read('HarmonyApi.ets');
  const page = controller(source, ['takeDictationCompletion', 'stopDictation', 'cancelDictation']);
  const result = Promise.resolve({ rawText: 'kept' });
  Object.assign(page, { completionOwner: 'history-1', completion: result });
  assert.throws(() => page.takeDictationCompletion('qa-2'), /不属于/);
  await assert.rejects(page.stopDictation('qa-2'), /不属于/);
  await page.cancelDictation('qa-2');
  assert.equal(page.completion, result);
  assert.equal(page.takeDictationCompletion('history-1'), result);
  assert.throws(() => page.takeDictationCompletion('history-1'), /没有待消费/);
});

for (const history of [true, false]) {
  test(`${history ? 'history' : 'QA'} registers its consumer during startup and keeps late consumed text outside a departed page`, async () => {
    const source = history ? read('pages/HistoryPage.ets') : read('pages/ToolPages.ets').split('export struct QaPage')[1];
    const starting = deferred(), completion = deferred();
    const mail = new Map(), calls = [];
    const DictationInbox = {
      session: owner => owner + '-generation-1',
      append: async (_context, owner, text) => { mail.set(owner, text); },
      accept: async (_context, owner, accept) => { if (mail.has(owner) && accept(mail.get(owner))) mail.delete(owner); },
    };
    const Api = {
      startDictation: owner => { calls.push(['start', owner]); return starting.promise; },
      takeDictationCompletion: owner => { calls.push(['take', owner]); return completion.promise; },
      cancelDictation: async owner => calls.push(['cancel', owner]),
    };
    const methods = ['dictate', 'receiveDictation', 'acceptDictation', 'aboutToDisappear'];
    if (!history) methods.push('pushTurn');
    const page = controller(source, methods, { Api, DictationInbox, notify() {} });
    Object.assign(page, {
      pageActive: true, pageGeneration: 1, phase: 'idle', dictError: '', dictationSession: '',
      note: 'untouched', question: 'untouched', turns: [], readGeneration: 0,
      getUIContext: () => ({ getHostContext: () => ({}) }), draftContext: () => ({}),
      dismissConfirm() {}, invalidateDetailActions() {}, flushDraft() {}, cancelSearch() {}, scheduleDraftSave() {},
    });
    const pending = page.dictate();
    assert.equal(calls[1][0], 'take', 'consumer is attached before microphone permission/start resolves');
    const session = page.dictationSession;
    page.aboutToDisappear();
    completion.resolve({ rawText: 'late text', polishedText: '' }); starting.resolve();
    await pending; await tick();
    assert.equal(calls.at(-1)[1], session);
    assert.equal(page[history ? 'note' : 'question'], 'untouched');
    assert.equal(mail.get(history ? 'history' : 'qa'), 'late text', 'consumed text was not silently discarded');
    page.pageActive = true; page.pageGeneration++;
    await page.acceptDictation(page.pageGeneration);
    assert.equal(page[history ? 'note' : 'question'], 'untouched\nlate text');
    assert.equal(mail.size, 0);
  });
}

for (const history of [true, false]) {
  test(`${history ? 'history' : 'QA'} ignores a replaced session error even within one page generation`, async () => {
    const source = history ? read('pages/HistoryPage.ets') : read('pages/ToolPages.ets').split('export struct QaPage')[1];
    const page = controller(source, ['receiveDictation'], { Api: { takeDictationCompletion: async () => { throw Error('old session failed'); } } });
    Object.assign(page, { pageActive: true, pageGeneration: 1, dictationSession: 'new', noteError: '', error: '' });
    await page.receiveDictation('old', 1, {});
    assert.equal(page[history ? 'noteError' : 'error'], '');
  });
}

test('ordinary settings routing does not reconcile an uninitialized preference snapshot', () => {
  const page = controller(settings, ['onSettingsRoute'], { AppStorage: { setOrCreate() {} } });
  Object.assign(page, { themeGeneration: 0, themeChanging: false, themePersisting: false,
    route: 'settings-general', micGeneration: 0, clearSyncSecrets() {}, stopMicTest() {},
    reconcileTheme() { assert.fail('there was no theme transition to cancel'); }, detailScroller: { scrollTo() {} } });
  page.onSettingsRoute();
});

for (const saved of [true, false]) {
  for (const cancelAt of ['saving', 'fade-out', 'fade-in']) {
    if (!saved && cancelAt !== 'saving') continue;
    test(`theme route cancellation during ${cancelAt}, save=${saved}: persisted preference wins`, async () => {
      const animations = [], applied = [], state = new Map();
      const save = deferred();
      const page = controller(settings, ['applyTheme', 'onSettingsRoute', 'reconcileTheme'], {
        AppStorage: { get: key => state.get(key), setOrCreate: (key, value) => state.set(key, value) },
        Appearance: { apply: (_context, theme) => applied.push(theme) }, notify() {},
        Curve: { EaseOut: 0, EaseInOut: 0 },
      });
      Object.assign(page, {
        viewActive: true, themeMode: 'system', prefs: { themeMode: 'system' }, themeGeneration: 0,
        route: 'settings-general', micGeneration: 0, clearSyncSecrets() {}, stopMicTest() {},
        detailScroller: { scrollTo() {} }, themeLabel: value => value,
        getUIContext: () => ({ getHostContext: () => ({}), animateTo(options, change) { change(); animations.push(options); } }),
        writeString: async (_pointer, theme) => { const result = await save.promise; if (result) page.prefs.themeMode = theme; return result; },
      });
      const pending = page.applyTheme('dark');
      if (cancelAt === 'saving') {
        page.onSettingsRoute();
        await page.applyTheme('light');
        assert.equal(page.themePersisting, true, 'animation cancellation must not unlock an in-flight save');
      }
      save.resolve(saved); await pending;
      if (cancelAt === 'fade-in') animations[0].onFinish();
      if (cancelAt !== 'saving') page.onSettingsRoute();
      const count = applied.length;
      for (const animation of [...animations]) animation.onFinish?.();
      assert.equal(applied.length, count, 'stale animations never apply appearance');
      assert.equal(applied.at(-1), saved ? 'dark' : 'system');
      assert.equal(page.themeMode, saved ? 'dark' : 'system');
      assert.equal(state.get('appearanceOpacity'), 1);
    });
  }
}

test('process inbox serializes persistence, isolates owners and does not drain into a stale page', async () => {
  const disk = new Map();
  let fail = true;
  const store = { get: async (key, fallback) => disk.get(key) ?? fallback, put: async (key, value) => disk.set(key, value), delete: async key => disk.delete(key), flush: async () => {} };
  const { DictationInbox } = compile(read('common/DictationInbox.ets').replace(/^import.*\n/gm, ''), {
    preferences: { getPreferences: async () => { if (fail) throw Error('disk unavailable'); return store; } },
  });
  await assert.rejects(DictationInbox.append({}, 'history', 'first'), /disk/);
  fail = false;
  await Promise.all([DictationInbox.append({}, 'history', 'second'), DictationInbox.append({}, 'qa', 'question')]);
  await DictationInbox.accept({}, 'history', () => false);
  assert.equal(disk.get('history'), 'first\nsecond');
  await DictationInbox.accept({}, 'history', text => { assert.equal(text, 'first\nsecond'); return true; });
  assert.equal(disk.has('history'), false);
  assert.equal(disk.get('qa'), 'question');
  assert.notEqual(DictationInbox.session('history'), DictationInbox.session('history'));
});

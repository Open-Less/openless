import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';

const root = new URL('../../harmony/entry/src/main/', import.meta.url);
const read = (file) => readFileSync(new URL(file, root), 'utf8');
const ets = (file) => read('ets/' + file);
const tick = () => new Promise((resolve) => setImmediate(resolve));
const shell = ets('components/AppShell.ets');
const navigation = ets('components/ProductNavigation.ets');
const settings = ets('pages/SettingsPage.ets');

function load(source, globals = {}) {
  const exports = {};
  const js = ts.transpileModule(source.replace(/^import .*;\n/gm, ''), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
    reportDiagnostics: true,
  });
  assert.equal(js.diagnostics.length, 0);
  vm.runInNewContext(js.outputText, { exports, console: { info() {}, warn() {}, error() {} }, ...globals });
  return exports;
}

function method(source, name) {
  const start = source.indexOf('  private ' + name + '(');
  assert.ok(start >= 0, name);
  let end = source.indexOf('{', start) + 1;
  let depth = 1;
  while (depth > 0) {
    if (source[end] === '{') depth++;
    if (source[end] === '}') depth--;
    end++;
  }
  return source.slice(start, end);
}

function storage() {
  const values = new Map();
  return { values, AppStorage: { get: (key) => values.get(key) }, Store: { put: (key, value) => values.set(key, value) } };
}

test('the owning window supplies the initial and changing gesture-bar inset in vp', () => {
  const state = storage();
  const Boot = {};
  const { default: EntryAbility } = load(ets('entryability/EntryAbility.ets'), {
    ...state, Boot, UIAbility: class {},
    FloatingCapsule: { shared: { attach() {}, detach() {} } },
    window: { AvoidAreaType: { TYPE_NAVIGATION_INDICATOR: 4 } },
  });
  let callback;
  let contentReady = false;
  const mainWindow = {
    getWindowAvoidArea(type) {
      assert.equal(type, 4);
      return { bottomRect: { height: 42 } };
    },
    getUIContext() {
      assert.ok(contentReady, 'simulate an SDK that only supplies UIContext after loadContent');
      return { px2vp: (px) => px / 2 };
    },
    on(name, listener) { assert.equal(name, 'avoidAreaChange'); callback = listener; },
    off(name, listener) { assert.equal(name, 'avoidAreaChange'); assert.equal(listener, callback); },
  };
  const ability = new EntryAbility();
  ability.onWindowStageCreate({
    getMainWindowSync: () => mainWindow,
    loadContent(_page, ready) { contentReady = true; ready(); },
  });
  assert.equal(state.values.get('navBarBottomVp'), 21);
  callback({ type: 0, area: { bottomRect: { height: 100 } } });
  assert.equal(state.values.get('navBarBottomVp'), 21, 'ignore keyboard/system avoid events');
  callback({ type: 4, area: { bottomRect: { height: 26 } } });
  assert.equal(state.values.get('navBarBottomVp'), 13);
  ability.onWindowStageDestroy();
  callback({ type: 4, area: { bottomRect: { height: 60 } } });
  assert.equal(state.values.get('navBarBottomVp'), 0, 'queued events do not revive a detached inset');
  assert.match(ets('pages/Index.ets'), /'navBarBottomVp'\) === undefined/);
});

test('sm/md get dock plus safe area; lg/xl get a rail without a second content tree', () => {
  const { Layout } = load(ets('common/Theme.ets'));
  assert.equal(Layout.dockBarHeight(18), 90);
  assert.equal(Layout.dockClearance(), 104, 'final mobile spec reserves 104vp below root content');
  for (const bp of ['sm', 'md', 'lg', 'xl']) {
    const { Shell } = load('export class Shell { bp: string; ' + method(shell, 'usesRail') + ' }', { Layout });
    const instance = new Shell();
    instance.bp = bp;
    const wide = bp === 'lg' || bp === 'xl';
    assert.equal(instance.usesRail(), wide);
    assert.equal(Layout.dockClearance(18, bp), wide ? 42 : 122);
  }
  assert.match(shell, /Row\(\) \{\s*if \(this\.usesRail\(\)\) \{\s*ProductRail/);
  assert.match(shell, /if \(!this\.usesRail\(\)\) \{\s*ProductDock\(\{ route: this\.route, navBarBottomVp: this\.navBarBottomVp/);
  assert.match(shell, /barHeight\(this\.dockHidden\(\) \? 0 : Layout\.dockBarHeight\(this\.navBarBottomVp\)/);
  assert.equal(shell.match(/Tabs\(\{/g).length, 1, 'resizing keeps the content mounted');
  assert.match(navigation, /bottom: Space\.xs \+ this\.navBarBottomVp/);
  assert.match(navigation.split('export struct ProductRail')[1], /ForEach\(Nav\.items\(\)/);
  assert.match(navigation.split('export struct ProductRail')[1], /风格市场/);
  for (const file of ['pages/SettingsPage.ets', 'pages/OverviewPage.ets', 'pages/HistoryPage.ets',
    'pages/LibraryPages.ets', 'components/Kit.ets', 'components/history/HistoryDetail.ets']) {
    assert.match(ets(file), /Layout\.dockClearance\(this\.navBarBottomVp, this\.bp\)/, file);
  }
});

test('the manifest targets 2-in-1, allows floating, and registers the capsule page', () => {
  const { module } = JSON.parse(read('module.json5').replace(/^\s*\/\/.*$/gm, ''));
  assert.deepEqual(module.deviceTypes, ['phone', 'tablet', '2in1']);
  assert.ok(module.abilities.find((a) => a.name === 'EntryAbility').supportWindowMode.includes('floating'));
  assert.ok(JSON.parse(read('resources/base/profile/main_pages.json')).src.includes('pages/FloatingCapsulePage'));
});

test('shortcuts persist locally, use exact modifiers, and execute once per press', async () => {
  const state = storage();
  let saved = '';
  let flushes = 0;
  const settingsStore = {
    get: async () => saved,
    put: async (key, value) => { assert.equal(key, 'bindings'); saved = value; },
    flush: async () => { flushes++; },
  };
  const KeyCode = { KEYCODE_1: 1, KEYCODE_2: 2, KEYCODE_3: 3, KEYCODE_4: 4, KEYCODE_5: 5,
    KEYCODE_F6: 106, KEYCODE_F7: 107, KEYCODE_F8: 108, KEYCODE_F9: 109 };
  const { PcShortcuts } = load(ets('common/PcShortcuts.ets'), {
    ...state, KeyCode, preferences: { getPreferences: async () => settingsStore },
  });
  await PcShortcuts.load({});
  const bindings = { dictation: 1, capsule: 1, tabs: 2 };
  await PcShortcuts.save({}, bindings);
  assert.equal(flushes, 1);
  state.values.clear();
  await PcShortcuts.load({});
  assert.deepEqual({ ...PcShortcuts.current() }, bindings);

  const actions = [];
  let blocked = false;
  let stops = 0;
  const { Shell } = load('export class Shell { bp = "xl"; heldKeys = new Set<number>(); ' + method(shell, 'handleKey') + ' }', {
    PcShortcuts, KeyType: { Down: 0, Up: 1 },
    Nav: { PRIMARY: ['overview', 'history', 'vocab', 'style', 'settings'], blocked: () => blocked,
      openPrimary: (id) => actions.push(id) },
    PcActions: { toggleDictation: async () => actions.push('dictation'), toggleCapsule: async () => actions.push('capsule') },
    FloatingCapsule: { supportedLayout: () => true },
  });
  const instance = new Shell();
  const key = (keyCode, modifiers, type = 0) => instance.handleKey({ keyCode, type,
    metaKey: modifiers.includes('Meta') ? 1 : 0,
    getModifierKeyState: ([modifier]) => modifiers.includes(modifier), stopPropagation: () => stops++,
  });
  key(109, ['Ctrl']);
  key(109, ['Ctrl']); // autorepeat
  key(109, [], 1);
  key(109, ['Ctrl']);
  key(107, ['Meta']);
  key(1, ['Ctrl']); // Meta-only tab binding
  key(1, ['Meta', 'Shift']);
  key(1, ['Meta']);
  blocked = true;
  key(2, ['Meta']);
  assert.deepEqual(actions, ['dictation', 'dictation', 'capsule', 'overview']);
  assert.equal(stops, 5);
  await PcShortcuts.save({}, { dictation: 2, capsule: 2, tabs: 3 });
  assert.equal(PcShortcuts.match({ keyCode: 109, metaKey: 1 }, PcShortcuts.current()), -1);
  assert.match(settings, /title: '快捷键配置'/);
  assert.match(settings, /PcShortcuts\.save\(context, next\)/);
  assert.match(shell, /\.onKeyEvent\(\(event: KeyEvent\) => this\.handleKey\(event\)\)/);
});

test('capsule and keyboard actions share the app dictation service and persist visibility', async () => {
  const state = storage();
  const calls = [];
  const { PcActions } = load(ets('common/PcActions.ets'), {
    ...state,
    Api: {
      startDictation: async () => calls.push(['start']),
      stopDictation: async () => calls.push(['stop']),
      writeSetting: async (pointer, json) => {
        calls.push(['write', pointer, json]);
        return { preferences: { [pointer.slice(1)]: JSON.parse(json) } };
      },
    },
    FloatingCapsule: { publishPreferences: (prefs) => calls.push(['publish', prefs]) },
  });
  await PcActions.toggleDictation();
  state.values.set('dictPhase', 'starting');
  await PcActions.toggleDictation();
  state.values.set('dictPhase', 'recording');
  await PcActions.toggleDictation();
  state.values.set('showCapsule', true);
  await PcActions.toggleCapsule();
  await PcActions.writeCapsule('/capsuleTranscriptFontSize', '18');
  assert.deepEqual(calls, [
    ['start'], ['stop'], ['write', '/showCapsule', 'false'], ['publish', { showCapsule: false }],
    ['write', '/capsuleTranscriptFontSize', '18'], ['publish', { capsuleTranscriptFontSize: 18 }],
  ]);
});

function windowHarness() {
  const state = storage();
  state.values.set('bp', 'lg');
  const { Layout } = load(ets('common/Theme.ets'));
  const events = [];
  const rect = { left: 30, top: 20, width: 1000, height: 700 };
  let listener;
  const main = {
    on(name, callback) { assert.equal(name, 'windowRectChange'); listener = callback; },
    off(name, callback) { assert.equal(name, 'windowRectChange'); assert.equal(callback, listener); events.push(['off']); },
    getWindowProperties: () => ({ windowRect: rect }),
    getUIContext: () => ({ vp2px: (value) => value }),
    getWindowStatus: () => 0,
  };
  const child = {
    setUIContent: async (name) => events.push(['load', name]),
    setWindowFocusable: async (value) => events.push(['focus', value]),
    resize: async (width, height) => events.push(['size', width, height]),
    moveWindowTo: async (x, y) => events.push(['position', x, y]),
    showWindow: async () => events.push(['show']),
    destroyWindow: async () => events.push(['destroy']),
  };
  const { FloatingCapsule } = load(ets('common/FloatingCapsule.ets'), {
    ...state, window: { WindowStatusType: { FLOATING: 5 } }, deviceInfo: { deviceType: '2in1' },
    Layout,
  });
  return { ...state, FloatingCapsule, instance: new FloatingCapsule(), main, child, rect, events, rectChanged: () => listener({}) };
}

test('capsule preferences drive a non-focusable subwindow and destroy it on hide', async () => {
  const h = windowHarness();
  assert.equal(h.FloatingCapsule.supportedLayout('sm'), true, 'narrow 2-in-1 windows still support the capsule');
  h.FloatingCapsule.publishPreferences({ showCapsule: true, capsuleTranscriptEnabled: false, capsuleTranscriptFontSize: 99 });
  assert.equal(h.values.get('showCapsule'), true);
  assert.equal(h.values.get('capsuleTranscriptEnabled'), false);
  assert.equal(h.values.get('capsuleTranscriptFontSize'), 20);
  h.values.set('navBarBottomVp', 12);
  h.instance.attach({ createSubWindow: async () => h.child }, h.main);
  h.instance.setVisible(true);
  await tick();
  assert.deepEqual(h.events, [['load', 'pages/FloatingCapsulePage'], ['focus', false],
    ['size', 360, 120], ['position', 654, 572], ['show']]);
  assert.equal(h.values.get('capsuleWindowStatus'), 'visible');
  h.rectChanged();
  await tick();
  assert.equal(h.events.filter(([kind]) => kind === 'position').length, 2);
  h.instance.setVisible(false);
  await tick();
  assert.equal(h.values.get('capsuleWindowStatus'), 'hidden');
  assert.deepEqual(h.events.at(-1), ['destroy']);

  for (const pointer of ['showCapsule', 'capsuleTranscriptEnabled', 'capsuleTranscriptFontSize']) {
    assert.ok(settings.includes("'/" + pointer + "'"));
  }
  assert.match(settings, /title: '悬浮窗配置'/);
  assert.match(ets('pages/FloatingCapsulePage.ets'), /this\.transcriptEnabled && this\.transcript\.length > 0/);
  assert.match(ets('pages/FloatingCapsulePage.ets'), /\.fontSize\(this\.transcriptFontSize\)/);
  assert.match(ets('HarmonyApi.ets'), /'dictTranscript', result\.polishedText \|\| result\.rawText/);
  assert.match(shell, /this\.appForeground && this\.showCapsule && !this\.overlayOpen/);
});

test('the 2-in-1 capsule clears the compact dock, or hides if there is no room', async () => {
  const h = windowHarness();
  h.values.set('navBarBottomVp', 12);
  h.instance.attach({ createSubWindow: async () => h.child }, h.main);
  h.instance.setVisible(true);
  await tick();
  for (const [bp, width] of [['md', 750], ['sm', 560]]) {
    h.values.set('bp', bp);
    h.rect.width = width;
    h.rectChanged();
    await tick();
    const [kind, x, y] = h.events.at(-1);
    assert.equal(kind, 'position');
    assert.equal(x, h.rect.left + width - 360 - 16);
    assert.equal(y, 468, 'reserve the compact dock clearance in addition to the indicator inset');
    assert.ok(y + 120 < h.rect.top + h.rect.height - 78 - 12);
  }
  h.rect.height = 100;
  h.rectChanged();
  await tick();
  assert.deepEqual(h.events.at(-1), ['destroy']);
  assert.equal(h.values.get('capsuleWindowStatus'), 'hidden');
  h.rect.height = 700;
  h.rectChanged();
  await tick();
  assert.equal(h.values.get('capsuleWindowStatus'), 'visible');
});

test('detaching invalidates a late subwindow and an unsupported host fails gracefully', async () => {
  const h = windowHarness();
  let resolve;
  const pending = new Promise((done) => { resolve = done; });
  h.instance.attach({ createSubWindow: () => pending }, h.main);
  h.instance.setVisible(true);
  await tick();
  h.instance.detach();
  resolve(h.child);
  await tick();
  assert.deepEqual(h.events, [['off'], ['destroy']]);
  assert.equal(h.values.get('capsuleWindowStatus'), 'hidden');

  let attempts = 0;
  h.instance.attach({ createSubWindow: async () => { attempts++; throw new Error('unsupported'); } }, h.main);
  h.instance.setVisible(true);
  await tick();
  h.rectChanged();
  await tick();
  assert.equal(attempts, 1, 'do not continually retry an unsupported host while resizing');
  assert.equal(h.values.get('capsuleWindowStatus'), 'unavailable');
});

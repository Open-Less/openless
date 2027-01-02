import assert from 'node:assert/strict';
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';
const root = new URL('../../harmony/entry/src/main/', import.meta.url);
const read = (file) => readFileSync(new URL(file, root), 'utf8');
const ets = (file) => read('ets/' + file);
const shell = ets('components/AppShell.ets');
function load(source, globals = {}) {
  const exports = {};
  const js = ts.transpileModule(source.replace(/^import .*;\n/gm, ''), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS }, reportDiagnostics: true,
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
  while (depth > 0) { if (source[end] === '{') depth++; if (source[end] === '}') depth--; end++; }
  return source.slice(start, end);
}
function storage() {
  const values = new Map();
  return { values, AppStorage: { get: (key) => values.get(key) }, Store: { put: (key, value) => values.set(key, value) } };
}

test('the owning window supplies live navigation-bar insets in vp, with teardown guards', async () => {
  const state = storage();
  const { default: EntryAbility } = load(ets('entryability/EntryAbility.ets'), {
    ...state, Boot: {}, UIAbility: class {}, window: { AvoidAreaType: { TYPE_NAVIGATION_INDICATOR: 4 } },
  });
  let callback;
  let ready = false;
  const mainWindow = {
    setWindowLayoutFullScreen: async () => {}, setWindowSystemBarProperties: async () => {},
    getWindowAvoidArea: () => ({ bottomRect: { height: 42 } }),
    getUIContext() { assert.ok(ready); return { px2vp: (px) => px / 2 }; },
    on(name, listener) { assert.equal(name, 'avoidAreaChange'); callback = listener; },
    off(name, listener) { assert.equal(name, 'avoidAreaChange'); assert.equal(listener, callback); },
  };
  const ability = new EntryAbility();
  ability.onWindowStageCreate({ getMainWindowSync: () => mainWindow, loadContent(_page, done) { ready = true; done(); } });
  await new Promise(setImmediate);
  assert.equal(state.values.get('navBarBottomVp'), 21);
  callback({ type: 0, area: { bottomRect: { height: 100 } } });
  assert.equal(state.values.get('navBarBottomVp'), 21);
  callback({ type: 4, area: { bottomRect: { height: 26 } } });
  assert.equal(state.values.get('navBarBottomVp'), 13);
  ability.onWindowStageDestroy();
  callback({ type: 4, area: { bottomRect: { height: 60 } } });
  assert.equal(state.values.get('navBarBottomVp'), 0);
});

test('compact Dock sits directly above the navigation inset without extra bottom padding', () => {
  const { Layout } = load(ets('common/Theme.ets'));
  assert.equal(Layout.dockBarHeight(18), 56);
  assert.equal(Layout.dockBarHeight(0), Layout.dockBarHeight(40), 'native safe area must not be applied twice');
  assert.equal(Layout.dockClearance(), 72);
  for (const bp of ['sm', 'md', 'lg', 'xl']) {
    const { Shell } = load('export class Shell { bp: string; ' + method(shell, 'usesRail') + ' }', { Layout });
    const instance = new Shell(); instance.bp = bp;
    assert.equal(instance.usesRail(), ['lg', 'xl'].includes(bp));
    assert.equal(Layout.dockClearance(18, bp), ['lg', 'xl'].includes(bp) ? 24 : 72);
  }
  assert.equal((shell.match(/Stack\(\{ alignContent: Alignment\.Bottom/g) ?? []).length, 1);
  assert.match(ets('components/ProductNavigation.ets'), /top: 0, bottom: 0/);
  assert.match(ets('entryability/EntryAbility.ets'), /setWindowLayoutFullScreen\(true\)/);
  assert.match(ets('pages/Index.ets'), /expandSafeArea\(\[SafeAreaType\.SYSTEM\], \[SafeAreaEdge\.TOP, SafeAreaEdge\.BOTTOM\]\)/);
  assert.doesNotMatch(shell, /expandSafeArea\(/, 'only Index owns the immersive safe-area policy');
  assert.match(shell, /this\.floatingDock\(\)/);
  assert.doesNotMatch(shell, /\.tabBar\(/);
});

test('voice subwindow code, preferences, page and setting entry points are absent', () => {
  assert.equal(existsSync(new URL('ets/common/FloatingCapsule.ets', root)), false);
  assert.equal(existsSync(new URL('ets/pages/FloatingCapsulePage.ets', root)), false);
  assert.deepEqual(JSON.parse(read('resources/base/profile/main_pages.json')).src, ['pages/Index', 'pages/InputMethodPanel', 'pages/ImeSystemDataPage', 'pages/ImeTextCardPage', 'pages/RemoteMicrophonePage']);
  function scan(dir) {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const file = new URL(entry.name + (entry.isDirectory() ? '/' : ''), dir);
      if (entry.isDirectory()) scan(file);
      else if (entry.name.endsWith('.ets')) assert.doesNotMatch(readFileSync(file, 'utf8'),
        /FloatingCapsule|showCapsule|capsuleTranscript|toggleCapsule|createSubWindow/, file.pathname);
    }
  }
  scan(new URL('ets/', root));
  const { module } = JSON.parse(read('module.json5').replace(/^\s*\/\/.*$/gm, ''));
  assert.deepEqual(module.deviceTypes, ['phone', 'tablet', '2in1']);
  assert.ok(module.abilities.find(ability => ability.name === 'EntryAbility').supportWindowMode.includes('floating'), 'keep the OS main-window mode, not a voice subwindow');
});

test('main-window shortcuts retain exact modifiers, persistence and one action per press', async () => {
  const state = storage();
  let saved = '';
  const pref = { get: async () => saved, put: async (_key, value) => { saved = value; }, flush: async () => {} };
  const KeyCode = { KEYCODE_1: 1, KEYCODE_2: 2, KEYCODE_3: 3, KEYCODE_4: 4, KEYCODE_5: 5, KEYCODE_F8: 108, KEYCODE_F9: 109 };
  const { PcShortcuts } = load(ets('common/PcShortcuts.ets'), { ...state, KeyCode, preferences: { getPreferences: async () => pref } });
  await PcShortcuts.save({}, { dictation: 1, tabs: 2 });
  state.values.clear(); await PcShortcuts.load({});
  assert.deepEqual({ ...PcShortcuts.current() }, { dictation: 1, tabs: 2 });
  const actions = [];
  let blocked = false;
  const { Shell } = load('export class Shell { heldKeys = new Set<number>(); ' + method(shell, 'handleKey') + ' }', {
    PcShortcuts, KeyType: { Down: 0, Up: 1 },
    Nav: { PRIMARY: ['overview', 'history', 'vocab', 'style', 'settings'], blocked: () => blocked, openPrimary: (id) => actions.push(id) },
    PcActions: { toggleDictation: async () => actions.push('dictation') },
  });
  const instance = new Shell();
  const key = (keyCode, modifiers, type = 0) => instance.handleKey({ keyCode, type, metaKey: modifiers.includes('Meta') ? 1 : 0,
    getModifierKeyState: ([modifier]) => modifiers.includes(modifier), stopPropagation() {} });
  key(109, ['Ctrl']); key(109, ['Ctrl']); key(109, [], 1); key(109, ['Ctrl']);
  key(107, ['Meta']); key(1, ['Ctrl']); key(1, ['Meta', 'Shift']); key(1, ['Meta']);
  blocked = true; key(2, ['Meta']);
  assert.deepEqual(actions, ['dictation', 'dictation', 'overview']);
  await PcShortcuts.save({}, { dictation: 2, tabs: 3 });
  assert.equal(PcShortcuts.match({ keyCode: 109, metaKey: 1 }, PcShortcuts.current()), -1);
});

test('keyboard dictation remains wired to the shared main-app service', async () => {
  const state = storage();
  const calls = [];
  const { PcActions } = load(ets('common/PcActions.ets'), {
    ...state, Api: { startDictation: async () => calls.push('start'), stopDictation: async () => calls.push('stop') },
  });
  await PcActions.toggleDictation();
  state.values.set('dictPhase', 'starting'); await PcActions.toggleDictation();
  state.values.set('dictPhase', 'recording'); await PcActions.toggleDictation();
  assert.deepEqual(calls, ['start', 'stop']);
});

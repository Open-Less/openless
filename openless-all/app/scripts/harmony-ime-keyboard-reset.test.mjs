import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import test from 'node:test';
import vm from 'node:vm';

const ts = createRequire(import.meta.url)('typescript');
const read = name => readFileSync(new URL(`../../harmony/entry/src/main/ets/${name}.ets`, import.meta.url), 'utf8');
const session = read('inputmethod/InputSession');
const panel = read('pages/InputMethodPanel');

// Execute real ArkTS methods without loading the device-only ArkUI builders.
function method(source, name) {
  const start = source.search(new RegExp(`^  (?:private )?${name}\\(`, 'm'));
  assert.notEqual(start, -1, name);
  let depth = 0;
  for (let i = source.indexOf('{', start); i < source.length; i++) {
    if (source[i] === '{') depth++;
    if (source[i] === '}' && --depth === 0) return source.slice(start, i + 1);
  }
  assert.fail(name);
}
function probe(source, names, globals = {}) {
  const body = names.map(name => method(source, name)).join('\n');
  const code = ts.transpileModule(`class Probe {${body}}; new Probe()`, {
    compilerOptions: { target: ts.ScriptTarget.ES2022 },
  }).outputText;
  return vm.runInNewContext(code, globals);
}

test('only keyboard hide and editor boundaries publish a fresh reset', () => {
  for (const event of ['attach', 'detach', 'suspendActor']) {
    assert.match(method(session, event), /this\.resetKeyboardUi\(\)/);
  }
  assert.equal(session.match(/this\.resetKeyboardUi\(\)/g).length, 3);
  assert.match(panel, /@LocalStorageProp\('keyboardResetRevision'\) @Watch\('reset'\)/);
  const values = new Map();
  const ui = probe(session, ['resetKeyboardUi'], { imeStorage: {
    get: key => values.get(key), setOrCreate: (key, value) => values.set(key, value),
  } });
  ui.resetKeyboardUi();
  ui.resetKeyboardUi();
  assert.equal(values.get('keyboardResetRevision'), 2);
});

test('restore cached and late preferences, preserve an explicit switch and resize draft', () => {
  let refreshes = 0;
  const ui = probe(panel, ['reset', 'syncDefaultSurface', 'onSurfaceChange', 'clearPreview', 'resize'], {
    panelLayout: { refresh: () => refreshes++ },
  });
  ui.onKeyboardChange = () => {};
  let keyboard = '手写';
  Object.defineProperty(ui, 'keyboard', {
    get: () => keyboard,
    set(value) { if (keyboard !== value) { keyboard = value; ui.onSurfaceChange(); } },
  });
  for (const [surface, expected] of [['pinyin9', '九键'], ['pinyin26', '全键'], ['stroke', '笔画键盘']]) {
    Object.assign(ui, { defaultSurface: surface, zh: false, panel: '定制工具栏', raisedPanel: '剪贴板',
      previewRevision: 1, previewBody: 240, toolbarDraftSlots: ['draft'] });
    ui.resize();
    assert.equal(ui.panel, '定制工具栏');
    assert.equal(ui.previewBody, 240);
    assert.deepEqual(ui.toolbarDraftSlots, ['draft']);
    ui.reset();
    assert.equal(ui.panel, '');
    assert.equal(ui.raisedPanel, '');
    assert.equal(ui.previewBody, -1);
    assert.equal(ui.keyboard, expected);
    ui.defaultSurface = 'pinyin9';
    ui.syncDefaultSurface();
    assert.equal(ui.keyboard, '九键');
    ui.keyboard = '手写';
    ui.defaultSurface = 'pinyin26';
    ui.syncDefaultSurface();
    assert.equal(ui.keyboard, '手写');
  }
  assert.equal(refreshes, 3);
});

test('a retained keyboard dismisses both mode overlays and permits the next tap', () => {
  const source = read('components/ime/ImeKey');
  assert.match(source, /@LocalStorageProp\('keyboardResetRevision'\) @Watch\('resetModeFloat'\)/);
  const key = probe(source, ['resetModeFloat', 'hideModeOverlay', 'tapKey', 'openMode']);
  const removed = [];
  key.getUIContext = () => ({ getOverlayManager: () => ({ removeComponentContent: item => removed.push(item) }) });
  key.showModeOverlay = () => {};
  const overlay = {};
  for (const content of [overlay, undefined]) {
    Object.assign(key, { modeTap: true, modeOpen: true, overlayContent: content, modeGuardUntil: Infinity });
    key.resetModeFloat();
    key.resetModeFloat();
    assert.equal(key.modeOpen, false);
    assert.equal(key.overlayContent, undefined);
    assert.deepEqual(removed, [overlay]);
    key.tapKey();
    assert.equal(key.modeOpen, true);
  }
});

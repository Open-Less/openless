import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';
import { test } from 'node:test';

const read = path => readFileSync(new URL('../../harmony/entry/src/main/ets/' + path, import.meta.url), 'utf8');
function compile(source, globals) {
  const exports = {};
  const result = ts.transpileModule(source.replace(/^import.*\n/gm, ''), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
    reportDiagnostics: true,
  });
  assert.equal(result.diagnostics.length, 0);
  vm.runInNewContext(result.outputText, { exports, ...globals });
  return exports;
}
function languageHarness(disk = new Map()) {
  const state = new Map();
  const store = {
    get: async (key, fallback) => disk.get(key) ?? fallback,
    put: async (key, value) => disk.set(key, value), flush: async () => {},
  };
  const { I18n } = compile(read('common/I18n.ets'), {
    preferences: { getPreferences: async () => store },
    AppStorage: { get: key => state.get(key), setOrCreate: (key, value) => state.set(key, value) },
  });
  return { I18n, state, store, disk };
}

test('L1 has one keyboard entry; its five ordered L3 tasks all pop to the actual keyboard caller', () => {
  const state = new Map([['route', 'settings'], ['detailId', '']]);
  const { Nav } = compile(read('components/Nav.ets'), {
    AppStorage: { get: key => state.get(key) }, Store: { put: (key, value) => state.set(key, value) },
  });
  const roots = Array.from(Nav.settingsItems()).filter(item => item.section);
  assert.equal(roots.filter(item => item.id === 'settings-keyboard').length, 1);
  assert.equal(roots.some(item => /打字设置|添加键盘/.test(item.title)), false);
  const leaves = Array.from(Nav.settingsItems()).filter(item => item.id.startsWith('settings-ime-'));
  assert.deepEqual(leaves.map(item => item.title), ['输入方案与词库', '外观与布局', '按键反馈与手势', '智能辅助与快捷', '跨端与实验能力']);
  assert.equal(leaves.length, 5);
  for (const leaf of leaves) {
    Nav.go('settings-keyboard'); Nav.go(leaf.id);
    assert.equal(Nav.isSecondary(leaf.id), true);
    assert.equal(Nav.rootOf(leaf.id), 'settings');
    assert.equal(Nav.backTarget(leaf.id), 'settings-keyboard');
    Nav.back(); assert.equal(state.get('route'), 'settings-keyboard');
    Nav.back(); assert.equal(state.get('route'), 'settings');
  }
  const settings = read('pages/SettingsPage.ets');
  const keyboard = settings.slice(settings.indexOf('  keyboardGroup()'), settings.indexOf('  typingGroup()'));
  assert.match(keyboard, /if \(this.route === 'settings-keyboard'\)/);
  assert.match(keyboard, /ImeSettings\(\{ group: this.route.substring/);
  const ime = read('components/settings/ImeSettings.ets');
  for (const group of ['schemes', 'layout', 'feedback', 'assist', 'experimental']) {
    assert.ok(ime.includes(`this.group === '${group}'`));
  }
  assert.doesNotMatch(ime, /this.typing/);
});

test('interface language defaults safely, persists three choices and survives a new process', async () => {
  const { I18n, state, disk } = languageHarness();
  await I18n.load({}); assert.equal(state.get('uiLanguage'), 'zh-CN');
  for (const code of ['zh-CN', 'en', 'ja']) {
    await I18n.save({}, code);
    assert.equal(state.get('uiLanguage'), code);
    const cold = languageHarness(disk); await cold.I18n.load({});
    assert.equal(cold.state.get('uiLanguage'), code);
  }
  assert.equal(I18n.t('界面语言', 'ja'), 'インターフェース言語');
  assert.equal(I18n.t('界面语言', 'en'), 'Interface Language');
  assert.equal(I18n.t('界面语言', 'zh-CN'), '界面语言');
  assert.equal(I18n.languageName('ja'), '日本語');
  disk.set('uiLanguage', 'invalid'); await I18n.load({});
  assert.equal(state.get('uiLanguage'), 'zh-CN');
  await assert.rejects(I18n.save({}, 'invalid'));
});

test('language save does not publish before flush, and a failed flush retains the current interface', async () => {
  const { I18n, state, store } = languageHarness();
  await I18n.load({});
  let finish;
  store.flush = () => new Promise(resolve => { finish = resolve; });
  const saving = I18n.save({}, 'ja');
  for (let i = 0; i < 8; i++) await Promise.resolve();
  assert.equal(state.get('uiLanguage'), 'zh-CN');
  finish(); await saving;
  assert.equal(state.get('uiLanguage'), 'ja');
  store.flush = async () => { throw new Error('disk full'); };
  await assert.rejects(I18n.save({}, 'en'), /disk full/);
  assert.equal(state.get('uiLanguage'), 'ja');
});

test('language tap only opens a cancellable native sheet; sky stops follow all five accents and stay flat in dark', () => {
  const settings = read('pages/SettingsPage.ets');
  assert.match(settings, /title: '界面语言'[\s\S]*onTap: \(\) => \{ this.languageOpen = true; \}/);
  assert.match(settings, /bindSheet\(\$\$this.languageOpen/);
  assert.match(settings, /ForEach\(\['zh-CN', 'en', 'ja'\]/);
  assert.match(settings, /await I18n.save[\s\S]*this.languageOpen = false/);
  assert.match(settings, /this.overlayFlag = this.languageOpen \|\|/);
  assert.doesNotMatch(settings, /cycle.*[Ll]ang/);
  const canvas = read('pages/Index.ets');
  assert.match(canvas, /Palette.canvasAccent\(this.accentIndex\)/);
  assert.doesNotMatch(read('components/AppShell.ets'), /linearGradient/);
  const root = new URL('../../harmony/entry/src/main/resources/', import.meta.url);
  const light = JSON.parse(readFileSync(new URL('base/element/color.json', root))).color;
  const dark = JSON.parse(readFileSync(new URL('dark/element/color.json', root))).color;
  const names = ['blue', 'sky', 'cyan', 'indigo', 'emerald'].map(name => 'c_canvas_accent_' + name);
  assert.equal(new Set(names.map(name => light.find(color => color.name === name).value)).size, 5);
  for (const name of names) assert.equal(dark.find(color => color.name === name).value, '#000000');
});

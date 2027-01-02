import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';
import { navigationGlobals } from './harmony-ui-test-globals.mjs';

const read = (file) => readFileSync(new URL(`../../harmony/entry/src/main/ets/${file}`, import.meta.url), 'utf8');
const html = readFileSync(new URL('../../../docs/design/mobile-ui-wireframe.html', import.meta.url), 'utf8');
const settings = read('pages/SettingsPage.ets');
function choices() {
  const source = read('components/settings/SettingsControls.ets');
  const controller = source.slice(source.indexOf('export struct SettingsChoiceRow'), source.indexOf('  build() {'))
    .replace('export struct', 'export class')
    .replace(/@(StorageLink|Watch)\('[^']*'\)\s*|@(State|Prop)\s*/g, '') + '\n}';
  const result = ts.transpileModule(controller, { compilerOptions: {
    target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS,
  }, reportDiagnostics: true });
  assert.deepEqual(result.diagnostics, []);
  const exports = {};
  vm.runInNewContext(result.outputText, { exports, ...navigationGlobals() });
  return new exports.SettingsChoiceRow();
}

test('native Select rejects invalid/current values and only the owner commits selection', () => {
  const row = choices();
  const writes = [];
  row.items = ['永久保留', '7 天', '30 天', '90 天'];
  row.onSelect = (index) => writes.push(index);
  row.choose(-1); row.choose(4); row.choose(0); row.choose(1.5); row.choose(NaN);
  assert.deepEqual(writes, []);
  row.choose(2);
  assert.deepEqual(writes, [2]);
  assert.equal(row.selected, 0, 'a failed persistence operation leaves the owner-confirmed value unchanged');
  row.selected = 2;
  row.choose(2);
  assert.deepEqual(writes, [2]);
});

test('native settings switches retain the palette and request-only Core-confirmed consent', () => {
  const kit = read('components/Kit.ets');
  const source = kit.slice(kit.indexOf('export struct SettingSwitch'), kit.indexOf('/** Back affordance'));
  assert.match(source, /Toggle\(\{ type: ToggleType\.Switch, isOn: this\.checked \}\)/);
  assert.match(source, /\.width\(51\)\.height\(31\)/);
  assert.doesNotMatch(source, /Circle\(|thumbX|animateTo|\.fill\(/);
  assert.match(source, /accessibilityRole\(AccessibilityRoleType\.SWITCH\)/);
  assert.match(source, /hitTestBehavior\(HitTestMode\.None\)/);
  assert.match(source, /focusable\(false\)/);
  assert.match(source, /accessibilityLevel\('no-hide-descendants'\)/);
  assert.match(source, /Button\(\{ type: ButtonType\.Normal \}\)/);
  assert.match(source, /stopButtonKeyBubbling\(event\)/);
  assert.doesNotMatch(source, /onChange\(|activateOnKey|nativeChange/);
  const controller = source.slice(0, source.indexOf('  build() {'))
    .replace('export struct', 'export class')
    .replace(/@(StorageLink|Watch)\('[^']*'\)\s*|@(State|Prop)\s*/g, '') + '\n}';
  const { outputText } = ts.transpileModule(controller, { compilerOptions: {
    target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS,
  } });
  const exports = {};
  vm.runInNewContext(outputText, { exports });
  const row = new exports.SettingSwitch();
  const requests = [];
  row.onToggle = (value) => requests.push(value);
  row.requestOnly = true;
  row.requestChange();
  assert.equal(row.checked, false, 'a password/consent request does not turn on the switch');
  assert.deepEqual(requests, [true]);
  row.checked = true; // Only the owning page/Core commits the visual value.
  row.requestChange();
  assert.equal(row.checked, true, 'disabling also waits for the owner');
  assert.deepEqual(requests, [true, false]);
  row.requestOnly = false;
  row.requestChange();
  assert.equal(row.checked, true, 'ordinary settings also wait for a successful Core/flush acknowledgement');
  assert.deepEqual(requests, [true, false, false]);
});

test('settings card surfaces follow HTML radius, canvas variants and flat dark resources', () => {
  const section = read('components/settings/SettingsSection.ets');
  assert.match(html, /--r-card: 24px/);
  assert.match(section, /radius: number = 24/);
  assert.match(section, /Column\(\{ space: 8 \}\)/);
  assert.match(section, /SubHeader\(\{ primaryTitle: I18n\.t\(this\.title, this\.uiLanguage\) \}\)/);
  assert.match(section, /shadow\(\{ radius: 10, offsetX: 0, offsetY: 2/);
  assert.match(section, /color: \$r\('app\.color\.c_settings_plain_shadow'\)/);
  assert.doesNotMatch(settings, /radius: section === '账户' \? 24 : 16/);
  const resources = (variant, file) => JSON.parse(readFileSync(new URL(`../../harmony/entry/src/main/resources/${variant}/element/${file}.json`, import.meta.url), 'utf8'))[file];
  for (const variant of ['base', 'dark']) {
    const colors = new Map(resources(variant, 'color').map(({ name, value }) => [name, value]));
    const widths = new Map(resources(variant, 'float').map(({ name, value }) => [name, value]));
    assert.equal(colors.get('c_settings_sky_surface'), variant === 'base' ? '#E6FFFFFF' : '#1C1C1E');
    assert.equal(colors.get('c_settings_plain_surface'), variant === 'base' ? '#F8F9FB' : '#1C1C1E');
    assert.equal(colors.get('c_settings_plain_shadow'), variant === 'base' ? '#0B0F172A' : '#00000000');
    assert.equal(widths.get('settings_sky_border_width'), variant === 'base' ? '0.75vp' : '0.5vp');
    assert.equal(widths.get('settings_plain_border_width'), variant === 'base' ? '1vp' : '0.5vp');
  }
});

test('choice controls use official Select and list content without a parallel modal lifecycle', () => {
  const source = read('components/settings/SettingsControls.ets');
  assert.match(source, /Select\(this\.options\(\)\)/);
  assert.match(source, /\.selected\(this\.selected\)/);
  assert.match(source, /\.onSelect\(\(index: number\) => this\.choose\(index\)\)/);
  assert.match(source, /ComposeListItem\(/);
  assert.doesNotMatch(source, /bindSheet|CustomDialog|acquireOverlay|overlayFlag/);
  for (const file of ['pages/SettingsPage.ets', 'pages/CredentialsPage.ets']) {
    assert.doesNotMatch(read(file), /dragBar: true|showClose: true|AlertDialog\./, file);
  }
});

test('developer mode is the real pipeline/provider editor within the retained settings shell', () => {
  const nav = read('components/Nav.ets');
  assert.match(nav, /id: 'settings-advanced', title: '开发者模式'[\s\S]*?groups: \[\]/);
  assert.match(settings, /this\.route === 'settings-advanced'\) \{\s*CredentialsPage\(\{ onPreferencesChanged: \(\) => this\.onModelChange\(\)/);
  const editor = read('pages/CredentialsPage.ets');
  for (const text of ['处理管线', '传统模式', '多模态模型', '自动润色', '多模态音频直出', '端到端音频理解与润色']) {
    assert.ok(html.includes(text), `${text} has HTML evidence`);
    assert.ok(editor.includes(text), `${text} is rendered natively`);
  }
  assert.match(editor, /showHeader: this\.route !== 'settings-advanced'/);
  assert.match(editor, /AppearanceSegment\(\{ items: \[this\.t\('传统模式'\), this\.t\('多模态模型'\)\]/);
  assert.match(settings, /Nav\.go\('settings-diagnostics'\)/, 'diagnostics remain reachable from help');
});

test('privacy/license use qualified disclosures and help is independently reachable', () => {
  const legal = read('components/settings/SupportDocument.ets');
  for (const text of ['主动使用听写或录音功能时使用麦克风', '不在后台轮询剪贴板', '普通打字不作为云端模型请求发送', '第三方服务', '云端快照']) {
    assert.ok(legal.includes(text), `${text} exists in the privacy document`);
  }
  for (const text of ['特别鸣谢', '第三方组件', 'SQLite', 'Serde / serde_json', 'Tokio', 'Rustls', 'rusqlite']) {
    assert.ok(settings.includes(text), `${text} exists in ArkUI`);
  }
  assert.match(read('components/Nav.ets'), /id: 'settings-help', title: '帮助中心'/);
  assert.match(settings, /RowItem\(\{ title: this\.versionLabel\(\), symbol: 'doc'/);
  assert.match(settings, /title: '本机数据'/);
  assert.match(settings, /title: 'librime', value: 'BSD-3-Clause'/);
  assert.match(settings, /title: 'Open Runde', value: 'OFL-1.1'/);
  assert.doesNotMatch(settings, /title: 'Dictus iOS'|title: 'ios-keyboard-dictation'/);
  assert.match(settings, /items: \['天蓝渐变', '纯净灰白'\]/);
  assert.doesNotMatch(settings, /SettingsChoiceRow\(\{ title: '界面语言'/, 'single supported language must not open a fake picker');
});

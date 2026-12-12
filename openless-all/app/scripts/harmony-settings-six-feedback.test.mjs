import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import vm from 'node:vm';
import { uiTestGlobals } from './harmony-ui-test-globals.mjs';
import ts from 'typescript';
import { test } from 'node:test';
const read = (path) => readFileSync(new URL(`../../harmony/entry/src/main/ets/${path}`, import.meta.url), 'utf8');
const settings = read('pages/SettingsPage.ets');
const shell = read('components/AppShell.ets');
const presentation = read('components/settings/AccountPresentation.ets');
const html = readFileSync(new URL('../../../docs/design/mobile-ui-wireframe.html', import.meta.url), 'utf8');
function section(source, a, b) { return source.slice(source.indexOf(a), source.indexOf(b, source.indexOf(a) + a.length)); }
function controller(Api = {}) {
  const source = settings.slice(0, settings.indexOf('  // ── View'))
    .replace(/^import[\s\S]*?from '[^']+';\n/gm, '')
    .replace(/^@Component\n/gm, '')
    .replace(/@(StorageLink|Watch)\('[^']*'\)\s*/g, '').replace(/@State\s+/g, '')
    .replace('export struct SettingsPage', 'export class SettingsPage') + '\n}\n';
  const { outputText } = ts.transpileModule(source, { compilerOptions: {
    target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS,
  } });
  const exports = {};
  vm.runInNewContext(outputText, { exports, ...uiTestGlobals, Api, console, Scroller: class {},
    PcShortcuts: { defaults: () => ({}) }, notify() {} });
  return new exports.SettingsPage();
}

test('feedback 1/2: root has one right-hand search action, no refresh and no always-visible list search', () => {
  const build = section(settings, '  build() {', '  rootToolbar() {');
  assert.match(build, /showHeader: false/);
  assert.doesNotMatch(build, /actionLabel:|actionSymbol:|this\.searchBar\(\)/);
  const toolbar = section(settings, '  rootToolbar() {', '  searchBar() {');
  assert.match(toolbar, /if \(this\.settingsSearchOpen\)/);
  assert.match(toolbar, /this\.searchBar\(\)/);
  assert.match(toolbar, /Blank\(\)\.layoutWeight\(1\)[\s\S]*symbol: 'search'/);
  assert.doesNotMatch(toolbar, /Text\('设置'\)/, 'no permanently duplicated inline L1 title');
  const root = section(settings, '  rootBody() {', '  wideBody() {');
  assert.equal((root.match(/Text\(I18n.t\('设置', this.uiLanguage\)\)/g) ?? []).length, 1, 'retain one large L1 title');
  assert.match(toolbar, /accessibilityText\('搜索设置'\)/);
  assert.match(settings, /placeholder: I18n.t\('搜索设置项…', this.uiLanguage\)/);
  const page = controller();
  assert.equal(page.settingsSearchOpen, false);
  page.toggleSettingsSearch(); assert.equal(page.settingsSearchOpen, true);
  page.query = 'GitHub'; page.toggleSettingsSearch();
  assert.equal(page.settingsSearchOpen, false); assert.equal(page.query, '');
});

test('feedback 3: hero, GitHub, OFF-state E2EE rows, separate sign-out; snapshots no longer corrupt the account stack', () => {
  const body = section(settings, '  accountGroup() {', '  accountAuthorization() {');
  const expected = ['AccountHero(', "title: 'GitHub'", "title: '端到端加密云同步 (E2EE)'",
    "title: '同步服务器'", "title: '加密云同步'", "label: '自动加密同步'", "'设置同步密码并开启'", "label: '退出 GitHub 账户'"];
  assert.match(body, /退出自建同步账户/);
  assert.match(body, /锁定加密同步/);
  let cursor = -1;
  for (const token of expected) { const next = body.indexOf(token); assert.ok(next > cursor, token); cursor = next; }
  assert.doesNotMatch(body, /title: '网络'|title: '上次同步'|上传本机偏好|从云端恢复|SettingsProfileRow/);
  assert.match(settings, /diagnosticsGroup\(\) \{\s*this\.legacySnapshotGroup\(\)/);
  assert.doesNotMatch(body, /暂未接入|enabled\(false\)/);
  assert.match(body, /onToggle:.*toggleEncrypted/);
  assert.match(body, /onTap:.*preparePassword/);
  assert.match(body, /this.encrypted\?\.keyState === 'locked'/);
  assert.doesNotMatch(body, /自动同步已开启|0 冲突/);
});

test('feedback 4: sole shell toolbar vertically centers back/title/account refresh, other settings L2 have no refresh', async () => {
  const toolbar = section(shell, 'if (Nav.isSecondary(this.route)', '            Row() {\n              Column()');
  assert.match(toolbar, /Stack\(\{ alignContent: Alignment.Center \}\)/);
  assert.match(toolbar, /Text\(I18n.t\(Nav.label\(this.route\), this.uiLanguage\)\)/);
  assert.match(toolbar, /PageBackBar\([\s\S]*circular: true/);
  assert.match(toolbar, /if \(this.route === 'settings-account'\)/);
  assert.match(toolbar, /accessibilityText\('刷新账户状态'\)/);
  assert.match(toolbar, /alignItems\(VerticalAlign.Center\)/);
  assert.match(toolbar, /\.height\(Size.touch\)/);
  assert.match(read('components/Kit.ets'), /if \(this.circular\) \{\s*IconButton\(\{ symbol: 'chevron_left'/);
  let reads = 0, resolve;
  const page = controller({ marketplaceAuthStatus: async () => { reads++; await new Promise(r => { resolve = r; }); return { signedIn: false }; } });
  page.route = 'settings-account';
  const first = page.refreshAccount(); const second = page.refreshAccount();
  assert.equal(reads, 1); assert.equal(page.settingsAccountBusy, true);
  resolve(); await Promise.all([first, second]);
  assert.equal(page.settingsAccountBusy, false);
});

test('feedback 5: logged-out lock prompt and logged-in 58vp orbit are distinct original card layouts', () => {
  for (const text of ['未登录 GitHub，仅在本机保存词典与风格', '前往登录']) {
    assert.ok(html.includes(text)); assert.ok(presentation.includes(text));
  }
  assert.match(presentation, /https:\/\/github.com\/' \+ this.name/);
  assert.match(presentation, /alt\(\$r\('app.media.account_user'\)\)\.width\(58\)\.height\(58\)/);
  assert.match(presentation, /account_user'\)\)\.width\(28\)\.height\(28\)/);
  const loggedOut = section(presentation, "Text('未登录 GitHub", '/** renderAccountScreen');
  assert.match(loggedOut, /Text\('前往登录'\)[\s\S]*onClick\(\(\) => this.onTap\(\)\)/);
  assert.doesNotMatch(loggedOut, /Button\('前往登录'|onKeyEvent/);
  assert.match(presentation, /width\(40\)\.height\(40\)\.borderRadius\(12\)/);
  assert.match(presentation, /left: 14, right: 14, top: 12, bottom: 12/);
  assert.match(presentation, /left: 16, right: 16, top: 14, bottom: 14/);
  assert.match(presentation, /fontSize\(20\)\.fontWeight\(650\)/);
  execFileSync(process.execPath, [new URL('../../harmony/scripts/extract-account-icons.mjs', import.meta.url).pathname, '--check']);
});

test('feedback 6: account static copy is sourced from HTML, with real OAuth values instead of sample identities/codes', () => {
  for (const text of ['欢迎使用 OpenLess', '登录 GitHub 开启跨设备云同步', 'GitHub 已验证 · 重启保持登录']) {
    assert.ok(html.includes(text)); assert.ok(presentation.includes(text));
  }
  for (const text of ['使用 GitHub 登录', '端到端加密云同步 (E2EE)', '加密云同步',
    '设置同步密码', '同步服务器', '打开 GitHub 授权网页', '取消登录']) {
    assert.ok(html.includes(text)); assert.ok(settings.includes(text));
  }
  assert.match(settings, /this.loginVerificationUri = this.loginSnapshot.uri/);
  assert.match(settings, /this.loginCode = this.loginSnapshot.code/);
  const controller = read('data/LoginSession.ets');
  assert.match(controller, /state.uri = LoginSession.flow\?\.verificationUri/);
  assert.match(controller, /state.code = LoginSession.flow\?\.userCode/);
  assert.doesNotMatch(settings + presentation, /appergb|WDJB-MJHT|842/);
  assert.match(presentation, /width\(84\)\.height\(84\)/);
});

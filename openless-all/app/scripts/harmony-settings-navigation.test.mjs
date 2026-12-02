import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';

const read = (file) => readFileSync(new URL(`../../harmony/entry/src/main/ets/${file}`, import.meta.url), 'utf8');
const settings = read('pages/SettingsPage.ets');
const shell = read('components/AppShell.ets');
function compile(source, globals = {}) {
  const clean = source.replace(/^import[\s\S]*?from '[^']+';\n/gm, '')
    .replace(/^@Component\n/gm, '')
    .replace(/@(StorageLink|Watch)\('[^']*'\)\s*/g, '')
    .replace(/@State\s+/g, '');
  const result = ts.transpileModule(clean, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
    reportDiagnostics: true,
  });
  assert.equal(result.diagnostics?.length ?? 0, 0);
  const exports = {};
  vm.runInNewContext(result.outputText, { exports, console, ...globals });
  return exports;
}
function harness(Api = {}) {
  const state = new Map([['route', 'settings'], ['detailId', '']]);
  const { Nav } = compile(read('components/Nav.ets'), {
    AppStorage: { get: (key) => state.get(key) },
    Store: { put: (key, value) => state.set(key, value) },
  });
  const { Layout } = compile(read('common/Theme.ets'));
  const controller = settings.slice(0, settings.indexOf('  // ── View'))
    .replace('export struct SettingsPage', 'export class SettingsPage') + '\n}\n';
  class Scroller {
    offset = 0;
    scrollTo({ yOffset }) { this.offset = yOffset; }
  }
  const { SettingsPage } = compile(controller, {
    Nav, Layout, Scroller, Api,
    PcShortcuts: { defaults: () => ({ dictation: 0, capsule: 0, tabs: 0 }) },
    notify() {},
  });
  const page = new SettingsPage();
  const syncRoute = () => {
    const next = state.get('route');
    if (next !== page.route) { page.route = next; page.onSettingsRoute(); }
  };
  return { Nav, Layout, page, state,
    go: (route) => { Nav.go(route); syncRoute(); },
    back: () => { const result = Nav.back(); syncRoute(); return result; },
  };
}

test('Settings L1 owns six explicit L2 routes, and each existing functional group has one owner', () => {
  const { Nav, page, go } = harness();
  const entries = Array.from(Nav.settingsItems());
  assert.deepEqual(entries.map((entry) => entry.id), [
    'settings-models', 'settings-keyboard', 'settings-general',
    'settings-account', 'settings-desktop', 'settings-advanced',
  ]);
  assert.deepEqual(Array.from(page.visibleIds()), [], 'L1 must not render flat setting controls');
  const allGroups = [];
  for (const entry of entries) {
    assert.equal(Nav.known(entry.id), true);
    assert.equal(Nav.isSettings(entry.id), true);
    assert.equal(Nav.isSecondary(entry.id), true);
    assert.equal(Nav.rootOf(entry.id), Nav.SETTINGS);
    go(entry.id);
    assert.equal(page.pageTitle(), entry.title);
    assert.deepEqual(Array.from(page.visibleIds()), Array.from(entry.groups));
    allGroups.push(...entry.groups);
  }
  assert.deepEqual(allGroups.sort(), [
    'models', 'keyboard', 'appearance', 'help', 'account',
    'shortcuts', 'capsule', 'privacy', 'diagnostics',
  ].sort());
  assert.equal(new Set(allGroups).size, allGroups.length, 'no duplicated group across unrelated pages');
  assert.equal(Nav.known('settings-unknown'), false);
});

test('root search matches visible titles and row keywords, L2 search stays in the selected category', () => {
  const { page, go } = harness();
  for (const [query, route] of [
    ['外观与通用', 'settings-general'], ['麦克风电平', 'settings-models'],
    ['翻译输出语言', 'settings-keyboard'], ['GitHub', 'settings-account'],
    ['快捷键', 'settings-desktop'], ['导出诊断日志', 'settings-advanced'],
  ]) {
    page.query = query;
    assert.ok(page.navEntries().some((entry) => entry.id === route), query);
  }
  page.query = '翻译输出语言';
  assert.deepEqual(Array.from(page.navEntries(), (entry) => entry.id), ['settings-keyboard']);
  page.query = 'xxxxxxxx';
  assert.equal(page.nothingMatched(), true);
  page.query = '版本';
  assert.equal(page.rootVersionVisible(), true);
  assert.equal(page.nothingMatched(), false);
  go('settings-advanced');
  assert.equal(page.rootVersionVisible(), true, 'hidden L1 content must not shrink based on the L2 route');
  assert.deepEqual(Array.from(page.visibleIds()), ['privacy', 'diagnostics'], 'root query never filters a pushed page');
  page.detailQuery = '诊断';
  assert.deepEqual(Array.from(page.visibleIds()), ['diagnostics']);
  page.detailQuery = '麦克风';
  assert.deepEqual(Array.from(page.visibleIds()), ['privacy'], 'permission keyword only, not the models group');
  page.detailQuery = '颜色模式';
  assert.equal(page.nothingMatched(), true);
  go('settings-general');
  assert.equal(page.detailQuery, '');
  page.detailQuery = '颜色模式';
  assert.deepEqual(Array.from(page.visibleIds()), ['appearance']);
});

test('L2 back restores L1 search/scroll and tool setup returns to the exact settings category', () => {
  const { Nav, page, state, go, back } = harness();
  page.query = '模型';
  page.rootScroller.offset = 176;
  go('settings-models');
  page.detailQuery = '输入设备';
  assert.equal(back(), true);
  assert.equal(state.get('route'), Nav.SETTINGS);
  assert.equal(page.query, '模型');
  assert.equal(page.rootScroller.offset, 176);
  for (const tool of [Nav.CREDENTIALS, Nav.LOCALASR]) {
    go('settings-models');
    go(tool);
    assert.equal(Nav.backTarget(tool), 'settings-models');
    back();
    assert.equal(state.get('route'), 'settings-models');
    back();
    assert.equal(state.get('route'), Nav.SETTINGS);
  }
  go('settings-account');
  state.set('overlayOpen', true);
  back();
  assert.equal(state.get('route'), 'settings-account', 'modal back must not pop the settings page');
  state.set('overlayOpen', false);
  back();
  assert.equal(state.get('route'), Nav.SETTINGS);
});

test('phone/tablet/PC reflow does not reset category or root state; PC controls stay reachable at narrow widths', () => {
  const { page, state, go } = harness();
  page.query = '悬浮窗';
  page.rootScroller.offset = 90;
  go('settings-desktop');
  page.detailQuery = '快捷键';
  for (const [bp, wide] of [['sm', false], ['md', false], ['lg', true], ['xl', true], ['sm', false]]) {
    page.bp = bp;
    assert.equal(page.isWide(), wide);
    assert.equal(state.get('route'), 'settings-desktop');
    assert.equal(page.detailQuery, '快捷键');
    assert.equal(page.query, '悬浮窗');
    assert.equal(page.rootScroller.offset, 90);
    assert.deepEqual(Array.from(page.visibleIds()), ['shortcuts']);
  }
  assert.match(shell, /Nav\.isSettings\(this\.route\)/);
  assert.equal(shell.match(/SettingsPage\(\)/g)?.length, 1, 'one settings host across all settings routes');
  assert.match(shell, /Nav\.isSecondary\(this\.route\)/, 'route ownership hides the compact L2 Dock');
  assert.match(settings, /\.visibility\(this\.isRoot\(\) \? Visibility\.Visible : Visibility\.None\)/);
  assert.match(settings, /Scroll\(this\.rootScroller\)/);
  const root = settings.slice(settings.indexOf('  rootBody()'), settings.indexOf('  detailBody()'));
  assert.doesNotMatch(root, /this\.groups\(\)|this\.versionVisible\(\)|this\.nothingMatched\(\)/);
  assert.match(root, /bottom: Layout\.dockClearance\(this\.navBarBottomVp, this\.bp\)/);
  const detail = settings.slice(settings.indexOf('  detailBody()'), settings.indexOf('  settingsIndex()'));
  assert.doesNotMatch(detail, /dockClearance/);
  assert.match(settings, /bottom: Math\.max\(0, this\.navBarBottomVp\)/, 'compact L2 search clears the navigation bar');
});

test('a delayed microphone start is stopped after leaving its L2, including a leave-and-return race', async () => {
  for (const returnToModels of [false, true]) {
    const calls = [];
    let finishStart;
    const { page, go } = harness({
      startMicrophoneMonitor: () => {
        calls.push('start');
        return new Promise((resolve) => { finishStart = resolve; });
      },
      stopMicrophoneMonitor: async () => { calls.push('stop'); },
    });
    page.viewActive = true;
    await page.toggleMicTest();
    assert.deepEqual(calls, [], 'L1 cannot start monitoring');
    go('settings-models');
    const starting = page.toggleMicTest();
    go('settings-general');
    if (returnToModels) go('settings-models');
    finishStart();
    await starting;
    assert.deepEqual(calls, ['start', 'stop']);
    assert.equal(page.micTesting, false);
    assert.equal(page.micChanging, false);
  }
});

test('category changes release microphone/login resources, while writes use confirmed backend snapshots', async () => {
  let resolveWrite;
  const { page, go } = harness({
    writeBool: () => new Promise((resolve) => { resolveWrite = resolve; }),
  });
  const cleanup = [];
  page.stopMicTest = () => cleanup.push('mic');
  page.cancelLogin = () => cleanup.push('login');
  go('settings-models');
  assert.deepEqual(cleanup, ['login']);
  cleanup.length = 0;
  go('settings-account');
  assert.deepEqual(cleanup, ['mic']);
  cleanup.length = 0;
  page.micOpen = true;
  page.syncDeleteOpen = true;
  go('settings-general');
  assert.deepEqual(cleanup, ['mic', 'login']);
  assert.equal(page.micOpen, false);
  assert.equal(page.syncDeleteOpen, false);
  page.prefs = { recordAudioForDebug: false };
  const saving = page.writeBool('/recordAudioForDebug', true);
  assert.equal(page.prefs.recordAudioForDebug, false, 'no optimistic persistence state');
  assert.equal(page.busy, true);
  resolveWrite({ preferences: { recordAudioForDebug: true } });
  assert.equal(await saving, true);
  assert.equal(page.prefs.recordAudioForDebug, true);
  assert.equal(page.busy, false);
});

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import { uiTestGlobals } from './harmony-ui-test-globals.mjs';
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
  vm.runInNewContext(result.outputText, { exports, console, ...uiTestGlobals, ...globals });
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
    AppStorage: { get: key => state.get(key), setOrCreate: (key, value) => state.set(key, value) },
    PcShortcuts: { defaults: () => ({ dictation: 0, tabs: 0 }) },
    notify() {},
  });
  const page = new SettingsPage();
  page.getUIContext = () => ({ getHostContext: () => undefined });
  const syncRoute = () => {
    const next = state.get('route');
    if (next !== page.route) { page.route = next; page.onSettingsRoute(); }
  };
  return { Nav, Layout, page, state,
    go: (route) => { Nav.go(route); syncRoute(); },
    back: () => { const result = Nav.back(); syncRoute(); return result; },
  };
}

test('Settings registry owns all prototype L2 routes, and each functional group has one owner', () => {
  const { Nav, page, go } = harness();
  const entries = Array.from(Nav.settingsItems());
  assert.deepEqual(entries.map((entry) => entry.id), [
    'settings-account', 'settings-models', 'settings-keyboard',
    'settings-ime-schemes', 'settings-ime-layout', 'settings-ime-feedback', 'settings-keyboard-typing-test',
    'settings-keyboard-fuzzy', 'settings-ime-assist', 'settings-ime-experimental', 'settings-installation',
    'settings-general', 'settings-desktop', 'settings-help', 'settings-about', 'settings-privacy-policy', 'settings-terms',
    'settings-privacy', 'settings-license', 'settings-advanced', 'settings-diagnostics', 'settings-audio',
  ]);
  assert.deepEqual(Array.from(page.visibleIds()), [], 'L1 must not render flat setting controls');
  const allGroups = [];
  for (const entry of entries) {
    assert.equal(Nav.known(entry.id), true);
    assert.equal(Nav.isSettings(entry.id), true);
    assert.equal(Nav.isSecondary(entry.id), true);
    assert.equal(Nav.rootOf(entry.id), Nav.SETTINGS);
    go(entry.id);
    const compactTitles = { 'settings-help': '帮助', 'settings-privacy': '隐私' };
    assert.equal(page.pageTitle(), compactTitles[entry.id] ?? entry.title);
    assert.deepEqual(Array.from(page.visibleIds()), Array.from(entry.groups));
    if (entry.id.startsWith('settings-ime-') || entry.id.startsWith('settings-keyboard-') || entry.id === 'settings-installation') {
      assert.deepEqual(Array.from(entry.groups), entry.id === 'settings-ime-assist' ? ['keyboard', 'typing'] : ['keyboard']);
    } else allGroups.push(...entry.groups);
  }
  assert.deepEqual(allGroups.sort(), [
    'models', 'keyboard', 'appearance', 'help', 'release', 'policy', 'terms', 'account',
    'shortcuts', 'privacy', 'diagnostics', 'licenses', 'audio',
  ].sort());
  assert.equal(new Set(allGroups).size, allGroups.length, 'no duplicated group across unrelated pages');
  assert.equal(Nav.known('settings-unknown'), false);
});

test('root search matches visible titles and row keywords, L2 search stays in the selected category', () => {
  const { page, go } = harness();
  for (const [query, route] of [
    ['界面语言与外观', 'settings-general'], ['麦克风电平', 'settings-models'],
    ['翻译输出语言', 'settings-ime-assist'], ['GitHub', 'settings-account'],
    ['快捷键', 'settings-desktop'], ['导出诊断日志', 'settings-diagnostics'],
  ]) {
    page.query = query;
    assert.ok(page.navEntries().some((entry) => entry.id === route), query);
  }
  page.query = '导出诊断日志';
  assert.deepEqual(Array.from(page.sectionEntries('帮助与关于'), entry => entry.id), ['settings-diagnostics']);
  page.query = '翻译输出语言';
  assert.deepEqual(Array.from(page.navEntries(), (entry) => entry.id), ['settings-ime-assist']);
  page.query = 'xxxxxxxx';
  assert.equal(page.nothingMatched(), true);
  page.query = '版本';
  assert.equal(page.rootVersionVisible(), false, 'HTML hides the version footer for every nonempty search');
  assert.equal(page.nothingMatched(), false);
  go('settings-diagnostics');
  assert.equal(page.rootVersionVisible(), false, 'footer visibility depends on the root query, not the L2 route');
  assert.deepEqual(Array.from(page.visibleIds()), ['diagnostics'], 'root query never filters a pushed page');
  page.detailQuery = '诊断';
  assert.deepEqual(Array.from(page.visibleIds()), ['diagnostics']);
  go('settings-privacy');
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
  page.query = '快捷键';
  page.rootScroller.offset = 90;
  go('settings-desktop');
  page.detailQuery = '快捷键';
  for (const [bp, wide] of [['sm', false], ['md', false], ['lg', true], ['xl', true], ['sm', false]]) {
    page.bp = bp;
    assert.equal(page.isWide(), wide);
    assert.equal(state.get('route'), 'settings-desktop');
    assert.equal(page.detailQuery, '快捷键');
    assert.equal(page.query, '快捷键');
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
  assert.doesNotMatch(detail, /navBarBottomVp|systemBottomVp/, 'Index owns navigation inset once');
  assert.doesNotMatch(settings.slice(settings.indexOf('  build()'), settings.indexOf('  searchBar()')), /this\.detailSearchBar\(\)/,
    'L2 controls must not acquire an unrelated bottom search toolbar');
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

test('category changes release microphone but preserve process-owned login, while writes use confirmed backend snapshots', async () => {
  let resolveWrite;
  const { page, go } = harness({
    writeBool: () => new Promise((resolve) => { resolveWrite = resolve; }),
  });
  const cleanup = [];
  page.stopMicTest = () => cleanup.push('mic');
  page.cancelLogin = () => cleanup.push('login');
  go('settings-models');
  assert.deepEqual(cleanup, [], 'leaving accounts never cancels OAuth');
  cleanup.length = 0;
  go('settings-account');
  assert.deepEqual(cleanup, ['mic']);
  cleanup.length = 0;
  page.micOpen = true;
  page.syncDeleteOpen = true;
  go('settings-general');
  assert.deepEqual(cleanup, ['mic'], 'only explicit cancellation may remove pending credentials');
  assert.equal(page.micOpen, false);
  assert.equal(page.syncDeleteOpen, false);
  page.prefs = { recordAudioForDebug: false };
  page.settingsRevision = 5;
  const saving = page.writeBool('/recordAudioForDebug', true);
  assert.equal(page.prefs.recordAudioForDebug, false, 'no optimistic persistence state');
  assert.equal(page.busy, true);
  resolveWrite({ preferences: { recordAudioForDebug: true }, revision: 6 });
  assert.equal(await saving, true);
  assert.equal(page.prefs.recordAudioForDebug, true);
  assert.equal(page.busy, false);
  assert.equal(page.settingsRevision, 6);
});

test('embedded pipeline changes and route exit refresh both owners; late reads cannot undo an ACK', async () => {
  const reads = [], writes = [];
  let route = 'multimodal';
  const {page,go} = harness({
    settings: () => new Promise(resolve => reads.push(resolve)),
    activeDictation: async () => ({ pipelineMode: route, speech: route === 'multimodal' ? 'Omni' : '本机语音输入' }),
    writeBool: async (key,value,revision) => {
      writes.push([key,value,revision]);
      return {revision:revision+1,preferences:{[key.slice(1)]:value}};
    },
  });
  page.viewActive = true; page.settingsRevision = 1;
  go('settings-models'); go('settings-advanced'); page.onModelChange();
  go('settings-models');
  assert.equal(page.settingsRevision,-1);
  assert.equal(reads.length,2);
  reads[1]({revision:3, preferences:{harmonySystemSpeechEnabled:false}});
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(page.dictation.speech,'Omni');
  assert.equal(await page.writeBool('/harmonySystemSpeechEnabled',true),false);
  assert.equal(await page.writeBool('/audioEnhancementEnabled',true),true);
  assert.deepEqual(writes,[['/audioEnhancementEnabled',true,3]]);
  reads[0]({revision:2,preferences:{harmonySystemSpeechEnabled:true}});
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(page.settingsRevision,4); assert.equal(page.prefs.audioEnhancementEnabled,true);
  route='traditional'; page.onBackendRevision();
  reads[2]({revision:5,preferences:{harmonySystemSpeechEnabled:false}});
  await new Promise(resolve=>setImmediate(resolve));
  await page.writeBool('/harmonySystemSpeechEnabled',true);
  assert.equal(page.dictation.speech,'本机语音输入');assert.equal(page.settingsRevision,6);
});

test('preference save rejects duplicates, forwards revision, and retains confirmed state on conflict', async () => {
  let finish;
  const calls = [];
  const { page } = harness({ settings: async () => ({revision:13,preferences:{themeMode:'system'}}),
    activeDictation: async () => ({pipelineMode:'multimodal',speech:'Omni'}), writeString: (pointer, value, revision) => {
    calls.push({ pointer, value, revision });
    return new Promise((resolve, reject) => { finish = { resolve, reject }; });
  } });
  assert.equal(await page.writeString('/themeMode', 'dark'), false, 'unloaded settings cannot write');
  page.settingsRevision = 12;
  page.prefs = { themeMode: 'light' };
  const pending = page.writeString('/themeMode', 'dark');
  assert.equal(await page.writeString('/themeMode', 'system'), false, 'duplicate blocked');
  assert.deepEqual(calls, [{ pointer: '/themeMode', value: 'dark', revision: 12 }]);
  finish.reject(new Error('设置已在其他页面更新，请重新读取后重试'));
  assert.equal(await pending, false);
  assert.equal(page.settingsRevision, 13);
  assert.equal(page.prefs.themeMode, 'system');
  assert.equal(page.dictation.speech, 'Omni');
  assert.equal(calls.length, 1, 'no replay after conflict');
  assert.match(page.error, /重新读取/);
  assert.equal(page.busy, false);
});

test('keyboard detail search stays within the selected IME destination', () => {
  const { page, go } = harness();
  go('settings-ime-layout');
  page.detailQuery = '翻译输出语言';
  assert.deepEqual(Array.from(page.visibleIds()), []);
  page.detailQuery = '字号';
  assert.deepEqual(Array.from(page.visibleIds()), ['keyboard']);
  go('settings-ime-assist');
  page.detailQuery = '翻译输出语言';
  assert.deepEqual(Array.from(page.visibleIds()), ['typing']);
  page.detailQuery = '字号';
  assert.deepEqual(Array.from(page.visibleIds()), []);
});

test('L1 groups are filtered without orphan headers; audio is nested and restores voice on back', () => {
  const { page, go, back, state } = harness();
  assert.deepEqual(Array.from(page.sectionEntries('输入与语音'), (entry) => entry.title), ['语音设置', '输入方案与词库', '键盘布局与形态', '按键反馈与手势', '输入习惯', '跨端与实验能力']);
  assert.equal(page.navEntries().some((entry) => entry.id === 'settings-audio'), false);
  page.query = '纠错';
  assert.deepEqual(Array.from(page.sectionEntries('输入与语音'), (entry) => entry.id), ['settings-ime-assist']);
  assert.equal(page.sectionEntries('通用').length, 0);
  go('settings-models'); go('settings-audio'); back();
  assert.equal(state.get('route'), 'settings-models');
  back(); assert.equal(state.get('route'), 'settings');
});

test('retention selector persists numeric days with revision and publishes only confirmed snapshots', async () => {
  const calls = [];
  const { page } = harness({ writeNumber: async (...args) => {
    calls.push(args);
    return { preferences: { historyRetentionDays: 30 }, revision: 4 };
  } });
  page.settingsRevision = 3;
  await page.saveRetention(2);
  assert.deepEqual(calls, [['/historyRetentionDays', 30, 3]]);
  assert.equal(page.retentionIndex(), 2);
  assert.equal(page.settingsRevision, 4);
  await page.saveRetention(-1);
  assert.equal(calls.length, 1);
});

test('cloud mutations fail closed until status is known; delete pins the confirmed revision', async () => {
  const calls = [];
  const { page } = harness({
    cloudSyncUpload: async (...args) => { calls.push(['upload', ...args]); },
    cloudSyncDelete: async (revision) => {
      calls.push(['delete', revision]);
      throw new Error('cloud revision conflict');
    },
  });
  page.syncLoggedIn = true;
  page.syncHasSnapshot = true;
  await page.syncUpload(); await page.syncDelete();
  assert.equal(calls.length, 0, 'unknown cloud state cannot upload or delete');
  page.syncStatusReady = true;
  page.syncDeleteOpen = true;
  page.syncDeleteRevision = 7;
  page.syncRevision = 8;
  await page.syncDelete();
  assert.deepEqual(calls, [['delete', 7]], 'never retarget an open destructive confirmation');
  assert.match(page.syncNote, /revision conflict/);
  assert.equal(page.syncing, false);
  assert.equal(page.syncDeleteOpen, false);
});

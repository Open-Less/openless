// Verify real HarmonyOS ArkTS API & page controllers against strict openless-core wire contracts.
import assert from 'node:assert/strict';
import { I18n, ModelConfiguration } from './harmony-models-fixture.mjs';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import { uiTestGlobals } from './harmony-ui-test-globals.mjs';
import ts from 'typescript';

const root = new URL('../../harmony/entry/src/main/ets/', import.meta.url);
const read = (file) => readFileSync(new URL(file, root), 'utf8');
const tick = () => new Promise((resolve) => setImmediate(resolve));

function compile(source, globals = {}) {
  const exports = {};
  const clean = source
    .replace(/^import[\s\S]*?from '[^']+';\n/gm, '')
    .replace(/^@Component\n/gm, '')
    .replace(/@(StorageLink|Watch)\('[^']*'\)\s*/g, '')
    .replace(/@State\s+/g, '');
  const result = ts.transpileModule(clean, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
    reportDiagnostics: true,
  });
  assert.equal(result.diagnostics?.length ?? 0, 0, 'source must transpile cleanly');
  vm.runInNewContext(result.outputText, { exports, console, ...uiTestGlobals, ...globals });
  return exports;
}

// 1. Api.ets strict Core wire contracts: retranscribe sessionId, readRecording data URL, writePipelineMode.
{
  const calls = [];
  class HarmonyApi {
    async invokeAsync(command, argsJson) {
      const args = JSON.parse(argsJson);
      calls.push({ command, args });
      if (command === 'retranscribe_recording') {
        assert.equal(typeof args.sessionId, 'string', 'retranscribe_recording requires sessionId');
        assert.equal('id' in args, false, 'retranscribe_recording must not send legacy id key');
        return JSON.stringify({ ok: true, value: { text: 'ok', updatedEntry: null } });
      }
      if (command === 'read_audio_recording') {
        assert.equal(typeof args.sessionId, 'string');
        return JSON.stringify({ ok: true, value: 'data:audio/wav;base64,UklGRg==' });
      }
      if (command === 'create_channel') {
        return JSON.stringify({ ok: true, value: 'created-channel-42' });
      }
      if (command === 'list_channels') {
        return JSON.stringify({
          ok: true,
          value: [
            {
              id: 'created-channel-42',
              name: 'My Bailian',
              providerType: 'bailian',
              enabled: true,
              order: 0,
            },
          ],
        });
      }
      if (command === 'get_settings_snapshot') {
        return JSON.stringify({ ok: true, value: { preferences: {}, revision: 1 } });
      }
      if (command === 'update_setting_fields') {
        assert.equal(args.expectedRevision, 1, 'preference writes must use the captured revision');
        return JSON.stringify({
          ok: true,
          value: {
            preferences: {
              pipelineMode: args.edits['/pipelineMode'],
              multimodalPipelineEnabled: args.edits['/multimodalPipelineEnabled'],
            },
            revision: 2,
          },
        });
      }
      return JSON.stringify({ ok: true, value: null });
    }
  }
  const { StyleEditing } = compile(read('data/StyleEditing.ets'));
  const { Api } = compile(read('data/Api.ets'), { HarmonyApi, StyleEditing });

  const retranscribed = await Api.retranscribe('session-123');
  assert.equal(retranscribed.text, 'ok');
  const recording = await Api.readRecording('session-123');
  assert.equal(
    recording.base64,
    'UklGRg==',
    'readRecording must unwrap data:audio/wav;base64, strings',
  );
  const created = await Api.createChannel('asr', 'bailian', 'My Bailian');
  assert.equal(
    created.id,
    'created-channel-42',
    'createChannel must resolve Rust string channel IDs to Channel objects',
  );
  assert.equal(created.providerType, 'bailian');
  const switched = await Api.writePipelineMode('multimodal');
  assert.equal(switched.preferences.pipelineMode, 'multimodal');
  assert.equal(switched.preferences.multimodalPipelineEnabled, true);
  assert.deepEqual(calls.at(-1), {
    command: 'update_setting_fields',
    args: { expectedRevision: 1, edits: { '/pipelineMode': 'multimodal', '/multimodalPipelineEnabled': true, '/harmonySystemSpeechEnabled': false } },
  });
  await Api.saveUpdateChannel('beta', 1);
  assert.deepEqual(calls.at(-1), { command: 'update_setting_fields', args: {
    expectedRevision: 1, edits: { '/updateChannel': 'beta', '/updateChannelExplicit': true },
  } });
  await Api.writeBool('/recordAudioForDebug', true, 1);
  assert.equal(calls.at(-1).args.expectedRevision, 1);
  await Api.addVocabulary('OpenLess', '产品名');
  assert.deepEqual(calls.at(-1), { command: 'add_vocab', args: { phrase: 'OpenLess', note: '产品名' } });
  await Api.addVocabulary('词条');
  assert.deepEqual(calls.at(-1), { command: 'add_vocab', args: { phrase: '词条', note: '' } });
  await Api.marketplace('学术', 'new', 100);
  assert.deepEqual(calls.at(-1), { command: 'marketplace_list', args: { query: '学术', sort: 'new', limit: 100 } });
  await Api.marketplace('', 'popular', Infinity);
  assert.equal(calls.at(-1).args.limit, 50);
  await Api.marketplaceDetail('remote-pack');
  assert.deepEqual(calls.at(-1), { command: 'marketplace_detail', args: { packId: 'remote-pack' } });
}

// 2. AudioPlayback strips data URL prefix defensively before Base64 decoding.
{
  const decoded = [];
  let fd = 0;
  const fs = {
    OpenMode: { CREATE: 1, READ_WRITE: 2, TRUNC: 4, READ_ONLY: 8 },
    openSync: (path) => ({ fd: ++fd, path }),
    writeSync: () => {},
    closeSync: () => {},
  };
  const { AudioPlayback } = compile(read('common/AudioPlayback.ets'), {
    fs,
    util: {
      Base64Helper: class {
        decodeSync(value) {
          decoded.push(value);
          return new Uint8Array([1, 2, 3, 4]);
        }
      },
    },
    media: {
      createAVPlayer: async () => ({
        on() {},
        async prepare() {},
        async play() {},
        async stop() {},
        async release() {},
      }),
    },
  });
  const player = new AudioPlayback();
  await player.play('/cache', 's1', 'data:audio/wav;base64,AAAA', () => {});
  assert.deepEqual(decoded, ['AAAA']);
  await player.stop();
}

// 3. StylePage GitHub device flow handles canonical Core expiresInSecs / intervalSecs fields.
{
  const library = read('pages/LibraryPages.ets');
  const start = library.indexOf('@Component\nexport struct StylePage');
  const source =
    library
      .slice(start, library.indexOf('  build()', start))
      .replace('export struct StylePage', 'export class StylePage') + '\n}\n';
  const timers = new Map();
  let nextTimer = 0;
  const commands = [];
  const Api = {
    marketplaceAuthStatus: async () => ({ signedIn: true }),
    marketplace: async () => [],
    githubDeviceFlowStart: async () => ({
      flowId: 'flow-core',
      userCode: 'ABCD-1234',
      verificationUri: 'https://github.com/login/device',
      expiresInSecs: 900,
      intervalSecs: 5,
    }),
    githubDeviceFlowPoll: async () => {
      commands.push('poll');
      return { kind: 'authorized', login: 'harmony-user' };
    },
    githubDeviceFlowCancel: async (id) => {
      commands.push('cancel:' + id);
    },
    copyText: async () => {},
    openExternalUrl: async () => {},
  };
  const { StyleEditing } = compile(read('data/StyleEditing.ets'));
  const { StylePage } = compile(source, {
    Api,
    Scroller: class { currentOffset() { return { yOffset: 0 }; } },
    StyleEditing,
    notify() {},
    SHEET_CREATE: 'create',
    SHEET_EDIT: 'edit',
    SHEET_DETAIL: 'detail',
    SHEET_MARKET: 'market',
    Layout: { LG: 'lg', XL: 'xl' },
    setTimeout: (cb, delay) => {
      const id = ++nextTimer;
      timers.set(id, { cb, delay });
      return id;
    },
    clearTimeout: (id) => timers.delete(id),
  });
  const page = new StylePage();
  page.viewActive = true;
  await page.startLogin();
  assert.equal(timers.size, 0, 'page must not own OAuth timers');
  page.loginSnapshot = { busy: false, code: '', uri: '', remaining: 0,
    login: 'harmony-user', message: '已登录 harmony-user' };
  page.onLoginSnapshot();
  assert.equal(page.signedIn, true);
  assert.equal(page.loginState, '已登录 harmony-user');
  assert.deepEqual(commands, [], 'process controller owns polling');
}

// 4. SettingsPage cloud sync uses marketplaceAuthStatus, real CloudSyncStatus fields, '{}' UI prefs and GitHub login.
{
  const settingsSource = read('pages/SettingsPage.ets');
  const start = settingsSource.indexOf('@Component\nexport struct SettingsPage');
  const controller =
    settingsSource
      .slice(start, settingsSource.indexOf('  // ── View', start))
      .replace('export struct SettingsPage', 'export class SettingsPage') + '\n}\n';
  const uploads = [];
  const timers = new Map();
  let nextTimer = 0;
  let signedIn = false;
  const Api = {
    settings: async () => ({
      preferences: { themeMode: 'system', translationTargetLanguage: 'English' },
      revision: 1,
    }),
    startupSnapshot: async () => ({ contractVersion: '2.0.0' }),
    platformCapabilities: async () => ({ platform: 'harmony', supportsImeInput: true }),
    network: async () => ({ online: true, latencyMs: 12 }),
    microphoneDevices: async () => [],
    history: async () => [],
    raw: async () => JSON.stringify({ ok: true, value: 'granted' }),
    marketplaceAuthStatus: async () => ({ signedIn }),
    cloudSyncStatus: async () => ({
      schemaVersion: 1,
      revision: 7,
      updatedAt: '2026-11-28T08:00:00Z',
      hasSnapshot: true,
      counts: { dictionary: 12, corrections: 3, stylePacks: 4 },
    }),
    cloudSyncUpload: async (baseRevision, uiPreferencesJson) => {
      uploads.push({ baseRevision, uiPreferences: JSON.parse(uiPreferencesJson) });
    },
    getUpdateChannel: async () => 'stable',
    saveUpdateChannel: async (value, expectedRevision) => {
      assert.equal(expectedRevision, 1);
      return { preferences: { updateChannel: value }, revision: 2 };
    },
    checkUpdate: async (currentVersion, channel) => ({
      currentVersion,
      latestVersion: '2.1.0',
      tagName: 'v2.1.0',
      channel,
      hasUpdate: true,
      publishedAt: '2026-11-28T00:00:00Z',
      releaseUrl: 'https://github.com/Open-Less/openless/releases/tag/v2.1.0',
    }),
    githubDeviceFlowStart: async () => ({
      flowId: 'settings-flow',
      userCode: 'WXYZ-9999',
      verificationUri: 'https://github.com/login/device',
      expiresInSecs: 600,
      intervalSecs: 3,
    }),
    githubDeviceFlowPoll: async () => {
      signedIn = true;
      return { kind: 'authorized', login: 'aeoform' };
    },
    githubDeviceFlowCancel: async () => {},
    marketplaceLogout: async () => {
      signedIn = false;
    },
    copyText: async () => {},
    openExternalUrl: async () => {},
  };
  const { SettingsPage } = compile(controller, {
    Api,
    AppStorage: { get: () => '2.0.2' },
    Appearance: { apply() {} },
    PcShortcuts: { defaults: () => ({ dictation: 0, tabs: 0 }) },
    Layout: { isWide: () => false },
    THEME_IDS: ['system', 'light', 'dark'],
    THEME_LABELS: ['跟随系统', '浅色', '深色'],
    UPDATE_CHANNELS: ['stable', 'beta'],
    UPDATE_CHANNEL_LABELS: ['正式版', 'Beta'],
    LANG_IDS: ['', '简体中文', 'English', '日本語', '한국어'],
    LANG_LABELS: ['关闭翻译', '简体中文', 'English', '日本語', '한국어'],
    Scroller: class { scrollTo() {} },
    GROUP_SPECS: [],
    notify() {},
    setTimeout: (cb, delay) => {
      const id = ++nextTimer;
      timers.set(id, { cb, delay });
      return id;
    },
    clearTimeout: (id) => timers.delete(id),
  });
  const page = new SettingsPage();
  page.getUIContext = () => ({ getHostContext: () => undefined });
  page.viewActive = true;
  await page.loadSyncStatus();
  assert.equal(page.syncLoggedIn, false);
  await page.syncUpload();
  assert.equal(uploads.length, 0, 'signed-out upload must be blocked');

  await page.startLogin();
  assert.equal(timers.size, 0, 'no page-scoped login loop');
  signedIn = true;
  page.loginSnapshot = { busy: false, code: '', uri: '', remaining: 0,
    login: 'aeoform', message: '已登录 aeoform' };
  page.onLoginSnapshot();
  await page.loadSyncStatus();
  assert.equal(page.syncLoggedIn, true);
  assert.equal(page.syncRevision, 7);
  assert.equal(page.syncHasSnapshot, true);
  assert.equal(page.syncLast, '2026-11-28T08:00:00Z');
  assert.match(page.syncCountsText, /词典 12.*纠错 3.*风格 4/);

  await page.syncUpload();
  assert.deepEqual(uploads, [{ baseRevision: 7, uiPreferences: {} }]);

  await page.switchUpdateChannel(1);
  assert.equal(page.updateChannel, 'beta');
  await page.checkForUpdates();
  assert.equal(page.updateAvailable, true);
  assert.match(page.updateNote, /v2\.1\.0/);

  await page.logoutAccount();
  assert.equal(page.syncLoggedIn, false);
  assert.equal(page.syncHasSnapshot, false);

  // Settings must accurately describe HarmonyOS's shipped OpenLessInputMethod extension.
  assert.doesNotMatch(settingsSource, /鸿蒙端没有第三方键盘扩展/);
  assert.match(settingsSource, /OpenLess 鸿蒙输入法/);
}

// 5. TranslationPage writes canonical native languages, never unrelated polish settings.
{
  const tools = read('pages/ToolPages.ets');
  assert.doesNotMatch(
    tools,
    /\/translationEnabled/,
    'UserPreferences has no /translationEnabled field',
  );
  assert.doesNotMatch(
    tools,
    /'zh-CN'/,
    'translationTargetLanguage must use native names like 简体中文 / English',
  );
  const start = tools.indexOf('@Component\nexport struct TranslationPage');
  const controller =
    tools
      .slice(start, tools.indexOf('  build()', start))
      .replace('export struct TranslationPage', 'export class TranslationPage') + '\n}\n';
  const writes = [];
  let revision = 7;
  let prefs = { defaultMode: 'light', translationTargetLanguage: 'English' };
  const catalog = [{ code: 'en', nativeName: 'English' }, { code: 'ja', nativeName: '日本語' }];
  const Api = {
    settings: async () => ({ preferences: { ...prefs }, revision }),
    translationConfig: async () => ({ catalog, targetLanguage: prefs.translationTargetLanguage, effective: true, revision, writable: true }),
    saveTranslationTarget: async (target, expectedRevision) => {
      assert.equal(expectedRevision, revision);
      writes.push([target, expectedRevision]);
      prefs = { ...prefs, translationTargetLanguage: target };
      return { preferences: { ...prefs }, revision: ++revision };
    },
  };
  const { Labels } = compile(read('common/Labels.ets'));
  const { TranslationPage } = compile(controller, {
    Api,
    Labels,
    TranslationTargets: { load: async () => ['English', '日本語'], save: async () => {} },
    notify() {},
    Layout: { LG: 'lg', XL: 'xl' },
  });
  const page = new TranslationPage();
  page.getUIContext = () => ({ getHostContext: () => ({}), getFocusController: () => ({ clearFocus() {} }) });
  page.viewActive = true;
  await page.reload();
  assert.equal(page.translationOn(), true);
  assert.equal(page.targetName(), 'English');
  page.openPicker(); page.draftTarget = '日本語';
  await page.saveTarget();
  assert.deepEqual(writes.at(-1), ['日本語', 7]);
  assert.equal(page.targetName(), '日本語');
  assert.equal(prefs.defaultMode, 'light', 'target changes never modify polish mode');
  page.cancelPicker(); page.openPicker(true); await page.saveTarget();
  assert.deepEqual(writes.at(-1), ['', 8]);
  assert.equal(page.translationOn(), false);
  assert.equal(Labels.polishMode('light'), '轻度润色');
  assert.equal(Labels.polishMode('formal'), '正式表达');
  assert.equal(Labels.provider('iflytek'), '讯飞 RTASR');
  assert.equal(Labels.provider('tencent-cloud'), '腾讯云');
}

// 6. CredentialsPage supports iflytek, tencent-cloud, volcengine, omni fields and pipeline switching.
{
  const credentials = read('pages/CredentialsPage.ets');
  const controller =
    credentials
      .slice(
        credentials.indexOf('export struct CredentialsPage'),
        credentials.indexOf('  // ── Page'),
      )
      .replace('export struct CredentialsPage', 'export class CredentialsPage') + '\n}\n';
  const calls = [];
  let pipelineMode = 'traditional';
  let omniChannels = [];
  const Api = {
    settings: async () => ({
      preferences: { pipelineMode, multimodalPipelineEnabled: pipelineMode === 'multimodal' },
    }),
    credentialStatus: async () => ({ pipelineMode, omniConfigured: true }),
    channels: async (kind) => (kind === 'omni' ? omniChannels : []),
    readCredential: async () => null,
    hasCredential: async () => true,
    providerDescriptors: async (kind) =>
      kind === 'omni'
        ? [
            {
              kind: 'omni',
              providerType: 'gemini',
              labelKey: 'omniGemini',
              defaultEndpoint: 'https://fixture.invalid/v1', defaultModel: 'gemini-fixture',
              authRequirement: 'api_key',
            },
            {
              kind: 'omni',
              providerType: 'not-added',
              labelKey: 'notAdded',
              authRequirement: 'api_key',
            },
          ]
        : [],
    writePipelineMode: async (mode) => {
      pipelineMode = mode;
      calls.push(['pipeline', mode]);
      return {
        preferences: { pipelineMode: mode, multimodalPipelineEnabled: mode === 'multimodal' },
        revision: 2,
      };
    },
    activateOmniProvider: async (id) => {
      calls.push(['activateOmni', id]);
    },
    validateChannel: async (kind, id) => {
      calls.push(['validate', kind, id]);
      return true;
    },
    recordChannelTest: async (...args) => calls.push(['record', ...args]),
    deleteChannel: async (...args) => calls.push(['delete', ...args]),
  };
  const { CredentialsPage } = compile(controller, {
    Api, I18n, ModelConfiguration, Motion: { quick: 0 }, Curve: { EaseOut: 0 },
    Store: { put() {} },
    AppStorage: { get: () => undefined },
    UNSUPPORTED_PROVIDERS: [],
    Labels: { provider: (id) => id },
    notify() {},
  });
  const page = new CredentialsPage();
  page.getUIContext = () => ({ animateTo: (_options, apply) => apply() });
  page.pageActive = true;
  await page.reload();
  assert.equal(page.omniChannels.length, 0, 'provider catalogue is not an added-channel list');
  omniChannels = [{ id: 'gemini', providerType: 'gemini', name: 'Gemini', enabled: true }];
  await page.reload();
  assert.equal(page.omniChannels.length, 1);
  assert.equal(page.omniChannels[0].id, 'gemini');
  assert.equal(page.omniDescriptors.length, 2, 'unconfigured providers remain in the add picker');
  assert.deepEqual(
    Array.from(page.fieldSpecs('asr', 'iflytek'), (s) => s.account),
    ['xfyun.app_id', 'xfyun.api_key', 'asr.model', 'asr.endpoint'],
  );
  assert.deepEqual(
    Array.from(page.fieldSpecs('asr', 'tencent-cloud'), (s) => s.account),
    [
      'tencent_cloud.app_id',
      'tencent_cloud.secret_id',
      'tencent_cloud.secret_key',
      'asr.model',
      'asr.endpoint',
    ],
  );
  assert.deepEqual(
    Array.from(page.fieldSpecs('omni', 'gemini'), (s) => s.account),
    ['omni.api_key', 'omni.model', 'omni.endpoint'],
  );
  await page.switchPipeline(true);
  assert.deepEqual(calls[0], ['pipeline', 'multimodal']);
  assert.equal(page.isMultimodal(), true);
  assert.deepEqual(Array.from(page.providerOptions('omni'), (d) => d.providerType), ['not-added']);
  await page.activateChannel('omni', omniChannels[0]);
  await page.openEdit('omni', omniChannels[0]);
  await page.runTest();
  await page.deleteEditorChannel();
  for (const method of ['validate', 'record', 'delete']) {
    assert.ok(calls.some((c) => c[0] === method && c[1] === 'omni' && c[2] === 'gemini'), method);
  }
  assert.ok(calls.some((c) => c[0] === 'activateOmni' && c[1] === 'gemini'));
}

// 7. OverviewPage respects multimodal omniConfigured, ModelsPage avoids /localAsrEnabled,
//    InputMethodPanel ships no dead '待接入' tiles, and LibraryPages wires vocab edit/reset/dismiss.
{
  const overview = read('pages/OverviewPage.ets');
  assert.doesNotMatch(overview, /Api\.startDictation|Api\.stopDictation|credentialStatus/,
    'home is an informational carousel, not a recorder or fabricated readiness gate');
  assert.match(overview, /Api\.activity\(\)/);
  assert.match(overview, /Api\.history\(\)/);
  const models = read('pages/ModelsPage.ets');
  assert.doesNotMatch(models, /\/localAsrEnabled/);
  const ime = read('pages/InputMethodPanel.ets');
  assert.doesNotMatch(ime, /待接入/, 'IME toolbar must not expose dead placeholder tiles');
  const library = read('pages/LibraryPages.ets');
  assert.match(library, /Api\.updateVocabulary\(/);
  assert.match(library, /Api\.dismissSuggestions\(/);
  assert.match(library, /Api\.resetBuiltinStylePack\(/);
  const credentials = read('pages/CredentialsPage.ets');
  assert.match(credentials, /Api\.setChannelEnabled\(/);
  assert.match(credentials, /Api\.listModels\(/);
}

console.log(
  'Harmony Core wire contracts: retranscribe sessionId, audio data-URL, GitHub device flow, cloud sync, translation, multi-provider credentials and multimodal pipeline passed',
);

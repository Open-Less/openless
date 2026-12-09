import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';
import { navigationGlobals } from './harmony-ui-test-globals.mjs';
import { I18n, ModelConfiguration, MODEL_COPY, descriptor } from './harmony-models-fixture.mjs';

const root = new URL('../../harmony/entry/src/main/ets/', import.meta.url);
const read = (path) => readFileSync(new URL(path, root), 'utf8');
const credentials = read('pages/CredentialsPage.ets');
const unsupported = JSON.parse(credentials.match(/const UNSUPPORTED_PROVIDERS: string\[\] = (\[[\s\S]*?\]);/)[1].replaceAll("'", '"'));
const controller = credentials
  .slice(credentials.indexOf('export struct CredentialsPage'), credentials.indexOf('  // ── Page'))
  .replace('export struct', 'export class')
  .replace(/@(StorageLink|Watch)\('[^']*'\)\s*|@State\s*/g, '') + '\n}';
const compiled = ts.transpileModule(controller, {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  reportDiagnostics: true,
});
assert.deepEqual(compiled.diagnostics, []);

async function harness(mode = 'traditional') {
  const calls = [];
  const values = new Map();
  const selected = {};
  let preferences = { defaultMode: 'light', activeStylePackId: 'builtin.light' };
  const Api = {
    settings: async () => ({ preferences }),
    credentialStatus: async () => ({ pipelineMode: mode, ...selected }),
    channels: async () => [],
    providerDescriptors: async () => [],
    createChannel: async (...args) => {
      calls.push(['create', ...args]);
      return { id: 'new-channel', name: args[2], providerType: args[1], enabled: true };
    },
    renameChannel: async (...args) => calls.push(['rename', ...args]),
    readCredential: async (account, id) => {
      assert.doesNotMatch(account, /api_key|access_key|secret_key/);
      calls.push(['read', account, id]);
      return values.get(account) ?? null;
    },
    hasCredential: async (account, id) => {
      calls.push(['presence', account, id]);
      return values.has(account);
    },
    setCredential: async (...args) => calls.push(['write', ...args]),
    writePipelineMode: async (next) => {
      mode = next;
      return { preferences };
    },
    setDefaultPolishMode: async (defaultMode) => {
      calls.push(['polish', defaultMode]);
      preferences = { defaultMode, activeStylePackId: 'builtin.' + defaultMode };
      return { preferences };
    },
  };
  const exports = {};
  vm.runInNewContext(compiled.outputText, {
    exports, Api, I18n, ModelConfiguration, ...navigationGlobals(), Motion: { quick: 0 }, Curve: { EaseOut: 0 }, UNSUPPORTED_PROVIDERS: unsupported, Store: { put() {} }, Labels: { provider: (id) => id }, notify() {},
  });
  const page = new exports.CredentialsPage();
  page.getUIContext = () => ({ animateTo: (_options, apply) => apply() });
  page.pageActive = true;
  await page.reload();
  return { Api, page, calls, values };
}

test('settings and the speech trial both link to native model configuration', () => {
  const settings = read('pages/SettingsPage.ets');
  const sections = ['语音识别引擎', '采集与权限', '音频处理'];
  let previous = -1;
  for (const title of sections) {
    const position = settings.indexOf(`SettingsSection({ title: '${title}'`);
    assert.ok(position > previous, `${title} follows prototype voice-page order`);
    previous = position;
  }
  assert.doesNotMatch(settings, /id: 'voice'|title: '语音与模型'|title: '大模型与凭据'/);
  for (const title of ['本机语音输入', '自定义 API', '系统语音试用']) {
    assert.ok(settings.includes(title), title);
  }
  const voice = settings.slice(settings.indexOf('  modelsGroup() {'), settings.indexOf('  captureMenu() {'));
  assert.doesNotMatch(voice, /模型与资源|输入设备|麦克风电平/);
  assert.match(voice, /Nav\.go\('settings-advanced'\)/);
  const trial = read('pages/ModelsPage.ets');
  assert.match(trial, /SystemSpeechCard\(/);
  assert.match(trial, /不改变主听写配置/);
  assert.match(trial, /Nav\.go\(Nav\.CREDENTIALS\)/);
});

test('channel rendering and add actions are scoped to the effective pipeline; raw mode is persisted', async () => {
  assert.match(credentials, /if \(this\.isMultimodal\(\)\) \{\s*this\.channelGroup\('omni'\)\s*\} else if \(this\.status\.pipelineMode === 'traditional'\) \{\s*this\.channelGroup\('asr'\)\s*this\.channelGroup\('llm'\)/);
  assert.match(credentials, /label: this\.t\('自动润色'\)/);
  const { page, calls } = await harness();
  page.openCreate('omni');
  assert.equal(page.editorOpen, false);
  assert.equal(page.autoPolish(), true);
  await page.toggleAutoPolish(false);
  assert.equal(page.autoPolish(), false);
  await page.toggleAutoPolish(true);
  assert.equal(page.autoPolish(), true);
  await page.switchPipeline(true);
  assert.equal(page.isMultimodal(), true);
  await page.toggleAutoPolish(false);
  page.openCreate('llm');
  assert.equal(page.editorOpen, false);
  page.openCreate('omni');
  assert.equal(page.editorOpen, true);
  assert.deepEqual(calls, [['polish', 'raw'], ['polish', 'light']]);
});

test('Omni renders only its own model group, never text processing or local LLM', () => {
  const groups = credentials.slice(credentials.indexOf('          if (this.isMultimodal())'),
    credentials.indexOf('\n        }\n      }', credentials.indexOf('          if (this.isMultimodal())')));
  for (const [mode, expected] of [
    ['multimodal', ['omni']], ['traditional', ['asr', 'llm', 'local']], ['deepseek', []],
  ]) {
    const rendered = [];
    vm.runInNewContext(`(function () { ${groups} }).call(page)`, { page: {
      status: { pipelineMode: mode }, isMultimodal: () => mode === 'multimodal',
      channelGroup: (kind) => rendered.push(kind), localModelGroup: () => rendered.push('local'),
    } });
    assert.deepEqual(rendered, expected, mode);
  }
});

test('cloud and local channel actions share one row in test/toggle/edit/delete order', () => {
  for (const builder of ['channelGroup(kind: string)', 'localModelGroup() {']) {
    const start = credentials.indexOf('  ' + builder);
    const body = credentials.slice(start, credentials.indexOf('\n  @Builder', start));
    const testAction = body.indexOf('TextButton({ label: this.t(this.testingChannelId');
    const rowStart = body.lastIndexOf('Row() {', testAction);
    let depth = 1;
    let end = rowStart + 'Row() {'.length;
    for (; depth > 0 && end < body.length; end++) {
      if (body[end] === '{') depth++;
      if (body[end] === '}') depth--;
    }
    const row = body.slice(rowStart, end);
    assert.match(row, /测试渠道/);
    assert.match(row, /停用渠道.*启用渠道/);
    const toggle = row.indexOf('this.toggleChannelEnabled(');
    const edit = row.indexOf("IconButton({ symbol: 'edit'");
    const remove = row.indexOf("IconButton({ symbol: 'close'");
    assert.ok(toggle > row.indexOf('this.testChannel(') && edit > toggle && remove > edit, builder);
    assert.equal((body.match(/this\.toggleChannelEnabled\(/g) ?? []).length, 1);
  }
});

test('inline channel toggle persists both states and respects busy/modal guards', async () => {
  const { page, Api, calls } = await harness();
  Api.setChannelEnabled = async (...args) => calls.push(['enabled', ...args]);
  for (const kind of ['asr', 'llm', 'omni']) {
    for (const enabled of [true, false]) {
      await page.toggleChannelEnabled(kind, { id: kind + '-saved', enabled });
      assert.deepEqual(calls.at(-1), ['enabled', kind, kind + '-saved', !enabled]);
      assert.equal(page.pageBusy, false);
    }
  }
  const count = calls.length;
  for (const [field, value, reset] of [
    ['pageBusy', true, false], ['loading', true, false], ['editorOpen', true, false],
    ['testingChannelId', 'testing', ''],
  ]) {
    page[field] = value;
    await page.toggleChannelEnabled('llm', { id: 'blocked', enabled: true });
    page[field] = reset;
  }
  assert.equal(calls.length, count);
  Api.setChannelEnabled = async () => { throw new Error('toggle failed'); };
  await page.toggleChannelEnabled('llm', { id: 'saved', enabled: true });
  assert.equal(page.error, 'toggle failed');
  assert.equal(page.pageBusy, false);
});

for (const [kind, provider, account] of [
  ['asr', 'volcengine', 'asr.endpoint'], ['llm', 'openai', 'ark.endpoint'], ['omni', 'gemini', 'omni.endpoint'],
]) {
  test(`${kind}: selecting a provider, fetching, testing and cancel do not create a channel`, async () => {
    const { page, calls } = await harness(kind === 'omni' ? 'multimodal' : 'traditional');
    page.openCreate(kind);
    page.chooseProvider(provider);
    page.updateDraft(account, 'https://fixture.invalid');
    await page.fetchModels();
    await page.runTest();
    page.closeEditor();
    assert.deepEqual(calls, []);

    page.openCreate(kind);
    page.chooseProvider(provider);
    page.descriptorsOf(kind).push(descriptor(kind, provider));
    page.updateDraft(page.modelAccountOf(kind), 'fixture-model');
    page.updateDraft(kind === 'llm' ? 'ark.api_key' : kind === 'omni' ? 'omni.api_key' : 'volcengine.access_key', 'fixture-key');
    if (kind === 'asr') page.updateDraft('volcengine.app_key', 'fixture-app');
    page.editorName = 'My channel';
    page.updateDraft(account, 'https://fixture.invalid');
    await page.saveEditor();
    assert.deepEqual(calls, [
      ['create', kind, provider, 'My channel'],
      ['write', kind === 'llm' ? 'ark.api_key' : kind === 'omni' ? 'omni.api_key' : 'volcengine.app_key', kind === 'asr' ? 'fixture-app' : 'fixture-key', 'new-channel'],
      ...(kind === 'asr' ? [['write', 'volcengine.access_key', 'fixture-key', 'new-channel']] : []),
      ['write', page.modelAccountOf(kind), 'fixture-model', 'new-channel'],
      ['write', account, 'https://fixture.invalid', 'new-channel'],
    ]);
  });
}

test('edits seed saved non-secret fields by channel ID; secrets are presence-only', async () => {
  const { page, calls, values } = await harness();
  for (const [account, value] of Object.entries({
    'asr.endpoint': 'wss://fixture.invalid', 'asr.model': 'saved-model',
    'volcengine.resource_id': 'saved-resource', 'volcengine.service': 'agent_plan',
    'volcengine.auth_mode': 'api_key', 'volcengine.api_key': 'do-not-read',
  })) values.set(account, value);
  page.asrDescriptors.push(descriptor('asr', 'volcengine'));
  await page.openEdit('asr', { id: 'volc-1', providerType: 'volcengine', name: 'Saved', enabled: true });
  const seed = (account) => page.fieldSeed(page.fieldSpecs('asr', 'volcengine').find((s) => s.account === account));
  assert.equal(seed('asr.endpoint'), values.get('asr.endpoint'));
  assert.equal(seed('asr.model'), 'saved-model');
  assert.equal(seed('volcengine.resource_id'), 'saved-resource');
  assert.equal(page.editorService, 'agent_plan');
  assert.equal(page.editorAuthMode, 'api_key');
  assert.equal(seed('volcengine.api_key'), '');
  assert.equal(page.savedSecrets.has('volcengine.api_key'), true);
  assert.match(credentials, /this\.savedSecrets\.has\(spec\.account\) \? '已保存，留空保留'/);
  assert.ok(calls.every((call) => call[2] === 'volc-1'));
  page.updateDraft('asr.endpoint', '');
  page.updateDraft('volcengine.api_key', ' ');
  await page.saveEditor();
  assert.deepEqual(calls.filter(([verb]) => !['read', 'presence'].includes(verb)), [
    ['write', 'asr.endpoint', '', 'volc-1'],
  ]);
});

// These execute the real ArkTS methods, not a second implementation of validation.
test('LM Studio requires a real model and valid URL, but no API key; Save is channel-scoped', async () => {
  const { page, calls } = await harness();
  page.llmDescriptors = [descriptor('llm', 'lmstudio')];
  page.openCreate('llm');
  assert.equal(page.validationMessage(), '模型名称不能为空');
  await page.saveEditor();
  assert.equal(calls.length, 0);
  page.updateDraft('ark.model_id', 'qwen3-local');
  page.updateDraft('ark.endpoint', 'file:///models');
  await page.saveEditor();
  assert.equal(calls.length, 0);
  page.updateDraft('ark.endpoint', 'http://192.168.1.2:1234/v1');
  assert.equal(page.validationMessage(), '');
  await page.saveEditor();
  assert.deepEqual(calls, [
    ['create', 'llm', 'lmstudio', 'lmstudio'],
    ['write', 'ark.model_id', 'qwen3-local', 'new-channel'],
    ['write', 'ark.endpoint', 'http://192.168.1.2:1234/v1', 'new-channel'],
  ]);
});

test('cloud credentials are required on official endpoints, optional on custom OpenAI-compatible servers', async () => {
  const { page, calls } = await harness();
  page.llmDescriptors = [descriptor('llm', 'openai')];
  page.openCreate('llm');
  assert.equal(page.validationMessage(), '请填写 API Key');
  await page.saveEditor();
  assert.equal(calls.length, 0);
  page.updateDraft('ark.endpoint', 'http://192.168.1.2:8080/v1');
  assert.equal(page.validationMessage(), '');
  page.updateDraft('ark.endpoint', 'https://api.fixture.invalid/v1/chat/completions/');
  assert.equal(page.validationMessage(), '请填写 API Key');
  page.updateDraft('ark.api_key', ' fixture-key ');
  assert.equal(page.validationMessage(), '');
  await page.saveEditor();
  assert.ok(calls.some((call) => call[0] === 'write' && call[1] === 'ark.api_key' && call[2] === 'fixture-key'));
});

test('endpoint validation rejects unsafe schemes, credentials, fragments, whitespace and malformed ports', () => {
  for (const value of ['file:///models', 'https://u:p@host/v1', 'http://host:99999', 'http://host/#key',
    'http://host/a b', 'https://', 'javascript:alert(1)', 'http://[invalid]:1234']) {
    assert.equal(ModelConfiguration.validEndpoint(value, 'llm'), false, value);
  }
  for (const value of ['http://localhost:1234/v1', 'https://api.example.com/v1', 'http://[::1]:1234/v1']) {
    assert.equal(ModelConfiguration.validEndpoint(value, 'llm'), true, value);
  }
  assert.equal(ModelConfiguration.validEndpoint('wss://speech.example.com/v3', 'asr'), true);
  assert.equal(ModelConfiguration.validEndpoint('wss://speech.example.com/v3', 'llm'), false);
});

test('native ASR credentials follow the chosen auth mode; inactive fields are hidden without clearing saved secrets', async () => {
  const { page } = await harness();
  page.asrDescriptors = [{ ...descriptor('asr', 'volcengine'), defaultEndpoint: null, defaultModel: null }];
  page.openCreate('asr');
  assert.equal(page.validationMessage(), '请填写所需凭据');
  page.updateDraft('volcengine.app_key', 'fixture-app');
  page.updateDraft('volcengine.access_key', 'fixture-token');
  assert.equal(page.validationMessage(), '');
  const visible = () => Array.from(page.visibleFields(), (field) => field.account);
  assert.equal(visible().includes('volcengine.api_key'), false);
  page.updateDraft('volcengine.service', 'agent_plan');
  assert.equal(page.validationMessage(), '请填写所需凭据');
  assert.equal(visible().includes('volcengine.app_key'), false);
  assert.equal(visible().includes('volcengine.api_key'), true);
  page.savedSecrets.add('volcengine.api_key');
  page.updateDraft('volcengine.api_key', ' ');
  assert.equal(page.validationMessage(), '');
  assert.equal(page.fieldEdits().some((edit) => edit.account === 'volcengine.api_key'), false);
});

for (const [provider, fields] of [
  ['iflytek', ['xfyun.app_id', 'xfyun.api_key']],
  ['tencent-cloud', ['tencent_cloud.app_id', 'tencent_cloud.secret_id', 'tencent_cloud.secret_key']],
]) {
  test(`${provider}: all native credential fields are required before any create/write`, async () => {
    const { page, calls } = await harness();
    page.asrDescriptors = [{ ...descriptor('asr', provider), defaultEndpoint: null, defaultModel: null }];
    page.openCreate('asr');
    for (const account of fields) {
      assert.equal(page.validationMessage(), '请填写所需凭据');
      await page.saveEditor();
      assert.equal(calls.length, 0);
      page.updateDraft(account, 'fixture-value');
    }
    assert.equal(page.validationMessage(), '');
  });
}

test('model discovery permits an empty LM Studio model, while generation validation does not', async () => {
  const { page, Api, calls } = await harness();
  page.llmDescriptors = [descriptor('llm', 'lmstudio')];
  await page.openEdit('llm', { id: 'local-1', name: 'Local', providerType: 'lmstudio', enabled: true });
  Api.listModels = async (kind, id) => { calls.push(['models', kind, id]); return ['qwen3', 'llama']; };
  assert.equal(page.validationMessage(), '模型名称不能为空');
  await page.fetchModels();
  assert.ok(calls.some((call) => call[0] === 'models' && call[2] === 'local-1'));
  assert.deepEqual(Array.from(page.editorModels), ['qwen3', 'llama']);
  assert.equal(page.editorModelSeed, '', 'discovery never silently picks the first model');
  page.selectModel(0);
  assert.equal(page.editorModelSeed, 'qwen3');
});

test('native ASR and cloud ASR selections persist real routing, without optimistic success on failure', async () => {
  const { page, Api, calls } = await harness();
  let preferences = {};
  Api.settings = async () => ({ preferences });
  Api.writeBool = async (pointer, enabled) => {
    calls.push(['setting', pointer, enabled]);
    preferences = { harmonySystemSpeechEnabled: enabled };
    return { preferences };
  };
  Api.activateAsrProvider = async (id) => calls.push(['activate', id]);
  await page.selectSystemSpeech();
  assert.equal(page.prefs.harmonySystemSpeechEnabled, true);
  await page.activateChannel('asr', { id: 'cloud-asr', enabled: true });
  assert.equal(page.prefs.harmonySystemSpeechEnabled, false);
  assert.deepEqual(calls, [['setting', '/harmonySystemSpeechEnabled', true], ['activate', 'cloud-asr'],
    ['setting', '/harmonySystemSpeechEnabled', false]]);
  Api.writeBool = async () => { throw new Error('fixture persistence failure'); };
  await page.selectSystemSpeech();
  assert.equal(page.prefs.harmonySystemSpeechEnabled, false);
  assert.match(page.error, /persistence failure/);
});

test('list-level delete fixes the target ID, cancels without writes and retains a failed confirmation', async () => {
  const { page, Api, calls } = await harness();
  page.openDelete('llm', { id: 'fixed-id', name: 'Local', providerType: 'lmstudio' });
  assert.equal(page.editorStep, 'delete');
  page.closeEditor();
  await page.reload();
  assert.equal(calls.length, 0);
  page.openDelete('llm', { id: 'fixed-id', name: 'Local', providerType: 'lmstudio' });
  Api.deleteChannel = async (kind, id) => { calls.push(['delete', kind, id]); throw new Error('fixture delete failed'); };
  await page.deleteEditorChannel();
  assert.deepEqual(calls, [['delete', 'llm', 'fixed-id']]);
  assert.equal(page.editorOpen, true);
  assert.equal(page.editorChannelId, 'fixed-id');
  assert.equal(page.editorSaving, false);
  assert.match(page.editorError, /delete failed/);
});

test('local and cloud lists partition supported channels without mutating cross-platform metadata', async () => {
  const { page } = await harness();
  page.llmChannels = [
    { id: 'local', providerType: 'lmstudio', name: 'Local' },
    { id: 'cloud', providerType: 'openai', name: 'Cloud' },
    { id: 'desktop', providerType: 'local-qwen3', name: 'Desktop only' },
  ];
  page.summaries = [
    { kind: 'llm', id: 'local', configured: true }, { kind: 'llm', id: 'cloud', configured: true },
    { kind: 'llm', id: 'desktop', configured: true },
  ];
  assert.deepEqual(Array.from(page.localChannels(), (channel) => channel.id), ['local']);
  assert.deepEqual(Array.from(page.cloudChannels('llm'), (channel) => channel.id), ['cloud']);
  assert.equal(page.llmChannels.length, 3, 'unsupported channels are not deleted from synced data');
  page.uiLanguage = 'ja';
  assert.equal(page.displayName({ providerType: 'openai', name: 'My custom channel' }), 'My custom channel');
});

test('fresh seeded metadata is hidden; only credential-ready LLM channels are shown without deleting metadata', async () => {
  const { page, Api, values, calls } = await harness();
  const channels = [
    { id: 'empty', providerType: 'openai', name: 'Empty', enabled: true },
    { id: 'ready', providerType: 'openai', name: 'Ready', enabled: true },
    { id: 'local', providerType: 'lmstudio', name: 'Local', enabled: true },
  ];
  Api.channels = async (kind) => kind === 'llm' ? channels : [];
  Api.providerDescriptors = async (kind) => kind === 'llm' ? [descriptor('llm', 'openai'), descriptor('llm', 'lmstudio')] : [];
  Api.hasCredential = async (_account, id) => id === 'ready';
  Api.readCredential = async (account, id) => {
    assert.doesNotMatch(account, /api_key/);
    if (id === 'local') return account === 'ark.endpoint' ? 'http://192.168.1.2:1234/v1' : 'local-model';
    return null;
  };
  await page.reload();
  assert.deepEqual(Array.from(page.cloudChannels('llm'), (c) => c.id), ['ready']);
  assert.deepEqual(Array.from(page.localChannels(), (c) => c.id), ['local']);
  assert.equal(page.llmChannels.length, 3);
  Api.hasCredential = async () => false;
  await page.reload();
  page.summaries.push({ kind: 'asr', id: 'empty', configured: true });
  assert.equal(page.cloudChannels('llm').length, 0, 'ASR credential presence cannot configure a same-ID LLM seed');
  assert.match(credentials, /还没有提供商/);
  assert.match(credentials, /添加一个服务商并保存配置。/);
  assert.ok(!calls.some(([name]) => ['create', 'write'].includes(name)));
});

for (const result of [true, false, 'throws']) {
  test(`saved channel test uses scoped real-probe API, persists ${result}, never selects or rewrites`, async () => {
    const { page, Api, calls } = await harness();
    page.uiLanguage = 'en';
    Api.validateChannel = async (...args) => {
      calls.push(['probe', ...args]);
      if (result === 'throws') throw new Error('sensitive remote body');
      return result;
    };
    Api.recordChannelTest = async (...args) => calls.push(['record', ...args]);
    await page.testChannel('llm', { id: 'saved-id', providerType: 'openai', name: 'My model' });
    assert.deepEqual(calls.find(([name]) => name === 'probe'), ['probe', 'llm', 'saved-id']);
    const recorded = calls.find(([name]) => name === 'record');
    assert.deepEqual(recorded.slice(0, 4), ['record', 'llm', 'saved-id', result === true]);
    assert.ok(recorded[4] >= 0);
    assert.match(page.channelTestNote, result === true ? /Connected/ : /Connection failed/);
    assert.doesNotMatch(page.channelTestNote, /sensitive/);
    assert.equal(page.testingChannelId, '');
    assert.ok(!calls.some(([name]) => ['create', 'write', 'polish'].includes(name)));
  });
}

test('unconfigured ASR and Omni presets are hidden as well; configured credential-scoped channels remain', async () => {
  const { page, Api } = await harness();
  Api.channels = async (kind) => kind === 'llm' ? [] : [{ id: kind + '-seed', providerType: 'openai', name: 'Seed' }];
  Api.providerDescriptors = async (kind) => [descriptor(kind, 'openai')];
  await page.reload();
  assert.equal(page.cloudChannels('asr').length, 0);
  assert.equal(page.cloudChannels('omni').length, 0);
  Api.hasCredential = async () => true;
  await page.reload();
  assert.equal(page.cloudChannels('asr').length, 1);
  assert.equal(page.cloudChannels('omni').length, 1);
});

test('channel tests are single-flight and ignore results after leaving the page', async () => {
  const { page, Api } = await harness();
  let finish;
  let probes = 0;
  Api.validateChannel = () => { probes++; return new Promise((resolve) => { finish = resolve; }); };
  Api.recordChannelTest = async () => {};
  const channel = { id: 'one', providerType: 'openai', name: 'One' };
  const pending = page.testChannel('llm', channel);
  await page.testChannel('llm', channel);
  assert.equal(probes, 1);
  page.aboutToDisappear();
  finish(true);
  await pending;
  assert.equal(page.testingChannelId, '');
  assert.equal(page.channelTestNote, '测试中');
});

test('T9 setting has no Wubi unsupported hint', () => {
  assert.doesNotMatch(read('components/settings/ImeSettings.ets'), /五笔方案不使用 T9|五笔不支持/);
});

test('wireframe grouping, full-width aligned fields, symmetric sheets and all three languages are native', () => {
  assert.match(credentials, /cloudChannels\(kind\)/);
  assert.match(credentials, /localModelGroup\(\)/);
  assert.match(credentials, /SettingsSheetHeader\(/);
  assert.match(credentials, /height: '50%'/);
  assert.doesNotMatch(credentials, /流式输出|降低首字响应延迟|WebView|ArkWeb|AttributeModifier/);
  const field = read('components/models/ModelFormField.ets');
  assert.match(field, /TextInput\(/);
  assert.match(field, /showPasswordIcon\(this.secret\)/);
  assert.match(field, /alignItems\(HorizontalAlign.Start\)/);
  for (const copy of MODEL_COPY) {
    assert.ok(copy.en.length > 0 && copy.ja.length > 0);
    assert.equal(I18n.t(copy.zh, 'en'), copy.en, copy.zh);
    assert.equal(I18n.t(copy.zh, 'ja'), copy.ja, copy.zh);
    assert.equal(I18n.t(copy.zh, 'zh-CN'), copy.zh);
  }
  for (const match of credentials.matchAll(/this\.t\('([^']*[\u4e00-\u9fff][^']*)'\)/g)) {
    assert.notEqual(I18n.t(match[1], 'en'), match[1], match[1]);
    assert.notEqual(I18n.t(match[1], 'ja'), match[1], match[1]);
  }
});

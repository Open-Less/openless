import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';

const root = new URL('../../harmony/entry/src/main/ets/', import.meta.url);
const read = (path) => readFileSync(new URL(path, root), 'utf8');
const credentials = read('pages/CredentialsPage.ets');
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
    exports, Api, Store: { put() {} }, Labels: { provider: (id) => id }, notify() {},
  });
  const page = new exports.CredentialsPage();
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
  assert.match(credentials, /label: '自动润色'/);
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
    page.editorName = 'My channel';
    page.updateDraft(account, 'https://fixture.invalid');
    await page.saveEditor();
    assert.deepEqual(calls, [
      ['create', kind, provider, 'My channel'],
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

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';
import { test } from 'node:test';
import { uiTestGlobals } from './harmony-ui-test-globals.mjs';
const read = name => readFileSync(new URL('../../harmony/entry/src/main/ets/' + name, import.meta.url), 'utf8');
const settings = read('pages/SettingsPage.ets');
const base = () => ({ enabled: false, authState: 'signed_in', keyState: 'locked', syncState: 'disabled',
  serviceOrigin: 'https://apic.openless.top:9443', account: { githubId: '123', login: 'fixture' },
  vaultId: null, remoteRevision: '0', hasCloudSnapshot: false, lastSuccessfulSyncAt: null });
function pageHarness() {
  const calls = [], store = new Map();
  let status = base();
  const service = {
    async status(command, args = '{}') {
      calls.push([command, JSON.parse(args)]);
      if (command === 'cloud_sync_e2ee_set_enabled') status = { ...status, enabled: JSON.parse(args).enabled };
      return status;
    },
    async prepare() { calls.push(['prepare']); return { nextStep: status.hasCloudSnapshot ? 'unlock' : 'create', status }; },
    async preview() { return { previewId: 'preview-real', conflicts: [{ id: 'conflict', kind: 'style' }] }; },
  };
  const source = settings.slice(0, settings.indexOf('  // ── View'))
    .replace(/^import[\s\S]*?from '[^']+';\n/gm, '').replace(/^@Component\n/gm, '')
    .replace(/@(StorageLink|Watch)\('[^']*'\)\s*/g, '').replace(/@State\s+/g, '')
    .replace('export struct SettingsPage', 'export class SettingsPage') + '\n}\n';
  const api = { marketplaceAuthStatus: async () => ({ signedIn: true }), cloudSyncStatus: async () => ({ hasSnapshot: false }) };
  const exports = {};
  vm.runInNewContext(ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } }).outputText,
    { exports, ...uiTestGlobals, console, Scroller: class {}, PcShortcuts: { defaults: () => ({}) },
      EncryptedSync: service, SYNC_CONSENT: 'encrypted-full-snapshot-v2', notify: message => calls.push(['notify', message]),
      Api: api,
      AppStorage: { get: key => store.get(key), setOrCreate: (key, value) => store.set(key, value) },
    });
  const page = new exports.SettingsPage();
  page.encrypted = status;
  page.reload = async () => { calls.push(['reload']); };
  return { page, calls, service, api, setStatus: next => { status = next; page.encrypted = next; } };
}

test('all nine acceptance surfaces are native, actionable, and in prototype group order', () => {
  const account = settings.slice(settings.indexOf('  accountGroup()'), settings.indexOf('  accountAuthorization()'));
  assert.ok(account.indexOf("title: '同步服务器'") < account.indexOf("label: '自动加密同步'"));
  assert.doesNotMatch(account, /enabled\(false\)|暂未接入/);
  for (const sheet of ['serverOpen', 'passwordOpen']) {
    const start = settings.indexOf('bindSheet($$this.' + sheet);
    assert.match(settings.slice(start, start + 360), /preferType: this\.isWide\(\) \? SheetType.CENTER : SheetType.BOTTOM/);
  }
  const appearance = settings.slice(settings.indexOf('  appearanceGroup() {'), settings.indexOf('  privacyGroup() {'));
  const groups = ["title: '外观模式'", "title: '主题颜色'", "Text(I18n.t('强调色', this.uiLanguage))", "Text(I18n.t('浅色背景底布', this.uiLanguage))", "title: '语言'", "title: '界面语言'"];
  let offset = -1;
  for (const group of groups) { const next = appearance.indexOf(group); assert.ok(next > offset, group); offset = next; }
  assert.match(read('components/settings/AppearanceSegment.ets'), /Segmented\(\{/);
  assert.match(read('components/Kit.ets'), /SegmentButton\(\{ options: this\.options, selectedIndexes: \$indexes, maxFontScale: 2 \}\)/);
  assert.match(read('pages/Index.ets'), /canvasStyle === 'sky'/);
  assert.doesNotMatch(read('components/AppShell.ets'), /linearGradient/);
});

test('enable always prompts for a password; create forwards confirmation, observed revision and consent before enable', async () => {
  const { page, calls } = pageHarness();
  await page.toggleEncrypted(true);
  assert.equal(page.passwordOpen, true);
  assert.equal(page.passwordStep, 'create');
  assert.equal(calls.some(([name]) => name === 'cloud_sync_e2ee_set_enabled'), false);
  page.syncPassword = page.syncConfirmation = 'a long fixture password';
  await page.saveSyncPassword();
  const create = calls.find(([name]) => name === 'cloud_sync_e2ee_create')[1];
  assert.equal(create.password, create.passwordConfirmation);
  assert.equal(create.consentVersion, 'encrypted-full-snapshot-v2');
  assert.equal(create.observedRevision, '0');
  assert.ok(calls.findIndex(([name]) => name === 'cloud_sync_e2ee_create') < calls.findIndex(([name]) => name === 'cloud_sync_e2ee_set_enabled'));
  assert.equal(page.encrypted.enabled, true);
  assert.equal(page.passwordOpen, false);
  assert.equal(page.syncPassword, '');
});

test('wrong password does not enable or dismiss; successful unlock must precede enabling', async () => {
  const { page, service, calls, setStatus } = pageHarness();
  setStatus({ ...base(), hasCloudSnapshot: true, vaultId: 'vault', remoteRevision: '8' });
  await page.toggleEncrypted(true);
  assert.equal(page.passwordStep, 'unlock');
  const original = service.status;
  service.status = async command => { if (command === 'cloud_sync_e2ee_unlock') throw new Error('invalid password'); return original(command); };
  page.syncPassword = 'wrong';
  await page.saveSyncPassword();
  assert.equal(page.encrypted.enabled, false);
  assert.equal(page.passwordOpen, true);
  assert.match(page.sheetError, /invalid password/);
  assert.equal(calls.some(([name]) => name === 'cloud_sync_e2ee_set_enabled'), false);
  service.status = original;
  await page.saveSyncPassword();
  assert.ok(calls.findIndex(([name]) => name === 'cloud_sync_e2ee_unlock') < calls.findIndex(([name]) => name === 'cloud_sync_e2ee_set_enabled'));
});

test('remote vault is previewed and merged only after explicit review confirmation', async () => {
  const { page, service, calls, setStatus } = pageHarness();
  const status = { ...base(), hasCloudSnapshot: true, vaultId: 'vault', remoteRevision: '7' };
  setStatus(status);
  await page.toggleEncrypted(true);
  service.prepare = async () => ({ nextStep: 'restore_review', status });
  await page.saveSyncPassword();
  assert.equal(page.passwordStep, 'review');
  assert.equal(page.passwordOpen, true);
  assert.equal(calls.some(([name]) => name === 'cloud_sync_e2ee_set_enabled'), false);
  page.conflictSide = 1;
  await page.saveSyncPassword();
  const apply = calls.find(([name]) => name === 'cloud_sync_e2ee_apply_restore')[1];
  assert.equal(apply.previewId, 'preview-real');
  assert.deepEqual(apply.conflictChoices, [{ id: 'conflict', side: 'cloud' }]);
  assert.equal(page.encrypted.enabled, true);
});

test('server sheet persists native configuration and custom-token sign-in; failures stay editable', async () => {
  const { page, calls, service } = pageHarness();
  page.serverOpen = true; page.serverDraft = 'https://sync.example.com'; page.serverToken = 'fixture-private';
  await page.saveSyncServer();
  assert.deepEqual(calls.find(([name]) => name === 'cloud_sync_e2ee_configure_server')[1], { origin: 'https://sync.example.com', token: 'fixture-private' });
  assert.ok(calls.some(([name]) => name === 'cloud_sync_e2ee_sign_in_with_token'));
  assert.equal(page.serverToken, ''); assert.equal(page.serverOpen, false);
  service.status = async () => { throw new Error('offline'); };
  page.serverOpen = true;
  await page.saveSyncServer();
  assert.equal(page.serverOpen, true); assert.match(page.sheetError, /offline/);
});

test('custom E2EE account and server configuration work without marketplace GitHub, including marketplace read failure', async () => {
  for (const failure of [false, true]) {
    const { page, calls, api, setStatus } = pageHarness();
    api.marketplaceAuthStatus = async () => { if (failure) throw new Error('market offline'); return { signedIn: false }; };
    setStatus({ ...base(), serviceOrigin: 'https://sync.example.com', account: { login: 'custom-user' } });
    await page.loadSyncStatus();
    assert.equal(page.syncLoggedIn, false);
    assert.equal(page.encrypted.account.login, 'custom-user');
    page.serverDraft = 'https://sync.example.com'; page.serverToken = 'fixture-token';
    await page.saveSyncServer();
    assert.ok(calls.some(([name]) => name === 'cloud_sync_e2ee_sign_in_with_token'));
    await page.toggleEncrypted(true);
    assert.equal(page.passwordOpen, true);
  }
});

test('password sheet opens before network preparation and remains editable on a failed prepare', async () => {
  const { page, service } = pageHarness();
  service.prepare = async () => { assert.equal(page.passwordOpen, true); throw new Error('offline'); };
  await page.preparePassword(false);
  assert.equal(page.passwordOpen, true);
  assert.match(page.sheetError, /offline/);
  assert.equal(page.syncing, false);
});

test('account reads local E2EE status before consent and uses Core-persisted GitHub login for avatar after restart', async () => {
  const { page, setStatus } = pageHarness();
  setStatus({ ...base(), account: null });
  page.prefs = { marketplaceDevLogin: 'persisted-github-user' };
  await page.loadSyncStatus();
  assert.equal(page.syncAccount, 'persisted-github-user');
  assert.match(read('data/EncryptedSync.ets'), /command: string = 'cloud_sync_e2ee_status'/);
  assert.match(settings, /requestOnly: true/);
});

test('appearance accent and canvas survive a cold process through platform Preferences', async () => {
  const disk = new Map(), store = new Map();
  const i18nExports = {};
  vm.runInNewContext(ts.transpileModule(read('common/I18n.ets').replace(/^import.*\n/gm, ''), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText, { exports: i18nExports, preferences: { getPreferences: async () => prefs },
    AppStorage: { setOrCreate: (key, value) => store.set(key, value) } });
  const context = { getApplicationContext: () => ({ setColorMode() {} }) };
  const prefs = { get: async (key, fallback) => disk.get(key) ?? fallback,
    put: async (key, value) => disk.set(key, value), flush: async () => {} };
  const load = () => {
    const exports = {};
    vm.runInNewContext(ts.transpileModule(read('common/Appearance.ets').replace(/^import.*\n/gm, ''), {
      compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
    }).outputText, { exports, I18n: i18nExports.I18n, preferences: { getPreferences: async () => prefs },
      AppStorage: { setOrCreate: (key, value) => store.set(key, value) }, console });
    return exports.Appearance;
  };
  await load().save(context, 4, 'plain');
  store.clear(); await load().load(context);
  assert.equal(store.get('accentIndex'), 4); assert.equal(store.get('canvasStyle'), 'plain');
});

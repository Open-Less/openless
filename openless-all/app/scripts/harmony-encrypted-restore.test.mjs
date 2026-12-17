import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';
import { test } from 'node:test';
import { uiTestGlobals } from './harmony-ui-test-globals.mjs';
const read = name => readFileSync(new URL('../../harmony/entry/src/main/ets/' + name, import.meta.url), 'utf8');
function load(source, globals) {
  const exports = {};
  vm.runInNewContext(ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } }).outputText, { exports, console, ...globals });
  return exports;
}
function harness(side, failure = '') {
  const calls = [], durable = new Map();
  let pending = [], revision = 1, applied = false, failAsset = false, failEnable = false, failRecovery = false;
  let status = { enabled: false, authState: 'signed_in', keyState: 'locked', syncState: 'disabled', serviceOrigin: 'https://sync.example', account: { githubId: '123' }, vaultId: 'vault', remoteRevision: '7', hasCloudSnapshot: true, recoveryRequired: false };
  const nativeHost = { invokeAsync: async (command, raw) => {
    const args = JSON.parse(raw);
    calls.push([command, args]);
    let value = status;
    if (command === '__credential_writes') value = pending;
    else if (command === '__ack_credential_writes') { assert.deepEqual(args.records, pending); pending = []; }
    else if (command === '__revision_snapshot') value = { preferencesRevision: revision };
    else if (command === 'cloud_sync_e2ee_prepare_enable') {
      if (failRecovery) return JSON.stringify({ ok: false, error: 'e2ee:recovery_required' });
      status = { ...status, recoveryRequired: false };
      assert.equal(args.expectedScope.vaultId, 'vault');
      value = { nextStep: status.keyState === 'locked' ? 'unlock' : 'restore_review', status };
    } else if (command === 'cloud_sync_e2ee_unlock') status = value = { ...status, keyState: 'unlocked' };
    else if (command === 'cloud_sync_e2ee_preview_restore') {
      assert.equal(args.observedRevision, '7');
      value = { previewId: 'single-use-preview', conflicts: [{ id: 'pref-conflict', kind: 'preferences' }, { id: 'credential-conflict', kind: 'provider_credentials' }] };
    } else if (command === 'cloud_sync_e2ee_apply_restore') {
      assert.equal(args.previewId, 'single-use-preview');
      assert.equal(args.mode, 'merge');
      assert.deepEqual(args.conflictChoices, [{ id: 'pref-conflict', side }, { id: 'credential-conflict', side }]);
      if (failure) return JSON.stringify({ ok: false, error: 'e2ee:' + failure });
      applied = true;
      revision++;
      pending = [{ account: 'ark.api_key', provider: 'cloud-provider', value: 'restored-secret-canary' }];
      status = value = { ...status, enabled: true, keyState: 'unlocked' };
    } else if (command === 'cloud_sync_e2ee_set_enabled') {
      if (failEnable) return JSON.stringify({ ok: false, error: 'e2ee:transport_failed' });
      assert.ok(applied, 'enable cannot bypass explicit restore review');
      assert.equal(durable.get('secret'), 'restored-secret-canary', 'Asset writes must finish before enabling');
      status = value = { ...status, enabled: args.enabled };
    } else if (command === 'cloud_sync_e2ee_sync_now') {
      assert.ok(applied && status.enabled);
      status = value = { ...status, syncState: 'idle', lastSuccessfulSyncAt: '2026-09-25T12:00:00Z' };
    }
    return JSON.stringify({ ok: true, value });
  } };
  const { HarmonyApi } = load(read('HarmonyApi.ets').replace(/^import.*\n/gm, ''), {
    VoiceClient: class {}, nativeHost,
    AppStorage: { get: () => 1, setOrCreate: () => calls.push(['changed']) },
    publishVoiceConfiguration: async () => { calls.push(['voice']); },
    util: { TextEncoder: class { encodeInto(s) { return new TextEncoder().encode(s); } } },
    asset: {
      Tag: { ALIAS: 1, SECRET: 2, DATA_LABEL_NORMAL_1: 3, ACCESSIBILITY: 4, CONFLICT_RESOLUTION: 5 },
      Accessibility: { DEVICE_UNLOCKED: 1 }, ConflictResolution: { OVERWRITE: 1 },
      add: async attrs => {
        calls.push(['asset']);
        if (failAsset) throw Error('private Asset platform error');
        durable.set('secret', new TextDecoder().decode(attrs.get(2)));
      },
    },
  });
  const bridge = new HarmonyApi();
  const { EncryptedSync } = load(read('data/EncryptedSync.ets').replace(/^import.*\n/gm, ''), { Api: { raw: (command, args) => bridge.invokeAsync(command, args) } });
  const settings = read('pages/SettingsPage.ets');
  const source = settings.slice(0, settings.indexOf('  // ── View'))
    .replace(/^import[\s\S]*?from '[^']+';\n/gm, '').replace(/^@Component\n/gm, '')
    .replace(/@(StorageLink|Watch)\('[^']*'\)\s*/g, '').replace(/@State\s+/g, '')
    .replace('export struct SettingsPage', 'export class SettingsPage') + '\n}\n';
  const { SettingsPage } = load(source, {
    ...uiTestGlobals, Scroller: class {}, PcShortcuts: { defaults: () => ({}) },
    EncryptedSync, SYNC_CONSENT: 'encrypted-full-snapshot-v2',
    notify: message => calls.push(['notify', message]),
    Api: {
      settings: async () => {
        assert.ok(applied);
        calls.push(['reload']);
        return { revision, preferences: { translationTargetLanguage: side === 'cloud' ? '日本語' : 'English' } };
      },
      startupSnapshot: async () => ({}), platformCapabilities: async () => ({}),
      network: async () => ({ online: true }), microphoneDevices: async () => [],
      activeDictation: async () => null, history: async () => [],
    },
  });
  const page = new SettingsPage();
  page.encrypted = status;
  page.loadSyncStatus = async () => {};
  page.loadMicPermission = async () => {};
  page.loadUpdateChannel = async () => {};
  page.applyCurrentAppearance = () => {};
  return { page, calls, EncryptedSync,
    setFailAsset: value => { failAsset = value; },
    setFailEnable: value => { failEnable = value; },
    setFailRecovery: value => { failRecovery = value; },
    setStatus: patch => { status = { ...status, ...patch }; page.encrypted = status; },
  };
}
for (const patch of [
  { enabled: true, keyState: 'locked', syncState: 'unlock_required' },
  { enabled: true, keyState: 'unlocked', syncState: 'conflict' },
  { enabled: true, keyState: 'unlocked', syncState: 'recovery_required', recoveryRequired: true },
]) {
  test(`sync action routes ${patch.syncState} through recovery/unlock/review, not blind sync`, async () => {
    const { page, calls, setStatus } = harness('cloud');
    setStatus(patch);
    await page.syncEncryptedNow();
    assert.equal(page.passwordOpen, true);
    assert.equal(page.sheetError, '');
    assert.ok(calls.some(([name]) => name === 'cloud_sync_e2ee_prepare_enable'));
    assert.ok(!calls.some(([name]) => name === 'cloud_sync_e2ee_sync_now'));
  });
}
test('failed local recovery offers retry, never a create/password submission, and resumes after recovery', async () => {
  const { page, calls, setStatus, setFailRecovery } = harness('cloud');
  setStatus({ recoveryRequired: true, syncState: 'recovery_required' });
  setFailRecovery(true);
  page.syncPassword = 'must-be-cleared';
  await page.syncEncryptedNow();
  assert.equal(page.passwordStep, 'recover');
  assert.equal(page.syncPassword, '');
  assert.match(page.sheetError, /recovery_required/);
  await page.saveSyncPassword();
  assert.ok(!calls.some(([name]) => ['cloud_sync_e2ee_create', 'cloud_sync_e2ee_unlock', 'cloud_sync_e2ee_set_enabled'].includes(name)));
  setFailRecovery(false);
  await page.saveSyncPassword();
  assert.equal(page.passwordStep, 'unlock');
  assert.equal(page.encrypted.recoveryRequired, false);
  page.syncPassword = 'FixtureOpenLess!2684';
  await page.saveSyncPassword();
  assert.equal(page.passwordStep, 'review');
});
for (const [side, index] of [['cloud', 1], ['local', 0]]) {
  test(`real ArkTS controller -> EncryptedSync -> HarmonyApi bridge: ${side} wins, Asset flush, enable and sync`, async () => {
    const { page, calls } = harness(side);
    await page.toggleEncrypted(true);
    page.syncPassword = 'FixtureOpenLess!2684';
    await page.saveSyncPassword();
    assert.equal(page.passwordStep, 'review');
    assert.equal(page.syncPassword, '');
    assert.ok(!calls.some(([name]) => name === 'cloud_sync_e2ee_set_enabled'));
    page.conflictSide = index;
    await page.saveSyncPassword();
    assert.equal(page.sheetError, '');
    assert.equal(page.passwordOpen, false);
    assert.equal(page.syncPreview, null);
    assert.equal(page.encrypted.enabled, true);
    assert.equal(page.settingsRevision, 2);
    assert.equal(page.prefs.translationTargetLanguage, side === 'cloud' ? '日本語' : 'English');
    assert.equal(page.error, '');
    const order = calls.map(([name]) => name);
    assert.ok(order.indexOf('cloud_sync_e2ee_apply_restore') < order.indexOf('asset'));
    assert.ok(order.indexOf('asset') < order.indexOf('__ack_credential_writes'));
    assert.ok(order.indexOf('__ack_credential_writes') < order.indexOf('cloud_sync_e2ee_set_enabled'));
    assert.ok(order.includes('changed') && order.includes('voice') && order.includes('reload'));
    await page.syncEncryptedNow();
    assert.equal(page.encrypted.syncState, 'idle');
    assert.ok(page.encrypted.lastSuccessfulSyncAt);
  });
}
for (const reason of ['stale_preview', 'recovery_required', 'sync_documents_unsupported', 'sync_restore_rolled_back']) {
  test(`restore failure ${reason} never enables or dismisses review`, async () => {
    const { page, calls } = harness('cloud', reason);
    await page.toggleEncrypted(true);
    await page.saveSyncPassword();
    page.conflictSide = 1;
    await page.saveSyncPassword();
    assert.equal(page.passwordOpen, true);
    assert.equal(page.encrypted.enabled, false);
    assert.match(page.sheetError, new RegExp(reason));
    assert.ok(!calls.some(([name]) => ['cloud_sync_e2ee_set_enabled', 'reload', 'asset'].includes(name)));
  });
}
test('enable failure after committed restore retries only enable, never restore or password unlock', async () => {
  const { page, calls, setFailEnable } = harness('cloud');
  await page.toggleEncrypted(true);
  await page.saveSyncPassword();
  page.conflictSide = 1;
  setFailEnable(true);
  await page.saveSyncPassword();
  assert.equal(page.passwordOpen, true);
  assert.equal(page.syncPreview, null, 'committed preview is consumed even if enabling fails');
  assert.match(page.sheetError, /transport_failed/);
  setFailEnable(false);
  await page.saveSyncPassword();
  assert.equal(page.sheetError, '');
  assert.equal(page.passwordOpen, false);
  assert.equal(calls.filter(([name]) => name === 'cloud_sync_e2ee_apply_restore').length, 1);
  assert.equal(calls.filter(([name]) => name === 'cloud_sync_e2ee_unlock').length, 1);
});
test('post-restore Asset failure blocks enable and exposes only a safe storage reason', async () => {
  const { page, calls, setFailAsset } = harness('cloud');
  await page.toggleEncrypted(true);
  await page.saveSyncPassword();
  page.conflictSide = 1;
  setFailAsset(true);
  await page.saveSyncPassword();
  assert.equal(page.passwordOpen, true);
  assert.match(page.sheetError, /secure_storage_denied/);
  assert.ok(!page.sheetError.includes('private Asset'));
  assert.ok(!calls.some(([name]) => name === 'cloud_sync_e2ee_set_enabled'));
  setFailAsset(false);
  await page.saveSyncPassword();
  assert.equal(page.sheetError, '');
  assert.equal(page.encrypted.enabled, true);
  assert.equal(page.passwordOpen, false);
  assert.equal(calls.filter(([name]) => name === 'cloud_sync_e2ee_apply_restore').length, 1,
    'retry must acknowledge pending credentials, not consume the preview twice');
});

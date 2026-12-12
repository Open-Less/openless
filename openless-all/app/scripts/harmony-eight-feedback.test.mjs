import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';
import { test } from 'node:test';
const read = name => readFileSync(new URL('../../harmony/entry/src/main/ets/' + name, import.meta.url), 'utf8');
function moduleOf(source, globals) {
  const exports = {};
  vm.runInNewContext(ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } }).outputText, { exports, ...globals });
  return exports;
}
test('E2EE forwards scoped consent and exposes safe actionable Core failure reasons', async () => {
  const calls = [];
  let error = 'e2ee:weak_password';
  const { EncryptedSync } = moduleOf(read('data/EncryptedSync.ets').replace(/^import.*\n/gm, ''), {
    Api: { raw: async (command, args) => { calls.push([command, JSON.parse(args)]); return JSON.stringify({ ok: false, error }); } },
  });
  await assert.rejects(EncryptedSync.status('cloud_sync_e2ee_create'), /密码强度不足.*weak_password/);
  error = 'e2ee:invalid_password_or_ciphertext';
  await assert.rejects(EncryptedSync.status('cloud_sync_e2ee_unlock'), /同步密码不正确/);
  error = 'e2ee:transport_failed';
  await assert.rejects(EncryptedSync.prepare({ serviceOrigin: 'https://sync.example', account: { githubId: '123' }, vaultId: 'vault' }), /无法连接同步服务器/);
  assert.deepEqual(calls.at(-1)[1], { consentVersion: 'encrypted-full-snapshot-v2', expectedScope: { serviceOrigin: 'https://sync.example', accountId: '123', vaultId: 'vault' } });
  error = 'secret token must never appear';
  await assert.rejects(EncryptedSync.status(), e => !e.message.includes('secret token'));
});
test('pending Asset keys are persisted and acknowledged before any E2EE remote mutation', async () => {
  const calls = [];
  let fail = true, pending = true;
  const { HarmonyApi } = moduleOf(read('HarmonyApi.ets').replace(/^import.*\n/gm, ''), {
    VoiceClient: class {},
    util: { TextEncoder: class { encodeInto(s) { return new TextEncoder().encode(s); } } },
    asset: {
      Tag: { ALIAS: 1, SECRET: 2, DATA_LABEL_NORMAL_1: 3, ACCESSIBILITY: 4, CONFLICT_RESOLUTION: 5 },
      Accessibility: { DEVICE_UNLOCKED: 1 }, ConflictResolution: { OVERWRITE: 1 },
      add: async () => { calls.push('asset'); if (fail) throw new Error('private-platform-error'); },
    },
    nativeHost: { invokeAsync: async command => {
      calls.push(command);
      if (command === '__credential_writes') return JSON.stringify({ ok: true, value: pending ? [{ account: 'cloud-sync.e2ee.local.fixture', value: 'secret-key-canary' }] : [] });
      if (command === '__ack_credential_writes') { pending = false; return '{"ok":true}'; }
      if (command === '__revision_snapshot') return '{"ok":true,"value":{}}';
      return '{"ok":true,"value":{}}';
    } },
  });
  const api = new HarmonyApi();
  const first = JSON.parse(await api.invokeAsync('cloud_sync_e2ee_create', '{}'));
  assert.equal(first.ok, false);
  assert.match(first.error, /secure_storage_denied/);
  assert.ok(!first.error.includes('private-platform-error'));
  assert.ok(!calls.includes('cloud_sync_e2ee_create'));
  assert.equal(pending, true, 'failed Asset writes remain queued');
  fail = false;
  const retry = JSON.parse(await api.invokeAsync('cloud_sync_e2ee_create', '{}'));
  assert.equal(retry.ok, true);
  assert.ok(calls.indexOf('__ack_credential_writes') < calls.indexOf('cloud_sync_e2ee_create'));
  assert.equal(calls.filter(v => v === 'cloud_sync_e2ee_create').length, 1);
});

test('audio L3 numeric edits and reset use the current revision and reload Core-confirmed preferences', async () => {
  const settings = read('pages/SettingsPage.ets');
  const methods = settings.slice(settings.indexOf('  private async writeAudioNumber('), settings.indexOf('  @Builder\n  audioSlider('));
  const calls = [], notices = [];
  let fail = false;
  const snapshot = { revision: 8, preferences: { audioDsp: { gainDb: 6 } } };
  const sync = settings.slice(settings.indexOf('  private acceptSnapshot('), settings.indexOf('  private async reload('));
  const { Probe } = moduleOf('export class Probe { busy=false; settingsGeneration=0; audioReset=0; settingsRevision=7; prefs={};\n' + sync + methods + '\n}', {
    notify: message => notices.push(message),
    Api: {
      settings: async () => snapshot, activeDictation: async () => ({}),
      writeNumber: async (...args) => { calls.push(args); if (fail) throw new Error('conflict'); return snapshot; },
      resetAudioEnhancement: async revision => { calls.push(['reset', revision]); return { revision: 9, preferences: { audioEnhancementEnabled: false, audioDsp: { gainDb: 0 } } }; },
    },
  });
  const page = new Probe();
  page.readThemeMode = () => 'system';
  page.settingsRevision = -1;
  await page.writeAudioNumber('/audioDsp/gainDb', 7); await page.selectAudioLeveler(1); await page.resetAudio();
  assert.deepEqual(calls, []);
  page.settingsRevision = 7;
  await page.writeAudioNumber('/audioDsp/gainDb', 6);
  assert.deepEqual(calls[0], ['/audioDsp/gainDb', 6, 7]);
  assert.equal(page.settingsRevision, 8);
  assert.equal(page.prefs.audioDsp.gainDb, 6);
  fail = true;
  page.audioPointer = '/audioDsp/gainDb'; page.audioPreview = 9;
  await page.writeAudioNumber('/audioDsp/gainDb', 9);
  assert.equal(page.prefs.audioDsp.gainDb, 6, 'failed writes never fake success');
  assert.equal(page.busy, false);
  assert.deepEqual(notices, ['conflict']);
  assert.equal(page.audioPointer, ''); assert.equal(page.audioReset, 1);
  await page.resetAudio();
  assert.deepEqual(calls.at(-1), ['reset', 8]);
  assert.equal(page.prefs.audioEnhancementEnabled, false);
  assert.equal(page.prefs.audioDsp.gainDb, 0);
  assert.match(settings, /label: '背景降噪'/);
  assert.match(settings, /label: '语音活动检测（VAD）'/);
});

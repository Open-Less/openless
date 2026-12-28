import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';

const source = path => readFileSync(new URL('../../platforms/' + path, import.meta.url), 'utf8');
const android = source('android/rust/src/mobile_sync.rs');
const harmony = source('harmony/rust/src/mobile_sync.rs');
const main = 'harmony/entry/src/main/';
const kotlin = source('android/kotlin/OpenLessCloudSyncActivity.kt');
const ark = source(main + 'ets/pages/CloudSync.ets');
const bridge = source(main + 'cpp/bridge.cpp');
const types = source(main + 'cpp/types/libopenless_harmony/index.d.ts');
const expected = `syncStatus syncConfigureOfficial syncConfigureCustomWebdav syncProbeWebdav
syncCreateVault syncPairingRequest syncApproveDevice syncDeviceReceipt syncEnrollDevice
syncRecoverWithPhrase syncUnlock syncLock syncChangeLocalPassphrase syncListDevices
syncRevokeDevice syncRotateKeys syncSetScopes syncNow syncCheckpoint syncCollectGarbage
syncCancel syncListConflicts syncResolveConflict syncDisconnect githubAuthStatus
githubStartDeviceFlow githubPollDeviceFlow githubCancelDeviceFlow signOutAccount
localSyncRecoveryStatus localSyncRecoveryReport retryLocalRecovery retryLocalSyncRecovery
quarantineLocalSyncRecovery acceptQuarantinedLocalState inspectQuarantinedSyncRecovery`.split(/\s+/).sort();

for (const rust of [android, harmony]) {
  const commands = [...rust.matchAll(/^    "(\w+)",$/gm)].map(m => m[1]).sort();
  const cases = [...rust.matchAll(/^        "(\w+)" =>/gm)].map(m => m[1]).sort();
  assert.deepEqual(commands, expected);
  assert.deepEqual(cases, expected);
  assert.match(rust, /args\.get\("choice"\)\.is_none\(\)/);
  assert.match(rust, /args\["reviewedVersions"\]/);
}
assert.equal(android.slice(android.indexOf('async fn invoke')), harmony.slice(harmony.indexOf('async fn invoke')));
for (const command of expected.filter(c => /^(github|sync|signOut)/.test(c))) {
  assert.ok(kotlin.includes('"' + command + '"'), command);
  assert.ok(ark.includes("'" + command + "'"), command);
}
for (const platform of ['android', 'harmony']) {
  const host = source(platform + '/rust/src/lib.rs');
  const root = platform === 'android' ? source('android/rust/src/host_graph.rs') : host;
  assert.match(root, /mobile_product_whitelist = true/);
  assert.match(root, /bind_restore_runtime_effects/);
  assert.match(host, /mobile_sync::invoke/);
  const port = source(platform + '/rust/src/credentials.rs');
  for (const method of ['bind_sync_gate', 'export_sync_credentials_readonly', 'export_sync_credentials',
    'replace_sync_credentials', 'read_sync_secret', 'write_sync_secret', 'remove_sync_secret']) {
    assert.ok(port.includes('fn ' + method + '('), method);
  }
}
assert.match(source('android/kotlin/OpenLessNative.kt'), /external fun nativeInvoke\(command: String, argsJson: String\): String/);
assert.match(source('android/rust/src/lib.rs'), /Java_com_openless_app_OpenLessNative_nativeInvoke\([\s\S]*?command: JString,\s*args: JString,\s*\) -> jstring/);
const declarations = [...types.matchAll(/export const (\w+):/g)].map(m => m[1]).sort();
const exportsCpp = [...bridge.matchAll(/\{"(\w+)", nullptr, \w+, nullptr/g)].map(m => m[1]).sort();
assert.deepEqual(declarations, exportsCpp);
assert.match(types, /syncAsync: \(command: string, args: string\) => Promise<string>/);
assert.match(bridge, /extern "C" char\* openless_sync_invoke\(const char\*, const char\*\)/);
assert.match(source('harmony/rust/src/lib.rs'), /extern "C" fn openless_sync_invoke\(\s*command: \*const c_char,\s*args: \*const c_char,\s*\) -> \*mut c_char/);
for (const path of ['android/kotlin/OpenLessImeService.kt', main + 'ets/inputmethod/OpenLessInputMethod.ets',
  main + 'ets/inputmethod/VoiceClient.ets']) {
  assert.doesNotMatch(source(path), /syncAsync|recoveryPhrase|device_seed|syncNow|syncCreateVault|syncUnlock/);
}
assert.match(kotlin, /FLAG_SECURE/);
assert.match(ark, /copyOption\(CopyOptions.None\)/);
assert.doesNotMatch(kotlin + ark, /Log\.|console\.|setPrimaryClip|setPasteData|putExtra/);

function compile(path) {
  const input = source(path).replace(/^import .*;\r?\n/gm, '');
  const result = ts.transpileModule(input, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
    reportDiagnostics: true,
  });
  assert.deepEqual(result.diagnostics, [], path);
  return result.outputText;
}
for (const file of ['CredentialVault', 'HarmonyApi', 'entryability/EntryAbility', 'inputmethod/VoiceClient']) {
  compile(main + 'ets/' + file + '.ets');
}

// Exercise the actual scheduling decisions with a controlled native bridge and clock.
const exports = {};
let onAvailable;
let state = 'Locked';
let localChanged = false;
const calls = [];
const timers = new Map();
let id = 0;
const nativeHost = {
  async syncAsync(name) {
    if (name === '__drain_sync_events') return JSON.stringify({ ok: true, value: {
      localChanged, events: [{ type: 'sync_conflicts_changed', payload: 2 }],
    } });
    assert.equal(name, 'syncStatus');
    return JSON.stringify({ ok: true, value: { mode: 'CustomWebDav', state, deviceId: 'joined' } });
  },
};
vm.runInNewContext(compile(main + 'ets/SyncRuntime.ets'), {
  connection: { createNetConnection: () => ({
    on(kind, callback) { assert.equal(kind, 'netAvailable'); onAvailable = callback; },
    register() {}, unregister() {},
  }) },
  exports, nativeHost, setInterval: () => 1, clearInterval: () => {},
  setTimeout: fn => { timers.set(++id, fn); return id; }, clearTimeout: n => timers.delete(n),
});
const runtime = exports.mainSync;
runtime.attach(async name => { calls.push(name); return '{"ok":true}'; });
await runtime.run();
assert.deepEqual(calls, []);
timers.clear();
onAvailable();
assert.equal(timers.size, 1, 'network recovery schedules at most one check');
state = 'Ready';
await runtime.run();
assert.deepEqual(calls, ['syncNow']);
let notified = 0;
runtime.onChange = (kind, count) => { assert.equal(kind, 'sync_conflicts_changed'); notified += count; };
timers.clear();
await runtime.drain();
assert.equal(notified, 2);
assert.equal(timers.size, 0, 'sync events must never recursively schedule another sync');
localChanged = true;
await runtime.drain();
await runtime.drain();
assert.equal(timers.size, 1, 'local edits coalesce');
runtime.pause();
await runtime.run();
assert.equal(timers.size, 0);
assert.deepEqual(calls, ['syncNow']);

// Run the component's non-visual actions without an SDK. The ArkUI builders
// are left for the native compiler, not reinterpreted as JavaScript.
const logic = ark.slice(0, ark.indexOf('  @Builder'))
  .replace(/^import .*;\r?\n/gm, '').replace('@Component', '')
  .replace('export struct CloudSync', 'export class CloudSync').replaceAll('@State ', '') + '}';
const component = ts.transpileModule(logic, {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  reportDiagnostics: true,
});
assert.deepEqual(component.diagnostics, []);
const actions = [];
const ui = {};
vm.runInNewContext(component.outputText, {
  exports: ui, HarmonyApi: class {
    async cloud(command, args) {
      actions.push([command, JSON.parse(args)]);
      if (command === 'syncCreateVault') return JSON.stringify({ ok: true, value: {
        recoveryPhrase: 'only-once', status: { mode: 'CustomWebDav', state: 'Error', scopes: ['Core'] },
      } });
      return '{"ok":true,"value":[]}';
    }
  },
});
const screen = new ui.CloudSync();
assert.deepEqual(Array.from(screen.scopes()), ['Core']);
screen.history = true;
assert.deepEqual(Array.from(screen.scopes()), ['Core', 'History']);
screen.pass = 'example-local-passphrase';
await screen.create();
assert.equal(actions.length, 0, 'no vault creation before privacy mode is ready');
screen.privacy = {};
await screen.create();
assert.equal(screen.phrase, 'only-once', 'an unconfirmed vault commit must still display its recovery phrase');
assert.equal(screen.pass, '');
assert.ok(!JSON.stringify(actions).includes('only-once'));
const row = { conflictId: 'conflict', reviewedVersions: [null, 'opaque'] };
await screen.resolve(row, null);
assert.deepEqual(actions.find(([name]) => name === 'syncResolveConflict')[1], { ...row, choice: null });
const manifest = JSON.parse(source(main + 'module.json5'));
assert.ok(manifest.module.requestPermissions.some(p => p.name === 'ohos.permission.PRIVACY_WINDOW'));

const facade = {};
const nativeCalls = [];
vm.runInNewContext(compile(main + 'ets/HarmonyApi.ets'), {
  exports: facade, VoiceClient: class {}, nativeHost: {
    invoke(name) { nativeCalls.push(name); return '{"ok":true}'; },
    async invokeAsync(name) { nativeCalls.push(name); return '{"ok":true,"value":[]}'; },
    async syncAsync(name) { nativeCalls.push(name); return '{"ok":true}'; },
  },
});
const api = new facade.HarmonyApi();
for (const name of [...expected, '__credential_writes', '__ack_credential_writes', '__hydrate_credential', '__drain_sync_events']) {
  assert.equal(JSON.parse(api.invoke(name, '{}')).ok, false, name);
  assert.equal(JSON.parse(await api.invokeAsync(name, '{}')).ok, false, name);
}
assert.deepEqual(nativeCalls, [], 'the web proxy never dispatches protected mobile operations');
assert.equal(JSON.parse(await api.cloud('syncStatus', '{}')).ok, true);
assert.deepEqual(nativeCalls, ['syncStatus']);

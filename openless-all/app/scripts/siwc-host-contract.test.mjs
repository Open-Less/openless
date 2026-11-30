import vm from 'node:vm';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
const read = (path) =>
  readFileSync(new URL('../' + path, import.meta.url), 'utf8').replace(/\r\n/g, '\n');
const commands = read('../macos/src-tauri/src/commands/siwc.rs');
assert(/app\s*\.shell\(\)\s*\.open\(launch\.authorization_url\(\),\s*None\)/.test(commands));
const androidCommands = read(['src-tauri', 'src/commands/siwc.rs'].join('/'));
assert(androidCommands.includes('siwc_authorization_lease(true)'));
assert(androidCommands.includes('siwc_authorization_lease(false)'));
assert.equal((commands.match(/ensure_main_window/g) || []).length, 3);
for (const platform of ['macos', 'windows']) {
  const registry = read(`../${platform}/src-tauri/src/lib.rs`);
  for (const name of ['siwc_status', 'siwc_models', 'siwc_action'])
    assert.equal((registry.match(new RegExp('commands::' + name + ',', 'g')) || []).length, 1);
}
const runtime = read('../android/kotlin/OpenLessRuntimeService.kt');
for (const method of ['acquireAuthorization', 'releaseAuthorization'])
  assert(new RegExp('@androidx.annotation.Keep\\s+@JvmStatic fun ' + method).test(runtime));
// IME teardown now uses the same current-demand reconciliation as JNI releases;
// behavioral lease/IME overlap and stale-release coverage runs in Android instrumentation.
assert(runtime.includes('authorizationUsers = maxOf(0, authorizationUsers - 1)'));
assert(runtime.includes('imeRequested || authorizationUsers > 0'));
assert(runtime.includes('if (!runtimeRequestedLocked())'));
assert(runtime.includes('mainHandler.post'));
assert(runtime.includes('synchronized(demandLock)'));
assert(
  read('../android/kotlin/OpenLessImeService.kt').includes(
    'OpenLessRuntimeService.setImeRequested(this, false)',
  ),
);
const assets = read('../harmony/rust/src/siwc.rs');
assert(assets.includes('OH_Asset_Update'));
assert(assets.includes('blob(VERSION, previous)'));
assert(assets.includes('number(SYNC, 0)'));
assert(!assets.includes('__credential_writes'));
const vault = read('../macos/src-tauri/src/persistence/siwc.rs');
assert(vault.includes('keyring::Entry::new(crate::build_identity::SIWC_SERVICE, key)'));
const identity = read('../macos/src-tauri/src/build_identity.rs');
assert.match(identity, /pub\(crate\) const DEV: bool = cfg!\(feature = "dev-build"\)/);
assert.match(
  identity,
  /pub\(crate\) const SIWC_SERVICE: &str = if DEV \{\s*"com\.openless\.app\.dev\.siwc"\s*\} else \{\s*"com\.openless\.app\.siwc"\s*\}/,
);
assert(vault.includes('entry("vault.v1")'));
assert.match(vault, /locked_head\(&lock[^]*?entry\("vault\.v1"\)\?\s*\.set_password\(&payload\)/);
assert.match(
  read('../windows/src-tauri/src/persistence/siwc.rs'),
  /locked_head\(&lock[^]*?self\.read\("head"\)[^]*?self\.write\("head", next\)/,
);
assert(!read('src/lib/ipc/siwc.ts').includes('authorizationUrl'));
console.log(
  'SIWC host contracts: desktop/mobile commands, Android lease, local-only vaults and native CAS passed',
);

// Exercise the actual manifest merger on an existing generated service, without disk writes.
const mergeSource = read('../android/scripts/merge-android-overlay-manifest.mjs')
  .replace(/^#!.*\n/, '')
  .replace(/^import .*;\n/gm, '')
  .replaceAll('import.meta.url', JSON.stringify('file:///fixture/merge.mjs'));
let manifest =
  '<manifest><application><service android:name=".OpenLessRuntimeService" android:exported="false" android:foregroundServiceType="specialUse"><property android:name="android.app.PROPERTY_SPECIAL_USE_FGS_SUBTYPE" android:value="ime_runtime" /></service></application></manifest>';
const merge = () =>
  vm.runInNewContext(mergeSource, {
    URL,
    fileURLToPath: () => '/fixture/AndroidManifest.xml',
    existsSync: () => true,
    readFileSync: () => manifest,
    writeFileSync: (_path, value) => {
      manifest = value;
    },
    console: { log() {}, error() {} },
    process: {
      argv: ['node', 'merge.mjs'],
      exit(code) {
        throw Error('merge exit ' + code);
      },
    },
  });
merge();
assert(manifest.includes('user-initiated ChatGPT authorization callback'));
assert(!manifest.includes('android:value="ime_runtime"'));
const updated = manifest;
merge();
assert.equal(manifest, updated);
console.log(
  'SIWC Android manifest: existing service purpose updated idempotently without microphone gating',
);

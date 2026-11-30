import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
const read = (p) => readFileSync(new URL('../' + p, import.meta.url), 'utf8');
const overlay = JSON.parse(read('../macos/src-tauri/tauri.conf.json'));
assert.deepEqual(
  overlay.bundle.externalBin,
  ['../native-capsule/target/bundle/openless-native-capsule'],
  'let Tauri bundle and sign the native capsule as a sidecar',
);
assert.equal(overlay.bundle.macOS.files, undefined, 'do not stage unsigned binaries as files');
for (const config of [
  overlay,
  ...['dev', 'trial'].map((flavor) =>
    JSON.parse(read(`../macos/src-tauri/tauri.${flavor}.conf.json`)),
  ),
]) {
  assert.match(
    config.build.beforeBuildCommand.script,
    /^bash \.\.\/scripts\/bundle-native-capsule\.sh && /,
    'the helper must exist before tauri-build copies it',
  );
}
assert.match(
  read('../macos/scripts/bundle-native-capsule.sh'),
  /-output "target\/bundle\/openless-native-capsule-\$\{triple\}"/,
);
const build = read('../macos/scripts/build-mac.sh');
assert.match(build, /node_modules\/\.bin\/tauri/);
assert.doesNotMatch(build, /stage-macos-mlx|check:macos-metal|KEEP_QWEN_DIR/);
assert.doesNotMatch(build, /--bundles app|codesign --force|hdiutil create/);
assert.match(build, /stapler validate/);
assert.match(build, /包含已下架的 MLX 运行资源/);
assert.match(overlay.build.beforeBuildCommand.script, /npm --prefix \.\.\/\.\.\/app run build$/);
// Apple Speech is a system service, independent of the retired MLX runtime.
assert.match(read('../macos/Info.plist'), /NSSpeechRecognitionUsageDescription/);
assert.match(read('../macos/src-tauri/build.rs'), /cargo:rustc-link-lib=framework=Speech/);
assert.match(build, /check-macos-audio-usage-description/);
console.log('macOS optional runtime bundle contracts passed');

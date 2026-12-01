import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const read = (file) => readFileSync(new URL(`../${file}`, import.meta.url), 'utf8');
const cargo = read('src-tauri/Cargo.toml');
const sherpaDependencies = cargo
  .split(/(?=^\[)/m)
  .filter((table) => /^sherpa-onnx = /m.test(table));
assert.equal(sherpaDependencies.length, 1);
assert.match(
  sherpaDependencies[0],
  /all\(target_os = "android", target_arch = "aarch64"\).*\n.*"=1.13.8".*"shared"/,
);

const native = 'src-tauri/src/asr/local/sherpa_engine/';
const manager = read(`${native}mod.rs`);
const pins = read(`${native}assets.rs`);
for (const [stem, bytes, hash] of [
  ['osx-arm64-shared', 8292111, 'f3e0cbd86cc3f38dad30c97921b40e9a8bcc6f2c943777eb76ad77176993e417'],
  ['osx-x64-shared', 9538955, 'c4d94cce92b6e04df1f17d247c3ac4e61b21359be80e940a0408e039e36a4d7e'],
  [
    'win-x64-shared-MT-Release',
    7536080,
    'a1253e665c4f236119c443c8932a8acfca32a546c78c05962d483c9a0eae21b7',
  ],
]) {
  assert.match(
    pins,
    new RegExp(`sherpa-onnx-v1.13.8-${stem}-no-tts-lib",\\s*bytes: ${bytes},\\s*sha256: "${hash}"`),
  );
}
const install = manager.slice(manager.indexOf('async fn install'));
const ordering = [
  'runtime.tar.bz2.part',
  'Phase::Downloading',
  'Phase::Verifying',
  'digest(&part)? == asset.sha256',
  'Phase::Extracting',
  'verify_libraries(&extracted',
  'begin_load(&cancel',
  'fs::rename(extracted',
  'native::load(&dir)',
];
let after = 0;
for (const step of ordering) {
  const at = install.indexOf(step, after);
  assert.ok(at >= after, `missing/out-of-order installation step ${step}`);
  after = at + step.length;
}
assert.match(manager, /cancel\.wait_for/);
assert.match(manager, /\.job[\s\S]*?job\.done\.clone\(\)/);
const ui = read('src/features/local-asr/SherpaEngineStatus.tsx');
for (const page of ['index.tsx', 'ExperimentalAsrSection.tsx']) {
  assert.match(read(`src/features/local-asr/${page}`), /<SherpaEngineStatus\s*\/>/);
}
for (const key of new Set(
  [...ui.matchAll(/localAsr\.(sherpaEngine\w+)/g)].map((match) => match[1]),
)) {
  for (const locale of ['zh-CN', 'zh-TW', 'en', 'ja', 'ko', 'de', 'es', 'fr']) {
    assert.match(read(`src/i18n/${locale}.ts`), new RegExp(`${key}: '[^']+'`), `${locale}: ${key}`);
  }
}
assert.match(ui, /<progress/);
assert.match(ui, /openExternal\(repo\)/);
assert.match(ui, /variant="blue"/);
console.log('Sherpa engine install, ABI dependency, UI and locale contracts passed');

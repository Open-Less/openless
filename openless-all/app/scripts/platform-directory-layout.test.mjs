import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const app = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const repo = resolve(app, '../..');
const all = resolve(app, '..');
const read = (path) => readFileSync(resolve(all, path), 'utf8');
const required = [
  'android/kotlin/test',
  'android/kotlin/androidTest',
  'android/frontend/components/AndroidPermissionsPanel.tsx',
  'android/manifests/AndroidManifest.v1.snippet.xml',
  'android/aidl',
  'harmony/entry/src/main/cpp/CMakeLists.txt',
  'harmony/rust/Cargo.toml',
  'linux/host/Cargo.toml',
  'linux/host/package-revision',
  'linux/web/Cargo.toml',
  'linux/fcitx5-plugin/CMakeLists.txt',
  'windows/ime/OpenLessIme.sln',
  'windows/nsis/openless-ime-hooks.nsh',
  'windows/wix/openless-ime.wxs',
  'macos/Info.plist',
  'macos/Entitlements.plist',
  'macos/dmg/layout.json',
  'macos/dmg/installer-background.tiff',
  'macos/dmg/installer-background@2x.png',
  'app/mobile-ime/CMakeLists.txt',
  'app/scripts/build-mobile-rime.py',
  'app/src-tauri/icons/android',
  'app/src-tauri/src/android/jni.rs',
  'app/src-tauri/tauri.conf.json',
  'app/src-tauri/tauri.android.conf.json',
  'app/crates/openless-tauri-shared/Cargo.toml',
  'app/vendor/cpal/Cargo.toml',
  'app/vendor/tauri-runtime-wry/Cargo.toml',
  'macos/src-tauri/Cargo.toml',
  'macos/native-capsule/Cargo.toml',
  'windows/src-tauri/Cargo.toml',
  'windows/native-capsule/Cargo.toml',
];
for (const path of required) assert.ok(existsSync(resolve(all, path)), path);

for (const path of ['app/native-capsule', 'app/src-tauri/backend-tests']) {
  assert.ok(!existsSync(resolve(all, path)), `retired desktop directory: ${path}`);
}
const macBundle = JSON.parse(read('macos/src-tauri/tauri.conf.json')).bundle;
const windowsBundle = JSON.parse(read('windows/src-tauri/tauri.conf.json')).bundle;
const layout = JSON.parse(read('macos/dmg/layout.json'));
for (const [platform, paths] of [
  [
    'macos',
    [
      macBundle.macOS.infoPlist,
      macBundle.macOS.entitlements,
      macBundle.macOS.dmg.background,
      layout.retinaBackground,
      ...macBundle.icon,
      ...Object.keys(macBundle.resources),
    ],
  ],
  [
    'windows',
    [
      windowsBundle.windows.nsis.installerHooks,
      ...windowsBundle.windows.wix.fragmentPaths,
      ...windowsBundle.icon,
      ...Object.keys(windowsBundle.resources),
    ],
  ],
]) {
  for (const path of paths)
    assert.ok(
      existsSync(resolve(all, platform, 'src-tauri', path)),
      `${platform} Tauri asset: ${path}`,
    );
}
for (const member of ['linux/host', 'linux/web', 'harmony/rust']) {
  assert.match(read(`${member}/Cargo.toml`), /workspace = "\.\.\/\.\.\/app"/);
  assert.match(read(`${member}/Cargo.toml`), /path = "\.\.\/\.\.\/app\/crates\/openless-core"/);
  assert.ok(read('app/Cargo.toml').includes(`"../${member}"`));
}

const files = execFileSync('git', ['ls-files', '-z'], { cwd: repo, encoding: 'utf8' })
  .split('\0')
  .filter(Boolean);
const movedScripts = files.filter((path) =>
  /^openless-all\/(?:android|harmony|linux|windows|macos)\/scripts\//.test(path),
);
assert.ok(movedScripts.length >= 69, 'platform operational scripts must remain tracked');
for (const path of movedScripts) {
  assert.ok(existsSync(resolve(repo, path)), path);
  assert.ok(
    !existsSync(resolve(app, 'scripts', path.split('/scripts/')[1])),
    `duplicate app script: ${path}`,
  );
}
assert.ok(
  files.filter((path) => /^openless-all\/app\/scripts\/[^/]+\.test\.mjs$/.test(path)).length >= 105,
  'remaining script contracts and this layout contract remain discoverable',
);

const oldPlatform = new RegExp(
  ['openless-all', 'app', '(?:android|harmony|linux-egui|windows-ime)(?:/|\\b)'].join('/'),
);
const oldBundle = new RegExp(
  ['src-tauri', '(?:dmg|nsis|wix)(?:/|\\b)|src-tauri/(?:Info|Entitlements)\\.plist'].join('/'),
);
const scriptNames = movedScripts.map((path) => path.split('/scripts/')[1]);
const activeExtensions =
  /(?:\.(?:[cm]?[jt]sx?|sh|zsh|ps1|cmd|py|rs|toml|json|json5|ya?ml|md|txt|patch|sln|vcxproj|props|targets|nsh|wxs)|(?:^|\/)CMakeLists\.txt)$/;
for (const path of files) {
  // AOCI indexes are maintained in a separate task and may describe old trees.
  if (!activeExtensions.test(path) || path.startsWith('.aoci/') || /^aoci[^/]*\.txt$/.test(path))
    continue;
  // This tool reads immutable tar trees from released tags, where these paths
  // really existed; its current-client side already uses app/Cargo.toml.
  if (path === 'scripts/test-sync-v1-released.py') {
    const source = readFileSync(resolve(repo, path), 'utf8');
    for (const line of source.split('\n')) {
      if (oldPlatform.test(line)) assert.ok(line.includes('extract(ROOT, RELEASES[release]'));
    }
    continue;
  }
  // This patch addresses the iOS prepared mirror's internal symlink, not the
  // repository layout. prepare-core.py maps that symlink to the Linux root.
  if (path === 'openless-all/ios/CoreHost/Patches/ios-input-contracts.patch') continue;
  const source = readFileSync(resolve(repo, path), 'utf8');
  assert.ok(!oldPlatform.test(source), `obsolete platform path: ${path}`);
  assert.ok(!oldBundle.test(source), `obsolete bundle path: ${path}`);
  for (const name of scriptNames) {
    const oldScript = ['openless-all', 'app', 'scripts', name].join('/');
    assert.ok(!source.includes(oldScript), `obsolete script path in ${path}: ${name}`);
  }
}

// These are Android JVM class names, never filesystem paths. Keep the vendored
// JNI contract exact even though "android/" is now outside the app directory.
const androidMedia = read('app/vendor/cpal/src/host/oboe/android_media.rs');
for (const name of ['AudioTrack', 'AudioRecord']) {
  assert.ok(androidMedia.includes(`"android/media/${name}"`));
}
assert.ok(!androidMedia.includes('"../android/media/'));

const mirror = read('windows/scripts/windows-build-gnu.ps1');
assert.match(mirror, /git -c core\.quotePath=false ls-files --cached --others --exclude-standard/);
assert.match(mirror, /Join-Path \$MirrorRoot "windows"/);
assert.match(mirror, /Copy-Item -LiteralPath \(Join-Path \$allRoot \$relative\)/);
const frontend = read('harmony/scripts/build-harmony-frontend.sh');
assert.match(frontend, /"\$APP_ROOT\/mobile-ime"/);
assert.match(frontend, /shutil\.copytree\(mobile_ime, target \/ 'mobile-ime'/);
assert.match(read('windows/wix/openless-ime.wxs'), /Source="\$\(env\.OPENLESS_IME_DLL_X64\)"/);
assert.match(read('windows/wix/openless-ime.wxs'), /Source="\$\(env\.OPENLESS_IME_DLL_X86\)"/);
console.log('Platform directory layout, source paths, and bundle assets passed');

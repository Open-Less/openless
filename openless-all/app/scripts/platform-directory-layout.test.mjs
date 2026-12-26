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
  'linux/host/build.rs',
  'linux/host/packaging/icons',
  'linux/scripts/package-linux.sh',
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
];
for (const path of required) assert.ok(existsSync(resolve(all, path)), path);

const config = JSON.parse(read('desktop/tauri.conf.json'));
const layout = JSON.parse(read('macos/dmg/layout.json'));
assert.ok(existsSync(resolve(all, 'macos', layout.retinaBackground)), layout.retinaBackground);
for (const path of [
  config.bundle.macOS.infoPlist,
  config.bundle.macOS.entitlements,
  config.bundle.windows.nsis.installerHooks,
  ...config.bundle.windows.wix.fragmentPaths,
  config.bundle.macOS.dmg.background,
]) {
  assert.ok(existsSync(resolve(all, 'desktop', path)), `Tauri asset: ${path}`);
}
const linuxPackage = read('linux/scripts/package-linux.sh');
for (const path of ['host/package-revision', 'host/packaging', 'fcitx5-plugin']) {
  assert.ok(linuxPackage.includes(`"$APP_ROOT/../linux/${path}"`), `Linux packaging: ${path}`);
}
for (const member of ['linux/host', 'harmony/rust']) {
  assert.match(read(`${member}/Cargo.toml`), /workspace = "\.\.\/\.\.\/app"/);
  assert.match(read(`${member}/Cargo.toml`), /path = "\.\.\/\.\.\/app\/crates\/openless-core"/);
  assert.ok(read('app/Cargo.toml').includes(`"../${member}"`));
}

// Inspect the current candidate tree, including unstaged new tests and script
// moves. The index alone omits new files and resurrects intentional deletions
// until the integrator stages them. Keep the same strict path/content rules for
// every remaining file; ignored build outputs are never part of this tree.
const gitFiles = (flags) =>
  execFileSync('git', ['ls-files', '-z', ...flags], {
    cwd: repo,
    encoding: 'utf8',
  })
    .split('\0')
    .filter(Boolean);
const candidateFiles = (listed, deleted) => {
  const removed = new Set(deleted);
  return [...new Set(listed)].filter((path) => !removed.has(path)).sort();
};
assert.deepEqual(candidateFiles(['tracked', 'new', 'tracked', 'deleted'], ['deleted']), [
  'new',
  'tracked',
]);
const files = candidateFiles(
  gitFiles(['--cached', '--others', '--exclude-standard']),
  gitFiles(['--deleted']),
);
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
// Assert discovery of live contracts rather than the retired egui-era test count.
const runner = read('app/scripts/frontend-test-runner.mjs');
assert.match(runner, /name\.endsWith\('\.test\.mjs'\)/);
for (const name of ['platform-directory-layout', 'harmony-entry-startup', 'android-ipc-import-boundary']) {
  assert.ok(files.includes(`openless-all/app/scripts/${name}.test.mjs`), `discoverable contract: ${name}`);
}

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
  assert.ok(!oldPlatform.test(path), `obsolete platform file: ${path}`);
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
assert.match(mirror, /Join-Path \$MirrorRoot "openless-all\\windows"/);
assert.match(mirror, /Join-Path \$buildRoot "\.\.\\desktop\\target"/);
assert.match(mirror, /Copy-Item -LiteralPath \(Join-Path \$allRoot \$relative\)/);
const harmonyBuild = read('harmony/scripts/build-harmony-app.sh');
assert.match(harmonyBuild, /OPENLESS_HARMONY_MOBILE_IME:-\$APP_ROOT\/mobile-ime/);
assert.match(harmonyBuild, /shutil\.copytree\(mobile_ime, target \/ 'mobile-ime'/);
assert.doesNotMatch(harmonyBuild, /npm run build|web-dist|dist\/index\.html/);
assert.ok(!existsSync(resolve(all, 'harmony/scripts/build-harmony-frontend.sh')));
assert.ok(!existsSync(resolve(app, 'scripts/build-harmony-app.sh')));
for (const file of [
  'build-profile.json5',
  'entry/src/main/module.json5',
  'entry/src/main/ets/pages/Index.ets',
]) {
  assert.ok(
    !existsSync(resolve(app, 'harmony', file)),
    'the retired app-local Harmony project must not return: ' + file,
  );
}
assert.match(read('windows/wix/openless-ime.wxs'), /Source="\$\(env\.OPENLESS_IME_DLL_X64\)"/);
assert.match(read('windows/wix/openless-ime.wxs'), /Source="\$\(env\.OPENLESS_IME_DLL_X86\)"/);
console.log('Platform directory layout, source paths, and bundle assets passed');

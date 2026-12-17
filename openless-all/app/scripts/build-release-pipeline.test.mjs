import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { planCachePruning } from '../../../scripts/cicd/lib/cache/prune.mjs';
import { REPO_ROOT, resolvePythonCommand } from '../../../scripts/cicd/lib/context.mjs';
import { publishReleaseAssets } from '../../../scripts/cicd/lib/release/github-release.mjs';
import {
  openCaskPullRequest,
  renderUpdatedCask,
  resolveCaskVersionFromDmgs,
} from '../../../scripts/cicd/lib/release/homebrew.mjs';
import {
  buildSignatureIndex,
  stageCompatibilityAliases,
  writeSha256Sums,
  writeUpdaterManifest,
} from '../../../scripts/cicd/lib/release/manifest.mjs';
import { hasCachedIosRime, hasCachedXcodeGen } from '../../../scripts/cicd/lib/platforms/ios.mjs';
import { setupAppleSigningKeychain } from '../../../scripts/cicd/lib/platforms/macos.mjs';
import { buildCargoEnv, resolveAndroidNdkEnv, sanitizeSigningEnv } from '../../../scripts/cicd/lib/toolchain.mjs';

const sandbox = mkdtempSync(join(tmpdir(), 'openless-release-test-'));
try {
  const stageDir = join(sandbox, 'stage');
  const updaterDir = join(sandbox, 'updater');
  const aliasDir = join(sandbox, 'aliases');
  mkdirSync(stageDir, { recursive: true });

  const fakeSig = Buffer.from(
    'untrusted comment: sig\nRWQ=\ntrusted comment: version:2.0.3-Beta.6\tfile:OpenLess_2.0.3-Beta.6_arm64-v8a.apk\nAAAA\n',
  ).toString('base64');

  writeFileSync(join(stageDir, 'OpenLess_aarch64.app.tar.gz'), 'mac-arm-payload');
  writeFileSync(join(stageDir, 'OpenLess_aarch64.app.tar.gz.sig'), fakeSig);
  writeFileSync(join(stageDir, 'OpenLess_2.0.3-Beta.6_aarch64.dmg'), 'mac-arm-dmg');
  writeFileSync(join(stageDir, 'OpenLess_2.0.3-Beta.6_x64-setup.exe'), 'win-nsis');
  writeFileSync(join(stageDir, 'OpenLess_2.0.3-Beta.6_x64-setup.exe.sig'), fakeSig);
  writeFileSync(join(stageDir, 'OpenLess_2.0.3-Beta.6_arm64-v8a.apk'), 'android-arm64');
  writeFileSync(join(stageDir, 'OpenLess_2.0.3-Beta.6_arm64-v8a.apk.sig'), fakeSig);
  writeFileSync(join(stageDir, 'OpenLess_harmony_arm64.hap'), 'harmony-hap');

  const desktopStage = join(sandbox, 'desktop-stage');
  const stageRelease = () => publishReleaseAssets({
    tag: 'v2.0.3-Beta.6-tauri',
    artifactsDir: stageDir,
    stageDir: desktopStage,
    updaterDir,
    expectedPlatforms: 'all',
    dryRun: true,
    env: {},
  });
  stageRelease();
  assert.deepEqual(readdirSync(desktopStage).sort(), [
    'OpenLess_2.0.3-Beta.6_aarch64.dmg',
    'OpenLess_2.0.3-Beta.6_x64-setup.exe',
    'OpenLess_2.0.3-Beta.6_x64-setup.exe.sig',
    'OpenLess_aarch64.app.tar.gz',
    'OpenLess_aarch64.app.tar.gz.sig',
  ]);
  writeFileSync(join(desktopStage, 'stale.apk'), 'previous-stage');
  assert.throws(stageRelease, /paused mobile package/);

  const manifestRes = writeUpdaterManifest({
    target: 'darwin',
    arch: 'aarch64',
    bundleDir: stageDir,
    outputDir: updaterDir,
    version: '2.0.3-Beta.6',
    channel: 'beta',
    releaseTag: 'v2.0.3-Beta.6-tauri',
  });
  assert.equal(manifestRes.manifestName, 'latest-darwin-aarch64-beta.json');
  assert.equal(
    manifestRes.manifest.url,
    'https://dl.aeoform.com/releases/v2.0.3-Beta.6-tauri/OpenLess_aarch64.app.tar.gz',
  );

  const aliases = stageCompatibilityAliases({ sourceDir: stageDir, outputDir: aliasDir });
  assert.equal(aliases.length, 3);

  const sigIndex = buildSignatureIndex({
    directory: stageDir,
    releaseTag: 'v2.0.3-Beta.6-tauri',
    removeDetachedSigs: true,
  });
  assert.equal(sigIndex.schema, 1);
  assert.deepEqual(Object.keys(sigIndex.artifacts), [
    'OpenLess_2.0.3-Beta.6_arm64-v8a.apk',
    'OpenLess_2.0.3-Beta.6_x64-setup.exe',
    'OpenLess_aarch64.app.tar.gz',
  ]);

  const sums = writeSha256Sums(stageDir, {
    retainedRemoteHashes: {
      'OpenLess-Linux-egui-2.0.3-Beta.6-94-x86_64.deb': 'c'.repeat(64),
    },
  });
  assert.equal(sums.count, 7, 'SHA256SUMS must cover every staged asset, retained Draft asset, and updater-signatures.json');
  const sumsContent = readFileSync(sums.outPath, 'utf8');
  assert.match(sumsContent, /OpenLess_harmony_arm64\.hap/);
  assert.match(sumsContent, /OpenLess_2\.0\.3-Beta\.6_aarch64\.dmg/);
  assert.match(sumsContent, /OpenLess-Linux-egui-2\.0\.3-Beta\.6-94-x86_64\.deb/);
  assert.match(sumsContent, /updater-signatures\.json/);

  const caskVersion = resolveCaskVersionFromDmgs('v2.0.3-tauri', [
    'OpenLess_2.0.3+build.20261201_aarch64.dmg',
    'OpenLess_2.0.3+build.20261201_x64.dmg',
  ]);
  assert.equal(caskVersion, '2.0.3+build.20261201');
  const originalCask = readFileSync(join(REPO_ROOT, 'Casks', 'openless.rb'), 'utf8');
  const updatedCask = renderUpdatedCask(originalCask, {
    version: caskVersion,
    armSha256: 'a'.repeat(64),
    intelSha256: 'b'.repeat(64),
  });
  assert.match(updatedCask, /arch arm: "aarch64", intel: "x64"/);
  assert.match(updatedCask, /version "2\.0\.3\+build\.20261201"/);

  const compare = 'https://example.invalid/cask/compare';
  const prEnv = { GITHUB_STEP_SUMMARY: join(sandbox, 'cask-summary') };
  const proposal = { head: 'automation/homebrew-cask', base: 'beta' };
  assert.equal(openCaskPullRequest((path, method, data) => {
    assert.equal(path, '/pulls');
    assert.equal(method, 'POST');
    assert.deepEqual(data, proposal);
    return { html_url: 'created-pr' };
  }, proposal, compare, prEnv), 'created-pr');
  assert.equal(openCaskPullRequest(() => {
    throw new Error('gh: GitHub Actions is not permitted to create or approve pull requests (HTTP 403)');
  }, proposal, compare, prEnv), null);
  assert.ok(readFileSync(prEnv.GITHUB_STEP_SUMMARY, 'utf8').includes(compare));
  assert.throws(() => openCaskPullRequest(() => {
    throw new Error('GitHub unavailable (HTTP 503)');
  }, proposal, compare, prEnv), /HTTP 503/);

  const GB = 1024 * 1024 * 1024;
  const plan = planCachePruning(
    [
      { id: 1, ref: 'refs/pull/100/merge', key: 'v2-rust-win', size_in_bytes: 0.5 * GB, created_at: '2026-12-01T10:00:00Z' },
      { id: 2, ref: 'refs/heads/beta', key: 'v0-rust-macos-msrv-old', size_in_bytes: 0.8 * GB, created_at: '2026-12-01T09:00:00Z' },
      { id: 3, ref: 'refs/heads/beta', key: 'gradle-groovy-dsl-v1-abc', size_in_bytes: 0, created_at: '2026-12-01T09:00:00Z' },
      { id: 4, ref: 'refs/heads/beta', key: 'node-cache-Linux-x64-npm-' + '1'.repeat(64), size_in_bytes: 0.1 * GB, created_at: '2026-12-01T12:00:00Z' },
      { id: 5, ref: 'refs/heads/beta', key: 'node-cache-Linux-x64-npm-' + '2'.repeat(64), size_in_bytes: 0.1 * GB, created_at: '2026-12-01T11:00:00Z' },
      { id: 6, ref: 'refs/heads/beta', key: 'node-cache-Linux-x64-npm-' + '3'.repeat(64), size_in_bytes: 0.1 * GB, created_at: '2026-12-01T10:00:00Z' },
    ],
    { openPrNumbers: new Set(), keepPerFamily: 2, limitBytes: 8 * GB },
  );
  assert.deepEqual(
    plan.toDelete.map((d) => d.entry.id).sort((a, b) => a - b),
    [1, 2, 3, 6],
  );

  const safePlan = planCachePruning(
    [{ id: 99, ref: 'refs/pull/100/merge', key: 'v2-rust-win', size_in_bytes: 0.5 * GB, created_at: '2026-12-01T10:00:00Z' }],
    { openPrNumbers: null, keepPerFamily: 2, limitBytes: 8 * GB },
  );
  assert.equal(safePlan.toDelete.length, 0);

  const sharedCache = { id: 10, ref: 'refs/heads/beta', key: 'v2-rust-macos-release', size_in_bytes: GB, created_at: '2026-12-01T01:00:00Z' };
  const isolatedCache = { ...sharedCache, id: 11, ref: 'refs/tags/v2.0.4-tauri', created_at: '2026-12-02T01:00:00Z' };
  const limitedPlan = planCachePruning([sharedCache, isolatedCache], { limitBytes: GB });
  assert.deepEqual(limitedPlan.retained.map(({ id }) => id), [sharedCache.id]);

  const gradleSnapshot = (id, profile, hash, created_at) => ({
    ...sharedCache, id, created_at,
    key: `gradle-android-v1-Linux-X64-${profile}-${hash.repeat(64)}`,
  });
  const check = gradleSnapshot(12, 'check', 'a', '2026-12-01T01:00:00Z');
  const release = gradleSnapshot(13, 'release', 'a', '2026-12-01T02:00:00Z');
  const olderCheck = gradleSnapshot(14, 'check', 'b', '2025-12-31T00:00:00Z');
  const newerRust = { ...sharedCache, size_in_bytes: 6 * GB, created_at: '2026-12-02T01:00:00Z' };
  const snapshots = [olderCheck, check, release, newerRust];
  const budget = planCachePruning(snapshots);
  assert.equal(budget.retainedBytes, 8 * GB);
  assert.deepEqual(budget.retained.map(({ id }) => id), [newerRust.id, release.id, check.id]);
  const retainedIds = (limitBytes) => planCachePruning(snapshots, { limitBytes }).retained.map(({ id }) => id);
  assert.deepEqual(retainedIds(2 * GB), [release.id, check.id]);
  assert.deepEqual(retainedIds(GB), [release.id]);
  assert.deepEqual(retainedIds(GB / 2), []);

  // 4. Python syntax & behavioral verification of mirror-oss.py and windows-symbol-pair.py
  const py = resolvePythonCommand();
  const pyEnv = {
    ...process.env,
    PYTHONDONTWRITEBYTECODE: '1',
    PYTHONPYCACHEPREFIX: join(sandbox, 'pycache'),
  };
  const pyCompile = spawnSync(
    py.command,
    [
      ...py.prefixArgs,
      '-B',
      '-m',
      'py_compile',
      join(REPO_ROOT, 'scripts/cicd/lib/release/mirror-oss.py'),
      join(REPO_ROOT, 'scripts/cicd/lib/acceptance/windows-symbol-pair.py'),
    ],
    { encoding: 'utf8', env: pyEnv },
  );
  assert.equal(pyCompile.status, 0, pyCompile.stderr);

  const pyUnit = spawnSync(
    py.command,
    [
      ...py.prefixArgs,
      '-B',
      '-c',
      `
import importlib.util, sys
spec = importlib.util.spec_from_file_location("mirror_oss", sys.argv[1])
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)
assert set(mod.UPDATER_TARGETS) == {"darwin-aarch64", "darwin-x86_64", "windows-x86_64"}
releases = [
    {"tag_name": "v2.0.3-tauri", "draft": False, "prerelease": False, "published_at": "2026-12-02T10:00:00Z"},
    {"tag_name": "v2.0.4-tauri", "draft": False, "prerelease": False, "published_at": "2026-12-01T10:00:00Z"},
    {"tag_name": "v2.0.3-Beta.6-tauri", "draft": False, "prerelease": True, "published_at": "2026-12-02T09:00:00Z"},
    {"tag_name": "v2.0.3-Beta.10-tauri", "draft": False, "prerelease": True, "published_at": "2026-12-01T09:00:00Z"},
    {"tag_name": "v2.0.5-tauri", "draft": True, "prerelease": False, "published_at": "2026-12-02T12:00:00Z"},
]
sel = mod.select_releases(releases, "all")
assert sel["stable"]["tag_name"] == "v2.0.4-tauri", sel["stable"]["tag_name"]
assert sel["beta"]["tag_name"] == "v2.0.3-Beta.10-tauri", sel["beta"]["tag_name"]
assert mod.tag_version("v2.0.3-Beta.6-tauri") == "2.0.3-Beta.6"
`,
      join(REPO_ROOT, 'scripts/cicd/lib/release/mirror-oss.py'),
    ],
    { encoding: 'utf8', env: pyEnv },
  );
  assert.equal(pyUnit.status, 0, pyUnit.stderr);

  const sanitized = sanitizeSigningEnv({
    APPLE_CERTIFICATE: '',
    APPLE_CERTIFICATE_PASSWORD: '   ',
    APPLE_ID: '',
    TAURI_SIGNING_PRIVATE_KEY: '',
    TAURI_SIGNING_PRIVATE_KEY_PASSWORD: 'secret-without-key',
    KEEP_ME: '1',
  });
  assert.equal('APPLE_CERTIFICATE' in sanitized, false);
  assert.equal('APPLE_CERTIFICATE_PASSWORD' in sanitized, false);
  assert.equal('APPLE_ID' in sanitized, false);
  assert.equal('TAURI_SIGNING_PRIVATE_KEY' in sanitized, false);
  assert.equal('TAURI_SIGNING_PRIVATE_KEY_PASSWORD' in sanitized, false);
  assert.equal(sanitized.KEEP_ME, '1');

  const cargoSanitized = buildCargoEnv({
    baseEnv: { APPLE_CERTIFICATE: '', TAURI_SIGNING_PRIVATE_KEY: '' },
    platform: 'macos',
    mode: 'fast',
  });
  assert.equal('APPLE_CERTIFICATE' in cargoSanitized, false);
  assert.equal('TAURI_SIGNING_PRIVATE_KEY' in cargoSanitized, false);

  const adhocSigning = setupAppleSigningKeychain(
    {
      APPLE_CERTIFICATE: '',
      APPLE_CERTIFICATE_PASSWORD: '',
      APPLE_ID: 'leftover@example.com',
      APPLE_TEAM_ID: 'TEAM123',
    },
    true,
  );
  assert.equal(adhocSigning.env.APPLE_SIGNING_IDENTITY, '-');
  assert.equal('APPLE_CERTIFICATE' in adhocSigning.env, false);
  assert.equal('APPLE_ID' in adhocSigning.env, false);
  assert.equal('APPLE_TEAM_ID' in adhocSigning.env, false);

  const fakeIosRoot = join(sandbox, 'ios-cache-root');
  for (const rel of [
    'Frameworks/device/libOpenLessRime.a',
    'Resources/Rime/build/pinyin_simp.table.bin',
    'Resources/Licenses/librime-LICENSE.txt',
    'Resources/Licenses/boost-LICENSE.txt',
  ]) {
    const p = join(fakeIosRoot, rel);
    mkdirSync(join(p, '..'), { recursive: true });
    writeFileSync(p, 'stub');
  }
  assert.equal(hasCachedIosRime('device', fakeIosRoot), false, 'Must reject warm cache missing rime_api.h');
  mkdirSync(join(fakeIosRoot, '.vendor/librime/src'), { recursive: true });
  writeFileSync(join(fakeIosRoot, '.vendor/librime/src/rime_api.h'), '// header\n');
  assert.equal(hasCachedIosRime('device', fakeIosRoot), true, 'Must accept complete warm cache with rime_api.h');

  mkdirSync(join(fakeIosRoot, '.build-tools/XcodeGen/.build/release'), { recursive: true });
  writeFileSync(join(fakeIosRoot, '.build-tools/XcodeGen/.build/release/xcodegen'), 'bin');
  assert.equal(
    hasCachedXcodeGen(fakeIosRoot, { PATH: '' }),
    false,
    'Must reject cached xcodegen binary when SettingPresets/base.yml is missing',
  );
  mkdirSync(join(fakeIosRoot, '.build-tools/XcodeGen/SettingPresets'), { recursive: true });
  writeFileSync(join(fakeIosRoot, '.build-tools/XcodeGen/SettingPresets/base.yml'), 'CLANG_ENABLE_OBJC_ARC: YES\n');
  assert.equal(hasCachedXcodeGen(fakeIosRoot, { PATH: '' }), true);

  const ndkHost = { darwin: 'darwin-x86_64', linux: 'linux-x86_64', win32: 'windows-x86_64' }[process.platform];
  const fakeNdk = join(sandbox, 'android-ndk');
  mkdirSync(join(fakeNdk, 'toolchains', 'llvm', 'prebuilt', ndkHost, 'bin'), { recursive: true });
  const ndkEnv = resolveAndroidNdkEnv({ ANDROID_NDK_HOME: fakeNdk });
  const readTauriConfig = (file) => JSON.parse(readFileSync(join(REPO_ROOT, 'openless-all/app/src-tauri', file), 'utf8'));
  const minSdk = readTauriConfig('tauri.android.conf.json').bundle?.android?.minSdkVersion
    ?? readTauriConfig('tauri.conf.json').bundle.android.minSdkVersion;
  const extension = process.platform === 'win32' ? '.cmd' : '';
  assert.ok(ndkEnv.CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER.endsWith(`aarch64-linux-android${minSdk}-clang${extension}`));
  assert.ok(ndkEnv.CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_LINKER.endsWith(`armv7a-linux-androideabi${minSdk}-clang${extension}`));
  assert.ok(ndkEnv.CARGO_TARGET_I686_LINUX_ANDROID_LINKER.endsWith(`i686-linux-android${minSdk}-clang${extension}`));
  assert.ok(ndkEnv.CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER.endsWith(`x86_64-linux-android${minSdk}-clang${extension}`));
} finally {
  rmSync(sandbox, { recursive: true, force: true });
}

console.log('build-release-pipeline.test.mjs passed');

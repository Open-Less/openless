import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { extractCacheFamily, planCachePruning } from '../cicd/lib/cache/prune.mjs';
import { REPO_ROOT, resolvePythonCommand } from '../cicd/lib/context.mjs';
import { findReleaseCandidate } from '../cicd/lib/release/candidate.mjs';
import { publishReleaseAssets } from '../cicd/lib/release/github-release.mjs';
import {
  openCaskPullRequest,
  renderUpdatedCask,
  resolveCaskVersionFromDmgs,
} from '../cicd/lib/release/homebrew.mjs';
import {
  buildSignatureIndex,
  stageCompatibilityAliases,
  writeSha256Sums,
  writeUpdaterManifest,
} from '../cicd/lib/release/manifest.mjs';
import { checkIos, hasCachedIosRime, hasCachedXcodeGen } from '../cicd/lib/platforms/ios.mjs';
import { checkLinux } from '../cicd/lib/platforms/linux.mjs';
import { setupAppleSigningKeychain } from '../cicd/lib/platforms/macos.mjs';
import {
  copyIntoArtifactDir,
  organizeDownloadedArtifacts,
  platformOutputPaths,
  stageDirectoryIntoPlatform,
} from '../cicd/lib/artifacts.mjs';
import { buildCargoEnv, sanitizeSigningEnv } from '../cicd/lib/toolchain.mjs';

const sandbox = mkdtempSync(join(tmpdir(), 'openless-release-test-'));
try {
  const stageDir = join(sandbox, 'stage');
  const updaterDir = join(sandbox, 'updater');
  const aliasDir = join(sandbox, 'aliases');
  mkdirSync(stageDir, { recursive: true });

  const fakeSig = Buffer.from(
    'untrusted comment: sig\nRWQ=\ntrusted comment: version:2.0.3-Beta.6\tfile:OpenLess_2.0.3-Beta.6_arm64-v8a.apk\nAAAA\n',
  ).toString('base64');

  // The marker alone is insufficient. Require the successful protected Build
  // and exactly one live immutable artifact for every release target.
  const sha = 'a'.repeat(40);
  const repository = 'Open-Less/openless';
  const run = {
    path: '.github/workflows/build.yml', event: 'workflow_dispatch', status: 'completed', conclusion: 'success',
    head_sha: sha, head_branch: 'beta', repository: { id: 1, full_name: repository }, head_repository: { id: 1 },
  };
  const marker = { name: 'release-candidate-v1', expired: false, workflow_run: {
    id: 42, head_sha: sha, head_branch: 'beta', repository_id: 1, head_repository_id: 1,
  } };
  const packages = [
    'macos-aarch64', 'macos-x86_64', 'windows-x64', 'linux-x86_64', 'ios-arm64',
  ].map((name, i) => ({ name: `openless-${name}`, id: i + 1, size_in_bytes: 100, digest: `sha256:${'1'.repeat(64)}` }));
  const candidateTag = 'v2.0.3-Beta.6-tauri';
  function lookup({ markers = [marker], metadata = run, artifacts = packages, requestedRun = '' } = {}) {
    return findReleaseCandidate({ sha, tag: candidateTag, repository, requestedRun, api(path) {
      if (path.endsWith('artifacts?name=release-candidate-v1&per_page=100')) return { artifacts: markers };
      if (path.endsWith('/runs/42')) return metadata;
      assert.ok(path.endsWith('/runs/42/artifacts?per_page=100'), path);
      return { artifacts };
    } });
  }
  assert.deepEqual(lookup({ requestedRun: '42' }), { runId: 42, artifactIds: packages.map((p) => p.id) });
  const taggedMarker = { ...marker, workflow_run: { ...marker.workflow_run, head_branch: candidateTag } };
  const taggedRun = { ...run, event: 'push', path: '.github/workflows/release.yml', head_branch: candidateTag };
  assert.deepEqual(lookup({ markers: [taggedMarker], metadata: taggedRun }), lookup());
  const incompleteDownload = join(sandbox, 'download-without-linux');
  assert.throws(() => publishReleaseAssets({
    tag: candidateTag, repository, artifactsDir: incompleteDownload, stageDir, updaterDir,
    expectedPlatforms: 'all', env: { OPENLESS_FULL_BETA: 'true', LINUX_ACCEPTED_RELEASE_TAG: 'older-tag' },
  }), /Linux device acceptance is required to publish all platforms/);
  for (const pkg of packages.filter((p) => p.name !== 'openless-linux-x86_64')) mkdirSync(join(incompleteDownload, pkg.name), { recursive: true });
  assert.throws(() => publishReleaseAssets({
    tag: candidateTag, repository, artifactsDir: incompleteDownload,
    stageDir: join(sandbox, 'incomplete-stage'), updaterDir, expectedPlatforms: 'all',
    env: { REQUIRE_SIGNED_CANDIDATE: 'true' },
  }), /Missing downloaded candidate artifact: openless-linux-x86_64/);
  mkdirSync(join(incompleteDownload, 'openless-linux-x86_64'));
  rmSync(join(incompleteDownload, 'openless-ios-arm64'), { recursive: true });
  assert.throws(() => publishReleaseAssets({
    tag: candidateTag, repository, artifactsDir: incompleteDownload,
    stageDir: join(sandbox, 'incomplete-stage'), updaterDir, expectedPlatforms: 'all',
    env: { REQUIRE_SIGNED_CANDIDATE: 'true' },
  }), /Missing downloaded candidate artifact: openless-ios-arm64/);
  for (const bad of [
    { requestedRun: '43' }, { markers: [] }, { markers: [{ ...marker, expired: true }] },
    { markers: [taggedMarker], metadata: { ...taggedRun, event: 'workflow_dispatch' } },
    { markers: [taggedMarker], metadata: { ...taggedRun, path: run.path } },
    ...[{ head_sha: 'b'.repeat(40) }, { head_branch: 'topic' }, { head_repository_id: 2 }]
      .map((change) => ({ markers: [{ ...marker, workflow_run: { ...marker.workflow_run, ...change } }] })),
    ...[{ event: 'pull_request' }, { conclusion: 'failure' }, { status: 'in_progress' },
      { head_repository: { id: 2 } }, { path: '.github/workflows/ci.yml' }].map((change) => ({ metadata: { ...run, ...change } })),
    { artifacts: packages.slice(1) }, { artifacts: [...packages, packages[0]] },
    ...[{ expired: true }, { size_in_bytes: 0 }, { digest: '' }]
      .map((change) => ({ artifacts: [{ ...packages[0], ...change }, ...packages.slice(1)] })),
  ]) assert.equal(lookup(bad), null);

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

  // Historical Android updater manifests remain supported with an explicit bundleDir
  // without relying on the removed src-tauri default bundle path.
  const androidManifestRes = writeUpdaterManifest({
    target: 'android',
    arch: 'aarch64',
    bundleDir: stageDir,
    outputDir: updaterDir,
    version: '2.0.3-Beta.6',
    channel: 'beta',
    releaseTag: 'v2.0.3-Beta.6-tauri',
  });
  assert.equal(androidManifestRes.manifestName, 'latest-android-aarch64-beta.json');
  assert.equal(
    androidManifestRes.manifest.url,
    'https://dl.aeoform.com/releases/v2.0.3-Beta.6-tauri/OpenLess_2.0.3-Beta.6_arm64-v8a.apk',
  );
  assert.throws(
    () =>
      writeUpdaterManifest({
        target: 'android',
        arch: 'aarch64',
        version: '2.0.3-Beta.6',
        channel: 'beta',
        releaseTag: 'v2.0.3-Beta.6-tauri',
      }),
    /bundleDir is required/,
  );

  const aliases = stageCompatibilityAliases({ sourceDir: stageDir, outputDir: aliasDir });
  assert.equal(aliases.length, 3);

  const localDigests = new Map();
  const sigIndex = buildSignatureIndex({
    directory: stageDir,
    releaseTag: 'v2.0.3-Beta.6-tauri',
    removeDetachedSigs: true,
    localDigests,
  });
  assert.equal(sigIndex.schema, 1);
  assert.deepEqual(Object.keys(sigIndex.artifacts), [
    'OpenLess_2.0.3-Beta.6_arm64-v8a.apk',
    'OpenLess_2.0.3-Beta.6_x64-setup.exe',
    'OpenLess_aarch64.app.tar.gz',
  ]);

  const sums = writeSha256Sums(stageDir, {
    localDigests,
    retainedRemoteHashes: {
      'OpenLess-Linux-egui-2.0.3-Beta.6-94-x86_64.deb': 'c'.repeat(64),
      'OpenLess_aarch64.app.tar.gz': '0'.repeat(64),
    },
  });
  assert.equal(sums.count, 7, 'SHA256SUMS must cover every staged asset, retained Draft asset, and updater-signatures.json');
  const sumsContent = readFileSync(sums.outPath, 'utf8');
  assert.ok(sumsContent.includes(`${sigIndex.artifacts['OpenLess_aarch64.app.tar.gz'].sha256}  OpenLess_aarch64.app.tar.gz\n`));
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

  assert.equal(
    extractCacheFamily('rust-target-core-tests-Linux-X64-0123456789abcdef-fedcba9876543210'),
    'rust-target-core-tests-Linux-X64-0123456789abcdef',
  );
  assert.equal(
    extractCacheFamily(`node-modules-Linux-x64-node24-${'a'.repeat(64)}`),
    'node-modules-Linux-x64-node24',
  );
  assert.equal(
    extractCacheFamily(`rpm-cache-v1-fast-ci-${'b'.repeat(64)}`),
    'rpm-cache-v1-fast-ci',
  );
  assert.equal(
    extractCacheFamily('v3-rust-linux-cargo-registry-Linux-x64-aabbccdd-11223344'),
    'v3-rust-linux-cargo-registry-Linux-x64',
  );
  assert.equal(
    extractCacheFamily(`cloud-sync-bin-v1-Linux-X64-${'a'.repeat(40)}-${'b'.repeat(16)}`),
    'cloud-sync-bin-v1-Linux-X64',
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

  // Artifact folder organization: cloud downloads and local staging.
  const downloadStage = join(sandbox, 'download-stage');
  mkdirSync(join(downloadStage, 'openless-macos-aarch64'), { recursive: true });
  mkdirSync(join(downloadStage, 'openless-macos-x86_64'), { recursive: true });
  mkdirSync(join(downloadStage, 'openless-windows-x64'), { recursive: true });
  mkdirSync(join(downloadStage, 'openless-linux-x86_64', 'direct-download'), { recursive: true });
  mkdirSync(join(downloadStage, 'openless-ios-arm64'), { recursive: true });
  writeFileSync(join(downloadStage, 'openless-macos-aarch64', 'OpenLess_2.0.5_aarch64.dmg'), 'dmg');
  writeFileSync(join(downloadStage, 'openless-macos-x86_64', 'OpenLess_2.0.5_x64.dmg'), 'dmg');
  writeFileSync(join(downloadStage, 'openless-windows-x64', 'OpenLess_2.0.5_x64-setup.exe'), 'exe');
  writeFileSync(join(downloadStage, 'openless-linux-x86_64', 'OpenLess-Linux-2.0.5-244-x86_64.deb'), 'deb');
  writeFileSync(join(downloadStage, 'openless-linux-x86_64', 'direct-download', 'OpenLess_linux_x86_64.deb'), 'alias');
  writeFileSync(join(downloadStage, 'openless-ios-arm64', 'OpenLess_2.0.5_ios_arm64-deadbeef-unsigned.ipa'), 'ipa');
  const artifactsOut = join(sandbox, 'artifacts');
  const organized = organizeDownloadedArtifacts(downloadStage, artifactsOut, { clean: true });
  assert.deepEqual(organized.platforms, ['ios', 'linux', 'macos', 'windows']);
  for (const [platform, file] of [
    ['macos', 'OpenLess_2.0.5_aarch64.dmg'],
    ['macos', 'OpenLess_2.0.5_x64.dmg'],
    ['windows', 'OpenLess_2.0.5_x64-setup.exe'],
    ['linux', 'OpenLess-Linux-2.0.5-244-x86_64.deb'],
    ['ios', 'OpenLess_2.0.5_ios_arm64-deadbeef-unsigned.ipa'],
  ]) {
    assert.ok(readFileSync(join(artifactsOut, platform, file), 'utf8'));
  }
  // Nested direct-download alias is flattened alongside the package file.
  assert.ok(readFileSync(join(artifactsOut, 'linux', 'OpenLess_linux_x86_64.deb'), 'utf8'));

  const iosStage = join(sandbox, 'ios-stage');
  mkdirSync(iosStage);
  writeFileSync(join(iosStage, 'OpenLess_test.ipa'), 'ipa');
  stageDirectoryIntoPlatform('ios', iosStage, { root: artifactsOut, clean: true });
  assert.equal(readFileSync(join(artifactsOut, 'ios', 'OpenLess_test.ipa'), 'utf8'), 'ipa');

  const copyRoot = join(sandbox, 'artifacts-copy');
  copyIntoArtifactDir('windows', [{ source: join(stageDir, 'OpenLess_2.0.3-Beta.6_x64-setup.exe'), target: 'OpenLess_2.0.3-Beta.6_x64-setup.exe' }], copyRoot);
  assert.equal(readFileSync(join(copyRoot, 'windows', 'OpenLess_2.0.3-Beta.6_x64-setup.exe'), 'utf8'), 'win-nsis');
  assert.ok(platformOutputPaths('macos', { mode: 'release' }).some((p) => p.endsWith('*.dmg')));

  function captureCheckPlan(run) {
    const chunks = [];
    const originalWrite = process.stdout.write;
    try {
      process.stdout.write = (chunk) => {
        chunks.push(String(chunk));
        return true;
      };
      run();
      return chunks.join('');
    } finally {
      process.stdout.write = originalWrite;
    }
  }
  const iosPlan = captureCheckPlan(() => checkIos({ dryRun: true }));
  assert.match(iosPlan, /swift test --package-path apps\/ios\/Packages\/OpenLessShared --no-parallel/);
  assert.match(iosPlan, /cargo test --manifest-path platforms\/ios-host\/Cargo\.toml/);
  assert.match(iosPlan, /cargo test --manifest-path Cargo\.toml/);
  assert.match(iosPlan, /bash scripts\/test-audio\.sh/);
  const voiceRunner = readFileSync(join(REPO_ROOT, 'apps/ios/scripts/test-voice-runtime.sh'), 'utf8');
  assert.match(voiceRunner, /bash "\$root\/scripts\/bootstrap-local-speech\.sh"[\s\S]*swift test --package-path/);

  const linuxPlan = captureCheckPlan(() => checkLinux({ dryRun: true, contractsOnly: true }));
  assert.match(linuxPlan, /cargo test [^\n]*--package openless-desktop-host --package openless-desktop-audio [^\n]*--all-targets/);
} finally {
  rmSync(sandbox, { recursive: true, force: true });
}

console.log('build-release-pipeline.test.mjs passed');

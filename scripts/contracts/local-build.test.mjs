import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readVersionState } from '../cicd/lib/version.mjs';
import { REPO_ROOT } from '../cicd/lib/context.mjs';
import { resolveLocalBuild } from '../cicd/lib/platforms/local.mjs';

// Local developer overrides must not change the defaults exercised here.
const { CARGO_TARGET_DIR, OPENLESS_BUNDLE_ID, OPENLESS_APP_DIR_NAME, ...cliEnv } = process.env;

function captureCli(args, env = cliEnv) {
  return spawnSync(process.execPath, ['scripts/cicd/cli.mjs', ...args], {
    cwd: REPO_ROOT,
    env,
    encoding: 'utf8',
  });
}

for (const [platform, expected] of [
  ['macos', ['apps/desktop/Cargo.toml', 'apps/desktop/target/debug/openless']],
  ['windows', ['apps/desktop/Cargo.toml', 'apps/desktop/target/debug/openless.exe']],
  ['linux', ['apps/desktop/linux/Cargo.toml', 'apps/desktop/linux/target/debug/openless']],
]) {
  const plan = resolveLocalBuild({ platform, env: { HOME: '/tmp/home', PATH: '/usr/bin' } });
  const relWorkspace = plan.workspace.replaceAll('\\', '/').slice(REPO_ROOT.replaceAll('\\', '/').length + 1);
  assert.equal(`${relWorkspace}/Cargo.toml`, expected[0], platform);
  assert.ok(plan.binaryPath.replaceAll('\\', '/').endsWith(expected[1]), platform);
  assert.equal(plan.cargoArgs.includes('--release'), false, `${platform} local default is debug`);
  assert.equal(plan.env.APPLE_CERTIFICATE, undefined);
  assert.equal(plan.env.TAURI_SIGNING_PRIVATE_KEY, undefined);
  assert.equal(
    plan.env.OPENLESS_BUNDLE_ID,
    platform === 'linux' ? 'top.openless.linux.local' : 'com.openless.app.local',
    `${platform} local identity`,
  );
  assert.equal(plan.env.OPENLESS_APP_DIR_NAME, 'OpenLess Local');
  assert.equal(plan.env.MACOSX_DEPLOYMENT_TARGET, platform === 'macos' ? '14.0' : undefined);
}

const customTarget = resolveLocalBuild({
  platform: 'macos',
  env: { HOME: '/tmp/home', PATH: '/usr/bin', CARGO_TARGET_DIR: REPO_ROOT },
});
assert.equal(customTarget.binaryPath.replaceAll('\\', '/'), REPO_ROOT.replaceAll('\\', '/') + '/debug/openless');

const fast = resolveLocalBuild({
  platform: 'macos',
  mode: 'fast',
  env: { HOME: '/tmp/home', PATH: '/usr/bin' },
});
assert.ok(fast.cargoArgs.includes('--release'));
assert.equal(fast.env.CARGO_PROFILE_RELEASE_LTO, 'false');
assert.equal(fast.env.CARGO_PROFILE_RELEASE_CODEGEN_UNITS, '16');

assert.throws(
  () => resolveLocalBuild({ platform: 'macos', env: { OPENLESS_BUNDLE_ID: 'only.one' } }),
  /Set both OPENLESS_BUNDLE_ID and OPENLESS_APP_DIR_NAME/,
);
assert.throws(() => resolveLocalBuild({ platform: 'macos', mode: 'nope' }), /Unsupported local build mode/);

const desktopDryRun = captureCli(['local', 'macos', '--dry-run']);
assert.equal(desktopDryRun.status, 0, desktopDryRun.stderr);
assert.match(desktopDryRun.stdout, /Fast macos build \(debug, no packaging or signing\)/);
assert.match(desktopDryRun.stdout, /cargo build --locked --bin openless$/m);
assert.doesNotMatch(desktopDryRun.stdout, /tauri|bundle|dmg|notices|npm|build-mac\.sh|sign-update/);
assert.match(desktopDryRun.stdout, /Binary: .*apps\/desktop\/target\/debug\/openless$/m);

const runDryRun = captureCli(['local', 'macos', '--run', '--dry-run']);
assert.equal(runDryRun.status, 0, runDryRun.stderr);
assert.match(runDryRun.stdout, /\[local\] Run: .*apps\/desktop\/target\/debug\/openless$/m);

const iosDryRun = captureCli(['local', 'ios', '--dry-run']);
assert.equal(iosDryRun.status, 0, iosDryRun.stderr);
assert.match(iosDryRun.stdout, /Fast iOS Simulator build \(unsigned, no IPA\)/);
assert.match(iosDryRun.stdout, /bash scripts\/build\.sh simulator Debug unsigned/);
assert.doesNotMatch(iosDryRun.stdout, /package-ipa\.py/);

const mixed = captureCli([
  'local',
  'macos',
  '--dry-run',
], { ...cliEnv, OPENLESS_BUNDLE_ID: 'only.one' });
assert.notEqual(mixed.status, 0);
assert.match(mixed.stderr, /Set both OPENLESS_BUNDLE_ID and OPENLESS_APP_DIR_NAME/);

const allLocal = captureCli(['all', '--local', '--dry-run']);
assert.notEqual(allLocal.status, 0);
assert.match(allLocal.stderr, /Local "all" builds are not supported on one host/);

const allCloud = captureCli(['all', '--cloud', '--dry-run']);
assert.equal(allCloud.status, 0, allCloud.stderr);
assert.match(allCloud.stdout, /gh workflow run build\.yml .* -f platform=all -f mode=fast/);

// `./build all` is the simple all-platform artifact folder command.
const allDefault = captureCli(['all', '--dry-run']);
assert.equal(allDefault.status, 0, allDefault.stderr);
assert.match(allDefault.stdout, /gh workflow run build\.yml .* -f platform=all -f mode=fast/);
assert.match(allDefault.stdout, /gh run download <run-id> --repo Open-Less\/openless --dir .*artifacts/);

const artifactsAll = captureCli(['artifacts', '--dry-run']);
assert.equal(artifactsAll.status, 0, artifactsAll.stderr);
assert.match(artifactsAll.stdout, /gh workflow run build\.yml .* -f platform=all -f mode=fast/);
assert.match(artifactsAll.stdout, /gh run download <run-id>/);

// Single-parameter platform tests run checks and build/stage that platform's artifact.
const localEnv = { ...cliEnv, CI: 'false', GITHUB_ACTIONS: 'false' };
for (const [platform, expectation] of [
  ['macos', /build-mac\.sh/],
  ['windows', /build --locked --timings --bin openless/],
  ['linux', /build-linux-packages\.sh/],
  ['ios', /build\.sh device/],
]) {
  const testRun = captureCli(['test', platform, '--dry-run'], localEnv);
  assert.equal(testRun.status, 0, `${platform}: ${testRun.stderr}`);
  assert.match(testRun.stdout, expectation, platform);
  assert.match(testRun.stdout, new RegExp(`\\[artifacts\\] .*artifacts/${platform}`), platform);
  const shorthand = captureCli([`test-${platform}`, '--dry-run'], localEnv);
  assert.equal(shorthand.status, 0, `${platform} shorthand: ${shorthand.stderr}`);
  assert.match(shorthand.stdout, expectation, `${platform} shorthand`);
}

// Contract checks dry-run works without building a web app bundle.
const contractsDryRun = captureCli(['check', 'contracts', '--dry-run'], localEnv);
assert.equal(contractsDryRun.status, 0, contractsDryRun.stderr);
assert.match(contractsDryRun.stdout, /Run \d+ contract test\(s\) under .*scripts\/contracts/);

// Retired frontend and paused mobile entries stay rejected by CLI.
for (const retired of [
  ['check', 'frontend', '--dry-run'],
  ['test', 'frontend', '--dry-run'],
  ['build', 'frontend', '--dry-run'],
  ['build', 'android', '--dry-run'],
  ['build', 'harmony', '--dry-run'],
  ['check', 'android', '--dry-run'],
  ['check', 'harmony', '--dry-run'],
]) {
  const res = captureCli(retired, localEnv);
  assert.notEqual(res.status, 0, `${retired.join(' ')} must fail`);
}

const releaseAllDryRun = captureCli(['release', 'all', '--dry-run']);
assert.equal(releaseAllDryRun.status, 0, releaseAllDryRun.stderr);
const { version, parsed } = readVersionState();
const expectedTag = `v${version.split('+')[0]}-tauri`;
assert.ok(releaseAllDryRun.stdout.includes(`git tag ${expectedTag} <HEAD>`));
const dispatch = releaseAllDryRun.stdout.split('\n').find((line) => line.includes('gh workflow run release.yml '));
assert.ok(dispatch?.includes(`-f tag=${expectedTag} -f platforms=all -f publish_beta=${parsed.isPrerelease}`));
assert.ok(releaseAllDryRun.stdout.includes(`gh release download ${expectedTag}`));
if (parsed.isPrerelease) assert.match(releaseAllDryRun.stdout, /release\.yml seals and publishes Beta/);

const releaseAllDraftDryRun = captureCli(['release', 'all', '--draft', '--dry-run']);
assert.equal(releaseAllDraftDryRun.status, 0, releaseAllDraftDryRun.stderr);
assert.match(releaseAllDraftDryRun.stdout, /-f publish_beta=false/);

const help = captureCli(['--help']);
assert.equal(help.status, 0, help.stderr);
assert.match(help.stdout, /\.\/build local \[platform\]/);
assert.match(help.stdout, /\.\/build local --run/);
assert.match(help.stdout, /check contracts/);
assert.match(help.stdout, /check arch \[--structural-only\]/);


function testCommands(area, ...flags) {
  const result = captureCli(['check', area, ...flags, '--dry-run']);
  assert.equal(result.status, 0, result.stderr);
  return result.stdout.split('\n').filter(line => line.includes('cargo test --locked'));
}
const coreRun = testCommands('core');
for (const name of [
  'openless-core', 'openless-ask-host', 'openless-domain', 'openless-application',
  'openless-build-support', 'openless-adapters-storage', 'openless-host-profiles',
  'openless-asr-supervisor', 'openless-sherpa-engine', 'micyou-dsp', 'micyou-infer',
  'openless-mobile-sync', 'openless-android-host', 'openless-harmony-host',
]) assert.ok(coreRun[0].split(' ').includes(name), name);
assert.match(coreRun[0], /openless-core\/vocabulary-files/);
assert.match(coreRun[0], /openless-ask-host\/attachments/);
for (const name of ['report_dictation_request_sizes', 'stable_capture_spills_only_when_archive_matches_processed_pcm']) {
  assert.ok(coreRun.some(line => line.includes(name) && line.includes('--exact')), name);
}
const capsule = testCommands('capsule', '--shared-only');
assert.ok(capsule.some(line => !line.includes('--features')));
assert.ok(capsule.some(line => line.includes('--features picker')));
assert.ok(testCommands('linux', '--contracts-only').some(line => line.includes('openless-linux-native')));
for (const platform of ['macos', 'windows']) {
  assert.ok(testCommands(platform).some(line => line.includes('openless-ui') && line.includes('desktop_documents')));
}

console.log('local-build.test.mjs passed');

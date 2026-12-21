import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { join } from 'node:path';
import { REPO_ROOT } from '../../../scripts/cicd/lib/context.mjs';
import { resolveLocalBuild } from '../../../scripts/cicd/lib/platforms/local.mjs';

function captureCli(args, env = process.env) {
  const result = spawnSync(process.execPath, ['scripts/cicd/cli.mjs', ...args], {
    cwd: REPO_ROOT,
    env,
    encoding: 'utf8',
  });
  return result;
}

for (const [platform, expected] of [
  ['macos', ['openless-all/desktop/Cargo.toml', 'openless-all/desktop/target/debug/openless']],
  ['windows', ['openless-all/desktop/Cargo.toml', 'openless-all/desktop/target/debug/openless.exe']],
  ['linux', ['openless-all/desktop/linux/Cargo.toml', 'openless-all/desktop/linux/target/debug/openless']],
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
assert.match(desktopDryRun.stdout, /Binary: .*openless-all\/desktop\/target\/debug\/openless$/m);

const runDryRun = captureCli(['local', 'macos', '--run', '--dry-run']);
assert.equal(runDryRun.status, 0, runDryRun.stderr);
assert.match(runDryRun.stdout, /\[local\] Run: .*openless-all\/desktop\/target\/debug\/openless$/m);

const iosDryRun = captureCli(['local', 'ios', '--dry-run']);
assert.equal(iosDryRun.status, 0, iosDryRun.stderr);
assert.match(iosDryRun.stdout, /Fast iOS Simulator build \(unsigned, no IPA\)/);
assert.match(iosDryRun.stdout, /bash scripts\/build\.sh simulator Debug unsigned/);
assert.doesNotMatch(iosDryRun.stdout, /package-ipa\.py/);

const mixed = captureCli([
  'local',
  'macos',
  '--dry-run',
], { ...process.env, OPENLESS_BUNDLE_ID: 'only.one' });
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
const localEnv = { ...process.env, CI: 'false', GITHUB_ACTIONS: 'false' };
for (const [platform, expectation] of [
  ['macos', /build-mac\.sh/],
  ['windows', /build --locked --timings --bin openless/],
  ['linux', /build-linux-packages\.sh/],
  ['ios', /build\.sh device/],
  ['frontend', /frontend-test-runner\.mjs/],
]) {
  const testRun = captureCli(['test', platform, '--dry-run'], localEnv);
  assert.equal(testRun.status, 0, `${platform}: ${testRun.stderr}`);
  assert.match(testRun.stdout, expectation, platform);
  assert.match(testRun.stdout, new RegExp(`\\[artifacts\\] .*artifacts/${platform}`), platform);
  const shorthand = captureCli([`test-${platform}`, '--dry-run'], localEnv);
  assert.equal(shorthand.status, 0, `${platform} shorthand: ${shorthand.stderr}`);
  assert.match(shorthand.stdout, expectation, `${platform} shorthand`);
}

const releaseAllDryRun = captureCli(['release', 'all', '--dry-run']);
assert.equal(releaseAllDryRun.status, 0, releaseAllDryRun.stderr);
assert.match(releaseAllDryRun.stdout, /git tag v2\.0\.5-Beta\.2-tauri <HEAD>/);
assert.match(releaseAllDryRun.stdout, /gh workflow run release\.yml .* -f tag=v2\.0\.5-Beta\.2-tauri -f platforms=all -f publish_beta=true/);
assert.match(releaseAllDryRun.stdout, /gh release download v2\.0\.5-Beta\.2-tauri/);
assert.match(releaseAllDryRun.stdout, /release\.yml seals and publishes Beta/);

const releaseAllDraftDryRun = captureCli(['release', 'all', '--draft', '--dry-run']);
assert.equal(releaseAllDraftDryRun.status, 0, releaseAllDraftDryRun.stderr);
assert.match(releaseAllDraftDryRun.stdout, /-f publish_beta=false/);

const help = captureCli(['--help']);
assert.equal(help.status, 0, help.stderr);
assert.match(help.stdout, /\.\/build local \[platform\]/);
assert.match(help.stdout, /\.\/build local --run/);

console.log('local-build.test.mjs passed');

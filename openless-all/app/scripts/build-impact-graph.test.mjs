import assert from 'node:assert/strict';
import {
  buildRustWorkspaceGraph,
  computeImpact,
  evaluateCfg,
} from '../../../scripts/cicd/lib/impact.mjs';

// 1. cfg() predicate evaluation
assert.equal(evaluateCfg('cfg(target_os = "macos")', 'macos'), true);
assert.equal(evaluateCfg('cfg(target_os = "macos")', 'windows'), false);
assert.equal(
  evaluateCfg('cfg(not(any(target_os = "android", target_os = "ios")))', 'windows'),
  true,
);
assert.equal(
  evaluateCfg('cfg(not(any(target_os = "android", target_os = "ios")))', 'android'),
  false,
);
assert.equal(evaluateCfg('cfg(unix)', 'linux'), true);
assert.equal(evaluateCfg('cfg(unix)', 'windows'), false);
assert.equal(
  evaluateCfg('cfg(not(target_arch = "x86_64"))', 'macos'),
  true,
  'Negated unknown cfg predicate must remain conservative (true, never false)',
);

// 2. Cargo workspace closure verification (pure JS, zero cargo invocation)
const graph = buildRustWorkspaceGraph();
for (const platform of ['macos', 'windows', 'linux', 'android', 'harmony', 'ios']) {
  const deps = graph.closures.get(platform);
  assert.ok(deps.has('openless-core'));
  assert.equal(deps.has('openless-ui'), ['macos', 'windows', 'linux'].includes(platform));
}
assert.ok(graph.closures.get('ios').has('openless-core'));
assert.equal(graph.closures.get('ios').has('openless-ui'), false);
assert.equal(
  graph.closures.get('android').has('openless-capsule'),
  false,
  'Android excludes desktop-only openless-capsule',
);
assert.equal(
  graph.closures.get('android').has('openless-desktop-host'),
  false,
  'Android excludes desktop-only openless-desktop-host',
);
assert.ok(graph.closures.get('macos').has('openless-desktop'));
assert.ok(graph.closures.get('macos').has('openless-desktop-host'));
assert.ok(graph.closures.get('windows').has('openless-desktop'));
assert.ok(graph.closures.get('windows').has('openless-desktop-host'));

// 3. Incremental impact isolation
const docsOnly = computeImpact({
  changedFiles: ['README.md', 'docs/architecture.md', 'Casks/openless.rb'],
});
assert.equal(docsOnly.frontend, false);
assert.equal(docsOnly.macos, false);
assert.equal(docsOnly.windows, false);
assert.equal(docsOnly.android, false);
assert.equal(docsOnly.harmony, false);
assert.equal(docsOnly.ios, false);

const iosOnly = computeImpact({ changedFiles: ['openless-all/ios/App/HomeView.swift'] });
assert.equal(iosOnly.mode, 'incremental');
assert.equal(iosOnly.ios, true, 'iOS-only changes must run the iOS checks');
assert.deepEqual(
  Object.keys(iosOnly).filter((key) => iosOnly[key] === true),
  ['ios'],
  'iOS-only changes must not wake desktop or mobile platform checks',
);
const iosCoreHost = computeImpact({ changedFiles: ['openless-all/ios/CoreHost/src/lib.rs'] });
assert.equal(iosCoreHost.ios, true);
assert.equal(iosCoreHost.macos, false);
const iosExplicit = computeImpact({ platformFilter: 'ios' });
assert.equal(iosExplicit.ios, true);
assert.equal(iosExplicit.macos, false);
assert.equal(iosExplicit.frontend, false);

// Host source inclusion is outside Cargo's dependency graph. Every policy or
// catalog change must rerun all consumers and the cross-host contract fixtures.
for (const file of [
  'openless-all/app/hosts/profiles/mod.rs',
  'openless-all/app/hosts/profiles/ios.rs',
  'openless-all/app/hosts/platform_policy.rs',
  'openless-all/app/hosts/filesystem.rs',
  'openless-all/macos/host/src/newline_policy.rs',
  'openless-all/windows/host/src/keyboard_policy.rs',
  ...['macos/host', 'windows/host', 'linux/host', 'android/rust', 'harmony/rust'].map(
    (host) => `openless-all/${host}/src/platform_profile.rs`,
  ),
  'openless-all/linux/host/src/app_catalog.rs',
  'openless-all/linux/host/src/app_catalog_tests.rs',
]) {
  const impact = computeImpact({ changedFiles: [file] });
  assert.equal(impact.android_emulator, true, `${file} must check Android runtime contracts`);
  for (const platform of ['macos', 'windows', 'linux', 'android', 'harmony', 'ios']) {
    assert.equal(impact[platform], true, `${file} must check ${platform}`);
  }
}

const macosOnly = computeImpact({ changedFiles: ['openless-all/macos/host/src/core_adapters.rs'] });
assert.equal(macosOnly.macos, true);
assert.equal(macosOnly.windows, false);
assert.equal(macosOnly.android, false);
assert.equal(macosOnly.ios, false);
assert.equal(macosOnly.linux, false);
assert.equal(macosOnly.harmony, false);

const windowsOnly = computeImpact({
  changedFiles: ['openless-all/windows/host/src/core_adapters.rs'],
});
assert.equal(windowsOnly.windows, true);
assert.equal(windowsOnly.macos, false);
assert.equal(windowsOnly.android, false);
assert.equal(windowsOnly.ios, false);
assert.equal(windowsOnly.linux, false);
assert.equal(windowsOnly.harmony, false);

const sharedHostChange = computeImpact({
  changedFiles: ['openless-all/app/crates/openless-desktop-host/src/lib.rs'],
});
assert.equal(sharedHostChange.macos, true);
assert.equal(sharedHostChange.windows, true);
assert.equal(sharedHostChange.android, false);
assert.equal(sharedHostChange.ios, false);
assert.equal(sharedHostChange.linux, false);

const androidShellOnly = computeImpact({ changedFiles: ['openless-all/app/src-tauri/Cargo.toml'] });
assert.equal(androidShellOnly.android, true);
assert.equal(androidShellOnly.macos, false);
assert.equal(androidShellOnly.windows, false);
assert.equal(androidShellOnly.ios, false);

const coreChange = computeImpact({
  changedFiles: ['openless-all/app/crates/openless-core/src/api.rs'],
});
assert.equal(coreChange.macos, true);
assert.equal(coreChange.windows, true);
assert.equal(coreChange.android, true);
assert.equal(
  coreChange.android_emulator,
  false,
  'Pure core change skips 1.9GB emulator boot on PRs',
);
assert.equal(coreChange.ios, true);
assert.equal(coreChange.harmony, true);
assert.equal(coreChange.linux, true);
assert.equal(coreChange.capsule, false);

const capsuleChange = computeImpact({
  changedFiles: ['openless-all/app/crates/openless-capsule/src/lib.rs'],
});
assert.equal(capsuleChange.capsule, true);
assert.equal(capsuleChange.macos, true);
assert.equal(capsuleChange.windows, true);
assert.equal(capsuleChange.ios, false);

const nativeCapsuleChange = computeImpact({
  changedFiles: ['openless-all/desktop/ui/src/capsule/panel.rs'],
});
assert.deepEqual(
  Object.keys(nativeCapsuleChange).filter((key) => nativeCapsuleChange[key] === true),
  ['macos', 'windows', 'linux', 'capsule'],
);

// 4. Distinguish a known empty diff from an unavailable base.
const noChange = computeImpact({ baseRef: 'HEAD', compareTrees: true });
assert.equal(noChange.mode, 'incremental');
assert.equal(noChange.macos, false);
assert.equal(noChange.android, false);
assert.equal(noChange.ios, false);

assert.equal(computeImpact({ changedFiles: [], platformFilter: 'all' }).mode, 'full');

for (const platformFilter of ['auto', 'all']) {
  const fullRun = computeImpact({ platformFilter });
  assert.equal(fullRun.mode, 'full');
  assert.equal(fullRun.macos, true);
  assert.equal(fullRun.windows, true);
  assert.equal(fullRun.android, true);
  assert.equal(fullRun.android_emulator, true);
  assert.equal(fullRun.ios, true);
  assert.equal(fullRun.harmony, true);
  assert.equal(fullRun.linux, true);
}

const linuxClipboardRun = computeImpact({ platformFilter: 'linux-x11' });
assert.equal(linuxClipboardRun.mode, 'explicit');
assert.deepEqual(
  Object.keys(linuxClipboardRun).filter((key) => linuxClipboardRun[key] === true),
  ['linux'],
);

console.log('build-impact-graph.test.mjs passed');

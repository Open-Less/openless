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
assert.ok(graph.closures.get('macos').has('openless-core'));
assert.ok(graph.closures.get('windows').has('openless-core'));
assert.ok(graph.closures.get('android').has('openless-core'));
assert.ok(graph.closures.get('linux').has('openless-core'));
assert.ok(graph.closures.get('harmony').has('openless-core'));
assert.equal(graph.closures.has('ios'), false);
assert.equal(
  graph.closures.get('android').has('openless-capsule'),
  false,
  'Android excludes desktop-only openless-capsule via cfg(not(any(android, ios)))',
);
assert.equal(
  graph.closures.get('android').has('openless-tauri-shared'),
  false,
  'Android excludes desktop-only openless-tauri-shared',
);
assert.ok(graph.closures.get('macos').has('openless-macos'));
assert.ok(graph.closures.get('macos').has('openless-tauri-shared'));
assert.ok(graph.closures.get('windows').has('openless-windows'));
assert.ok(graph.closures.get('windows').has('openless-tauri-shared'));

// 3. Incremental impact isolation
const docsOnly = computeImpact({ changedFiles: ['README.md', 'docs/architecture.md', 'Casks/openless.rb'] });
assert.equal(docsOnly.frontend, false);
assert.equal(docsOnly.macos, false);
assert.equal(docsOnly.windows, false);
assert.equal(docsOnly.android, false);
assert.equal(docsOnly.harmony, false);

const iosOnly = computeImpact({ changedFiles: ['openless-all/ios/App/HomeView.swift'] });
assert.equal(iosOnly.mode, 'incremental');
assert.equal(Object.hasOwn(iosOnly, 'ios'), false);
assert.equal(Object.values(iosOnly).includes(true), false, 'iOS-only changes skip every platform check');

// Host source inclusion is outside Cargo's dependency graph. Every policy or
// catalog change must rerun all consumers and the cross-host contract fixtures.
for (const file of [
  'openless-all/app/hosts/profiles/mod.rs',
  'openless-all/app/hosts/profiles/ios.rs',
  'openless-all/app/hosts/platform_policy.rs',
  'openless-all/app/hosts/filesystem.rs',
  'openless-all/macos/src-tauri/src/newline_policy.rs',
  'openless-all/windows/src-tauri/src/keyboard_policy.rs',
  ...['macos/src-tauri', 'windows/src-tauri', 'linux/host', 'android/rust', 'harmony/rust']
    .map(host => `openless-all/${host}/src/platform_profile.rs`),
  'openless-all/linux/host/src/app_catalog.rs',
  'openless-all/linux/host/src/app_catalog_tests.rs',
]) {
  const impact = computeImpact({ changedFiles: [file] });
  assert.equal(impact.android_emulator, true, `${file} must check Android runtime contracts`);
  for (const platform of ['macos', 'windows', 'linux', 'android', 'harmony']) {
    assert.equal(impact[platform], true, `${file} must check ${platform}`);
  }
}

const macosOnly = computeImpact({ changedFiles: ['openless-all/macos/src-tauri/src/lib.rs'] });
assert.equal(macosOnly.macos, true);
assert.equal(macosOnly.windows, false);
assert.equal(macosOnly.android, false);
assert.equal(Object.hasOwn(macosOnly, 'ios'), false);
assert.equal(macosOnly.linux, false);
assert.equal(macosOnly.harmony, false);

const windowsOnly = computeImpact({ changedFiles: ['openless-all/windows/src-tauri/src/core_adapters.rs'] });
assert.equal(windowsOnly.windows, true);
assert.equal(windowsOnly.macos, false);
assert.equal(windowsOnly.android, false);
assert.equal(Object.hasOwn(windowsOnly, 'ios'), false);
assert.equal(windowsOnly.linux, false);
assert.equal(windowsOnly.harmony, false);

const tauriSharedChange = computeImpact({
  changedFiles: ['openless-all/app/crates/openless-tauri-shared/src/lib.rs'],
});
assert.equal(tauriSharedChange.macos, true);
assert.equal(tauriSharedChange.windows, true);
assert.equal(tauriSharedChange.android, false);
assert.equal(Object.hasOwn(tauriSharedChange, 'ios'), false);
assert.equal(tauriSharedChange.linux, false);

const androidShellOnly = computeImpact({ changedFiles: ['openless-all/android/rust/Cargo.toml'] });
assert.equal(androidShellOnly.android, true);
assert.equal(androidShellOnly.macos, false);
assert.equal(androidShellOnly.windows, false);
assert.equal(Object.hasOwn(androidShellOnly, 'ios'), false);

const coreChange = computeImpact({ changedFiles: ['openless-all/app/crates/openless-core/src/api/mod.rs'] });
assert.equal(coreChange.macos, true);
assert.equal(coreChange.windows, true);
assert.equal(coreChange.android, true);
assert.equal(coreChange.android_emulator, false, 'Pure core change skips 1.9GB emulator boot on PRs');
assert.equal(Object.hasOwn(coreChange, 'ios'), false);
assert.equal(coreChange.harmony, true);
assert.equal(coreChange.linux, true);
assert.equal(coreChange.capsule, false);

const capsuleChange = computeImpact({ changedFiles: ['openless-all/app/crates/openless-capsule/src/lib.rs'] });
assert.equal(capsuleChange.capsule, true);
assert.equal(capsuleChange.macos, true);
assert.equal(capsuleChange.windows, true);

const nativeCapsuleShared = computeImpact({
  changedFiles: ['openless-all/app/crates/openless-native-capsule/src/main.rs'],
});
assert.equal(nativeCapsuleShared.capsule, true);
assert.equal(nativeCapsuleShared.macos, true);
assert.equal(nativeCapsuleShared.windows, true);

const nativeCapsuleMacOnly = computeImpact({
  changedFiles: ['openless-all/app/crates/openless-native-capsule/src/platform/macos.rs'],
});
assert.equal(nativeCapsuleMacOnly.capsule, true);
assert.equal(nativeCapsuleMacOnly.macos, true);
assert.equal(nativeCapsuleMacOnly.windows, false);

// 4. Distinguish a known empty diff from an unavailable base.
const noChange = computeImpact({ baseRef: 'HEAD', compareTrees: true });
assert.equal(noChange.mode, 'incremental');
assert.equal(noChange.macos, false);
assert.equal(noChange.android, false);

assert.equal(computeImpact({ changedFiles: [], platformFilter: 'all' }).mode, 'full');

for (const platformFilter of ['auto', 'all']) {
  const fullRun = computeImpact({ platformFilter });
  assert.equal(fullRun.mode, 'full');
  assert.equal(fullRun.macos, true);
  assert.equal(fullRun.windows, true);
  assert.equal(fullRun.android, true);
  assert.equal(fullRun.android_emulator, true);
  assert.equal(Object.hasOwn(fullRun, 'ios'), false);
  assert.equal(fullRun.harmony, true);
  assert.equal(fullRun.linux, true);
}

const linuxClipboardRun = computeImpact({ platformFilter: 'linux-x11' });
assert.equal(linuxClipboardRun.mode, 'explicit');
assert.deepEqual(Object.keys(linuxClipboardRun).filter((key) => linuxClipboardRun[key] === true), ['linux']);

console.log('build-impact-graph.test.mjs passed');

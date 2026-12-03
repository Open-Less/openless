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
assert.ok(graph.closures.get('ios').has('openless-core'));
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
assert.equal(docsOnly.ios, false);
assert.equal(docsOnly.harmony, false);

const iosOnly = computeImpact({ changedFiles: ['openless-all/ios/App/HomeView.swift'] });
assert.equal(iosOnly.ios, true);
assert.equal(iosOnly.macos, false);
assert.equal(iosOnly.windows, false);
assert.equal(iosOnly.android, false);
assert.equal(iosOnly.frontend, false);

const macosOnly = computeImpact({ changedFiles: ['openless-all/macos/src-tauri/src/lib.rs'] });
assert.equal(macosOnly.macos, true);
assert.equal(macosOnly.windows, false);
assert.equal(macosOnly.android, false);
assert.equal(macosOnly.ios, false);
assert.equal(macosOnly.linux, false);
assert.equal(macosOnly.harmony, false);

const windowsOnly = computeImpact({ changedFiles: ['openless-all/windows/src-tauri/src/core_adapters.rs'] });
assert.equal(windowsOnly.windows, true);
assert.equal(windowsOnly.macos, false);
assert.equal(windowsOnly.android, false);
assert.equal(windowsOnly.ios, false);
assert.equal(windowsOnly.linux, false);
assert.equal(windowsOnly.harmony, false);

const tauriSharedChange = computeImpact({
  changedFiles: ['openless-all/app/crates/openless-tauri-shared/src/lib.rs'],
});
assert.equal(tauriSharedChange.macos, true);
assert.equal(tauriSharedChange.windows, true);
assert.equal(tauriSharedChange.android, false);
assert.equal(tauriSharedChange.ios, false);
assert.equal(tauriSharedChange.linux, false);

const androidShellOnly = computeImpact({ changedFiles: ['openless-all/app/src-tauri/Cargo.toml'] });
assert.equal(androidShellOnly.android, true);
assert.equal(androidShellOnly.macos, false);
assert.equal(androidShellOnly.windows, false);
assert.equal(androidShellOnly.ios, false);

const coreChange = computeImpact({ changedFiles: ['openless-all/app/crates/openless-core/src/api.rs'] });
assert.equal(coreChange.macos, true);
assert.equal(coreChange.windows, true);
assert.equal(coreChange.android, true);
assert.equal(coreChange.android_emulator, false, 'Pure core change skips 1.9GB emulator boot on PRs');
assert.equal(coreChange.ios, true);
assert.equal(coreChange.harmony, true);
assert.equal(coreChange.linux, true);
assert.equal(coreChange.capsule, false);

const capsuleChange = computeImpact({ changedFiles: ['openless-all/app/crates/openless-capsule/src/lib.rs'] });
assert.equal(capsuleChange.capsule, true);
assert.equal(capsuleChange.macos, true);
assert.equal(capsuleChange.windows, true);
assert.equal(capsuleChange.ios, false);

const nativeCapsuleChange = computeImpact({
  changedFiles: ['openless-all/macos/native-capsule/src/main.rs'],
});
assert.equal(nativeCapsuleChange.capsule, true);
assert.equal(nativeCapsuleChange.macos, true);
assert.equal(nativeCapsuleChange.windows, false);

// 4. Fail-open when baseRef is empty (push to main/beta) or unknown file
const fullRun = computeImpact({ baseRef: '' });
assert.equal(fullRun.mode, 'full');
assert.equal(fullRun.macos, true);
assert.equal(fullRun.windows, true);
assert.equal(fullRun.android, true);
assert.equal(fullRun.android_emulator, true);
assert.equal(fullRun.ios, true);
assert.equal(fullRun.harmony, true);
assert.equal(fullRun.linux, true);

const linuxClipboardRun = computeImpact({ platformFilter: 'linux-x11' });
assert.equal(linuxClipboardRun.mode, 'explicit');
assert.deepEqual(Object.keys(linuxClipboardRun).filter((key) => linuxClipboardRun[key] === true), ['linux']);

console.log('build-impact-graph.test.mjs passed');

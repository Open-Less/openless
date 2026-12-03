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

// 4. Distinguish a known empty diff from an unavailable base.
const noChange = computeImpact({ baseRef: 'HEAD', compareTrees: true });
assert.equal(noChange.mode, 'incremental');
assert.equal(noChange.macos, false);
assert.equal(noChange.android, false);
assert.equal(noChange.ios, false);

assert.equal(computeImpact({ changedFiles: [], platformFilter: 'all' }).mode, 'full');

const fullRun = computeImpact({ baseRef: '' });
assert.equal(fullRun.mode, 'full');
assert.equal(fullRun.macos, true);
assert.equal(fullRun.windows, true);
assert.equal(fullRun.android, true);
assert.equal(fullRun.android_emulator, true);
assert.equal(fullRun.ios, true);
assert.equal(fullRun.harmony, true);
assert.equal(fullRun.linux, true);

console.log('build-impact-graph.test.mjs passed');

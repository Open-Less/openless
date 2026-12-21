import assert from 'node:assert/strict';
import { join } from 'node:path';
import { REPO_ROOT, commandExists } from '../cicd/lib/context.mjs';
import {
  buildRustWorkspaceGraph,
  computeImpact,
  evaluateCfg,
  graphFromCargoMetadata,
} from '../cicd/lib/impact.mjs';

// 1. cfg() predicate & target triple evaluation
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
assert.equal(evaluateCfg('aarch64-apple-darwin', 'macos'), true);
assert.equal(evaluateCfg('aarch64-apple-darwin', 'linux'), false);
assert.equal(evaluateCfg('x86_64-pc-windows-msvc', 'windows'), true);
assert.equal(evaluateCfg('x86_64-unknown-linux-gnu', 'linux'), true);
assert.equal(
  evaluateCfg('cfg(not(target_arch = "x86_64"))', 'macos'),
  true,
  'Negated unknown cfg predicate must remain conservative (true, never false)',
);

// 2. Pure cargo metadata graph construction (including target-conditional & excluded vendor path deps)
const pkg = (name, relDir, deps = []) => ({
  name,
  manifest_path: join(REPO_ROOT, relDir, 'Cargo.toml'),
  dependencies: deps.map(([depName, depDir, target = null, kind = null]) => ({
    name: depName,
    path: join(REPO_ROOT, depDir),
    target,
    kind,
  })),
});

const syntheticMetadata = {
  packages: [
    pkg('openless-core', 'openless-all/app/crates/openless-core', [
      ['micyou-dsp', 'openless-all/app/crates/micyou-dsp'],
    ]),
    pkg('micyou-dsp', 'openless-all/app/crates/micyou-dsp'),
    pkg('openless-capsule', 'openless-all/app/crates/openless-capsule', [
      ['openless-core', 'openless-all/app/crates/openless-core'],
    ]),
    pkg('openless-ask-host', 'openless-all/app/crates/openless-ask-host', [
      ['openless-core', 'openless-all/app/crates/openless-core'],
    ]),
    pkg('openless-desktop-host', 'openless-all/app/crates/openless-desktop-host', [
      ['openless-core', 'openless-all/app/crates/openless-core'],
      ['openless-capsule', 'openless-all/app/crates/openless-capsule'],
      ['cpal', 'vendor/cpal'],
      ['openless-ask-host', 'openless-all/app/crates/openless-ask-host', null, 'dev'],
    ]),
    pkg('openless-remote-tls', 'crates/remote-tls'),
    pkg('openless-sherpa-engine', 'crates/sherpa-engine', [
      ['openless-core', 'openless-all/app/crates/openless-core'],
    ]),
    pkg('openless-ui', 'openless-all/desktop/ui', [
      ['openless-core', 'openless-all/app/crates/openless-core'],
      ['openless-capsule', 'openless-all/app/crates/openless-capsule'],
    ]),
    pkg('openless-desktop', 'openless-all/desktop', [
      ['openless-core', 'openless-all/app/crates/openless-core'],
      ['openless-ui', 'openless-all/desktop/ui'],
      ['openless-desktop-host', 'openless-all/app/crates/openless-desktop-host'],
      ['openless-remote-tls', 'crates/remote-tls'],
      ['openless-sherpa-engine', 'crates/sherpa-engine'],
      ['cpal', 'vendor/cpal'],
      ['mac-only-helper', 'crates/mac-only-helper', 'cfg(target_os = "macos")'],
    ]),
    pkg('mac-only-helper', 'crates/mac-only-helper'),
    pkg('openless-linux-desktop', 'openless-all/desktop/linux', [
      ['openless-core', 'openless-all/app/crates/openless-core'],
      ['openless-ui', 'openless-all/desktop/ui'],
      ['openless-linux-host', 'openless-all/linux/host'],
      ['openless-linux-runtime', 'openless-all/linux/runtime'],
      ['cpal', 'vendor/cpal'],
    ]),
    pkg('openless-linux-host', 'openless-all/linux/host', [
      ['openless-core', 'openless-all/app/crates/openless-core'],
      ['cpal', 'vendor/cpal', 'cfg(target_os = "linux")'],
      ['openless-remote-tls', 'crates/remote-tls', 'cfg(target_os = "linux")'],
      ['openless-sherpa-engine', 'crates/sherpa-engine', 'cfg(target_os = "linux")'],
    ]),
    pkg('openless-linux-runtime', 'openless-all/linux/runtime', [
      ['openless-core', 'openless-all/app/crates/openless-core'],
      ['openless-linux-host', 'openless-all/linux/host'],
      ['openless-ask-host', 'openless-all/app/crates/openless-ask-host'],
    ]),
    pkg('openless-ios-host', 'openless-all/ios/CoreHost', [
      ['openless-core', 'openless-all/app/crates/openless-core'],
    ]),
    pkg('openless-android-host', 'openless-all/android/rust', [
      ['openless-core', 'openless-all/app/crates/openless-core'],
    ]),
    pkg('openless-harmony-host', 'openless-all/harmony/rust', [
      ['openless-core', 'openless-all/app/crates/openless-core'],
    ]),
  ],
};

const syntheticGraph = graphFromCargoMetadata(syntheticMetadata, REPO_ROOT);
assert.equal(syntheticGraph.available, true);
assert.equal(syntheticGraph.closures.get('macos').has('mac-only-helper'), true);
assert.equal(syntheticGraph.closures.get('windows').has('mac-only-helper'), false);
assert.equal(syntheticGraph.closures.get('linux').has('cpal'), true);
assert.equal(syntheticGraph.closures.get('ios').has('cpal'), false);
assert.equal(syntheticGraph.closures.get('macos').has('openless-remote-tls'), true);
assert.equal(syntheticGraph.closures.get('linux').has('openless-remote-tls'), true);
assert.equal(syntheticGraph.closures.get('ios').has('openless-remote-tls'), false);

// Caller-supplied cache avoids repeated cargo metadata spawns.
let cargoCalls = 0;
const graphCache = new Map();
const fakeRun = () => {
  cargoCalls += 1;
  return { status: 0, stdout: JSON.stringify(syntheticMetadata), stderr: '' };
};
const cached1 = buildRustWorkspaceGraph(REPO_ROOT, { cache: graphCache, run: fakeRun });
const cached2 = buildRustWorkspaceGraph(REPO_ROOT, { cache: graphCache, run: fakeRun });
assert.equal(cargoCalls, 1, 'caller cache must reuse computed workspace graph');
assert.equal(cached1, cached2);

// 3. Live cargo metadata verification against the repository root Cargo.toml (when cargo is available)
let activeGraph = syntheticGraph;
if (commandExists('cargo')) {
  const liveGraph = buildRustWorkspaceGraph(REPO_ROOT, { quiet: true });
  if (liveGraph.available) {
    activeGraph = liveGraph;
    for (const platform of ['macos', 'windows', 'linux', 'android', 'harmony', 'ios']) {
      const deps = liveGraph.closures.get(platform);
      assert.ok(deps.has('openless-core'), `${platform} must depend on openless-core`);
      assert.equal(deps.has('openless-ui'), ['macos', 'windows', 'linux'].includes(platform), platform);
    }
    assert.equal(liveGraph.closures.get('ios').has('openless-ui'), false);
    assert.equal(liveGraph.closures.get('android').has('openless-capsule'), false);
    assert.equal(liveGraph.closures.get('android').has('openless-desktop-host'), false);
    assert.ok(liveGraph.closures.get('macos').has('openless-desktop'));
    assert.ok(liveGraph.closures.get('macos').has('openless-desktop-host'));
    assert.ok(liveGraph.closures.get('macos').has('openless-remote-tls'));
    assert.ok(liveGraph.closures.get('macos').has('openless-sherpa-engine'));
    assert.ok(liveGraph.closures.get('windows').has('openless-desktop'));
    assert.ok(liveGraph.closures.get('windows').has('openless-desktop-host'));
    assert.ok(liveGraph.closures.get('linux').has('openless-remote-tls'));
    assert.ok(liveGraph.closures.get('linux').has('openless-sherpa-engine'));
    assert.ok(liveGraph.closures.get('linux').has('cpal'));
    assert.equal(liveGraph.closures.get('ios').has('cpal'), false);
  } else {
    console.log(`[impact-test] live cargo metadata unavailable (${liveGraph.reason.split('\n')[0]}); verified synthetic metadata + fallback`);
  }
} else {
  console.log('[impact-test] cargo not on PATH; verified synthetic metadata + lazy docs + conservative fallback');
}

// 4. Lazy loading without Rust (docs-only must NEVER invoke cargo metadata)
let unexpectedCargoCall = false;
const failIfCargoInvoked = () => {
  unexpectedCargoCall = true;
  throw new Error('cargo metadata must not be called for docs-only changes');
};
const docsOnly = computeImpact({
  changedFiles: ['README.md', 'docs/architecture.md', 'Casks/openless.rb'],
  env: { PATH: '' },
  run: failIfCargoInvoked,
});
assert.equal(unexpectedCargoCall, false);
assert.equal(docsOnly.contracts, false);
assert.equal(docsOnly.arch, false);
assert.equal(docsOnly.macos, false);
assert.equal(docsOnly.windows, false);
assert.equal(docsOnly.android, false);
assert.equal(docsOnly.harmony, false);
assert.equal(docsOnly.ios, false);

// 5. Conservative fallback when Rust is not installed and a shared Rust crate changes
const noCargoFallback = computeImpact({
  changedFiles: ['crates/remote-tls/src/lib.rs'],
  cargo: 'openless-nonexistent-cargo-binary',
  env: { PATH: '' },
  quiet: true,
});
assert.equal(noCargoFallback.mode, 'incremental');
for (const area of ['contracts', 'arch', 'macos', 'windows', 'linux', 'ios', 'capsule']) {
  assert.equal(noCargoFallback[area], true, `conservative fallback must enable ${area}`);
}

// 6. Incremental impact isolation (using active workspace graph)
const iosOnly = computeImpact({
  changedFiles: ['openless-all/ios/App/HomeView.swift'],
  env: { PATH: '' },
  run: failIfCargoInvoked,
});
assert.equal(iosOnly.mode, 'incremental');
assert.deepEqual(
  Object.keys(iosOnly).filter((key) => iosOnly[key] === true),
  ['ios'],
  'iOS-only Swift changes must not invoke cargo or wake desktop/mobile checks',
);

const iosCoreHost = computeImpact({
  changedFiles: ['openless-all/ios/CoreHost/src/lib.rs'],
  graph: activeGraph,
});
assert.equal(iosCoreHost.ios, true);
assert.equal(iosCoreHost.arch, true);
assert.equal(iosCoreHost.macos, false);

const iosExplicit = computeImpact({ platformFilter: 'ios' });
assert.equal(iosExplicit.ios, true);
assert.equal(iosExplicit.macos, false);
assert.equal(iosExplicit.contracts, false);

// Host source inclusion is outside Cargo's dependency graph. Every policy or
// catalog change must rerun all consumers and cross-host contract fixtures.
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
  const impact = computeImpact({ changedFiles: [file], graph: activeGraph });
  assert.equal(impact.android_emulator, true, `${file} must check Android runtime contracts`);
  for (const platform of ['contracts', 'arch', 'macos', 'windows', 'linux', 'android', 'harmony', 'ios']) {
    assert.equal(impact[platform], true, `${file} must check ${platform}`);
  }
}

const macosOnly = computeImpact({
  changedFiles: ['openless-all/macos/host/src/core_adapters.rs'],
  graph: activeGraph,
});
assert.equal(macosOnly.macos, true);
assert.equal(macosOnly.arch, true);
assert.equal(macosOnly.windows, false);
assert.equal(macosOnly.android, false);
assert.equal(macosOnly.ios, false);
assert.equal(macosOnly.linux, false);
assert.equal(macosOnly.harmony, false);

const windowsOnly = computeImpact({
  changedFiles: ['openless-all/windows/host/src/core_adapters.rs'],
  graph: activeGraph,
});
assert.equal(windowsOnly.windows, true);
assert.equal(windowsOnly.arch, true);
assert.equal(windowsOnly.macos, false);
assert.equal(windowsOnly.android, false);
assert.equal(windowsOnly.ios, false);
assert.equal(windowsOnly.linux, false);
assert.equal(windowsOnly.harmony, false);

const sharedHostChange = computeImpact({
  changedFiles: ['openless-all/app/crates/openless-desktop-host/src/lib.rs'],
  graph: activeGraph,
});
assert.equal(sharedHostChange.macos, true);
assert.equal(sharedHostChange.windows, true);
assert.equal(sharedHostChange.arch, true);
assert.equal(sharedHostChange.android, false);
assert.equal(sharedHostChange.ios, false);
assert.equal(sharedHostChange.linux, false);

const remoteTlsChange = computeImpact({
  changedFiles: ['crates/remote-tls/src/lib.rs'],
  graph: activeGraph,
});
assert.equal(remoteTlsChange.macos, true);
assert.equal(remoteTlsChange.windows, true);
assert.equal(remoteTlsChange.linux, true);
assert.equal(remoteTlsChange.arch, true);
assert.equal(remoteTlsChange.ios, false);

const sherpaNativeChange = computeImpact({
  changedFiles: ['crates/sherpa-engine/src/native.rs'],
  graph: activeGraph,
});
assert.equal(sherpaNativeChange.macos, true);
assert.equal(sherpaNativeChange.windows, true);
assert.equal(sherpaNativeChange.linux, true);
assert.equal(sherpaNativeChange.arch, true);
assert.equal(sherpaNativeChange.contracts, true);
assert.equal(sherpaNativeChange.ios, false);

const cpalChange = computeImpact({
  changedFiles: ['vendor/cpal/src/lib.rs'],
  graph: syntheticGraph,
});
assert.equal(cpalChange.macos, true);
assert.equal(cpalChange.windows, true);
assert.equal(cpalChange.linux, true);
assert.equal(cpalChange.arch, true);
assert.equal(cpalChange.ios, false);

const gpuiChange = computeImpact({
  changedFiles: ['vendor/gpui/src/lib.rs'],
  graph: activeGraph,
});
assert.equal(gpuiChange.macos, true);
assert.equal(gpuiChange.windows, true);
assert.equal(gpuiChange.linux, true);
assert.equal(gpuiChange.arch, true);
assert.equal(gpuiChange.ios, false);

const coreChange = computeImpact({
  changedFiles: ['openless-all/app/crates/openless-core/src/api.rs'],
  graph: activeGraph,
});
assert.equal(coreChange.macos, true);
assert.equal(coreChange.windows, true);
assert.equal(coreChange.android, true);
assert.equal(
  coreChange.android_emulator,
  false,
  'Pure core change skips emulator boot on PRs',
);
assert.equal(coreChange.ios, true);
assert.equal(coreChange.harmony, true);
assert.equal(coreChange.linux, true);
assert.equal(coreChange.arch, true);
assert.equal(coreChange.capsule, false);

const capsuleChange = computeImpact({
  changedFiles: ['openless-all/app/crates/openless-capsule/src/lib.rs'],
  graph: activeGraph,
});
assert.equal(capsuleChange.capsule, true);
assert.equal(capsuleChange.macos, true);
assert.equal(capsuleChange.windows, true);
assert.equal(capsuleChange.arch, true);
assert.equal(capsuleChange.ios, false);

const nativeCapsuleChange = computeImpact({
  changedFiles: ['openless-all/desktop/ui/src/capsule/panel.rs'],
  graph: activeGraph,
});
assert.deepEqual(
  Object.keys(nativeCapsuleChange).filter((key) => nativeCapsuleChange[key] === true).sort(),
  ['arch', 'capsule', 'linux', 'macos', 'windows'],
);

const contractsOnly = computeImpact({
  changedFiles: ['scripts/contracts/remote-input-audio-queue.test.mjs'],
  env: { PATH: '' },
  run: failIfCargoInvoked,
});
assert.deepEqual(
  Object.keys(contractsOnly).filter((key) => contractsOnly[key] === true),
  ['contracts'],
);

const harmonyEts = computeImpact({
  changedFiles: ['openless-all/harmony/entry/src/main/ets/HarmonyApi.ets'],
  pausedPlatforms: new Set(['android', 'harmony']),
  env: { PATH: '' },
  run: failIfCargoInvoked,
});
assert.deepEqual(
  Object.keys(harmonyEts).filter((key) => harmonyEts[key] === true),
  ['contracts'],
);

for (const mobileRimeFile of [
  'platforms/mobile-ime/CMakeLists.txt',
  'scripts/mobile/build-mobile-rime.py',
]) {
  const rimeImpact = computeImpact({
    changedFiles: [mobileRimeFile],
    pausedPlatforms: new Set(['android', 'harmony']),
    env: { PATH: '' },
    run: failIfCargoInvoked,
  });
  assert.deepEqual(
    Object.keys(rimeImpact).filter((key) => rimeImpact[key] === true),
    [],
    `${mobileRimeFile} must stay isolated to paused mobile platforms`,
  );
}

for (const input of ['vendor/cpal/README.md', 'vendor/cpal/LICENSE', 'vendor/sources.lock.json',
  'vendor/rime-stroke/stroke.dict.yaml', 'vendor/sherpa-onnx-sys/build.rs']) {
  const result = computeImpact({ changedFiles: [input], graph: syntheticGraph });
  assert.equal(result.arch, true, input);
  assert.equal(result.ios, false, input);
}

// 7. Distinguish a known empty diff from an unavailable base.
const noChange = computeImpact({ baseRef: 'HEAD', compareTrees: true });
assert.equal(noChange.mode, 'incremental');
assert.equal(noChange.macos, false);
assert.equal(noChange.android, false);
assert.equal(noChange.ios, false);

assert.equal(computeImpact({ changedFiles: [], platformFilter: 'all' }).mode, 'full');

for (const platformFilter of ['auto', 'all']) {
  const fullRun = computeImpact({ platformFilter });
  assert.equal(fullRun.mode, 'full');
  assert.equal(fullRun.contracts, true);
  assert.equal(fullRun.arch, true);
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

const archExplicit = computeImpact({ platformFilter: 'arch' });
assert.deepEqual(
  Object.keys(archExplicit).filter((key) => archExplicit[key] === true),
  ['arch'],
);

const contractsExplicit = computeImpact({ platformFilter: 'contracts' });
assert.deepEqual(
  Object.keys(contractsExplicit).filter((key) => contractsExplicit[key] === true),
  ['contracts'],
);

console.log('build-impact-graph.test.mjs passed');

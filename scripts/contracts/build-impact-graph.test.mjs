import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, relative } from 'node:path';
import { REPO_ROOT, commandExists } from '../cicd/lib/context.mjs';
import {
  buildRustWorkspaceGraph,
  computeImpact,
  evaluateCfg,
  graphFromCargoMetadata,
  resolveChangedFiles,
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
    pkg('openless-core', 'crates/core', [
      ['micyou-dsp', 'crates/micyou-dsp'],
    ]),
    pkg('micyou-dsp', 'crates/micyou-dsp'),
    pkg('openless-capsule', 'crates/capsule-core', [
      ['openless-core', 'crates/core'],
    ]),
    pkg('openless-ask-host', 'crates/ask-host', [
      ['openless-core', 'crates/core'],
    ]),
    pkg('openless-desktop-host', 'crates/adapters-desktop', [
      ['openless-core', 'crates/core'],
      ['openless-remote-tls', 'crates/remote-tls'],
      ['openless-capsule', 'crates/capsule-core'],
      ['cpal', 'vendor/cpal'],
      ['openless-ask-host', 'crates/ask-host', null, 'dev'],
    ]),
    pkg('openless-remote-tls', 'crates/remote-tls'),
    pkg('openless-sherpa-engine', 'crates/sherpa-engine', [
      ['openless-core', 'crates/core'],
    ]),
    pkg('openless-ui', 'crates/desktop-ui', [
      ['openless-core', 'crates/core'],
      ['openless-capsule', 'crates/capsule-core'],
    ]),
    pkg('openless-desktop', 'apps/desktop', [
      ['openless-core', 'crates/core'],
      ['openless-ui', 'crates/desktop-ui'],
      ['openless-desktop-host', 'crates/adapters-desktop'],
      ['openless-remote-tls', 'crates/remote-tls'],
      ['openless-sherpa-engine', 'crates/sherpa-engine'],
      ['cpal', 'vendor/cpal'],
      ['mac-only-helper', 'crates/mac-only-helper', 'cfg(target_os = "macos")'],
    ]),
    pkg('mac-only-helper', 'crates/mac-only-helper'),
    pkg('openless-linux-desktop', 'apps/desktop/linux', [
      ['openless-core', 'crates/core'],
      ['openless-ui', 'crates/desktop-ui'],
      ['openless-linux-host', 'platforms/linux/host'],
      ['openless-linux-runtime', 'platforms/linux/runtime'],
      ['cpal', 'vendor/cpal'],
    ]),
    pkg('openless-linux-host', 'platforms/linux/host', [
      ['openless-desktop-host', 'crates/adapters-desktop'],
      ['openless-core', 'crates/core'],
      ['cpal', 'vendor/cpal', 'cfg(target_os = "linux")'],
      ['openless-sherpa-engine', 'crates/sherpa-engine', 'cfg(target_os = "linux")'],
    ]),
    pkg('openless-linux-runtime', 'platforms/linux/runtime', [
      ['openless-core', 'crates/core'],
      ['openless-linux-host', 'platforms/linux/host'],
      ['openless-ask-host', 'crates/ask-host'],
    ]),
    pkg('openless-ios-host', 'platforms/ios-host', [
      ['openless-core', 'crates/core'],
    ]),
    pkg('openless-mobile-sync', 'platforms/mobile-sync', [
      ['openless-core', 'crates/core'],
    ]),
    pkg('openless-android-host', 'platforms/android/rust', [
      ['openless-core', 'crates/core'],
      ['openless-mobile-sync', 'platforms/mobile-sync'],
    ]),
    pkg('openless-harmony-host', 'platforms/harmony/rust', [
      ['openless-core', 'crates/core'],
      ['openless-mobile-sync', 'platforms/mobile-sync'],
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

for (const [platform, deps] of activeGraph.closures) {
  assert.equal(deps.has('openless-mobile-sync'), ['android', 'harmony'].includes(platform), platform);
}

for (const [file, required] of [
  ['crates/core/src/polish_strategy/editor.txt', ['contracts', 'arch']],
  ['crates/desktop-ui/src/settings/advanced/mod.rs', ['contracts', 'arch', 'linux']],
  ['docs/guides/remote-input.md', ['contracts']],
  ['scripts/contracts/macos-accessibility-guide.test.mjs', ['contracts', 'macos']],
  ['scripts/contracts/macos-audio-usage-description-contract.test.mjs', ['contracts', 'macos']],
  ['scripts/contracts/homebrew-openless-notify.test.mjs', ['contracts', 'macos']],
  ['scripts/contracts/windows-msi-release-contract.test.mjs', ['contracts', 'windows']],
  ['apps/ios/App/AppController.swift', ['ios', 'arch']],
  ['apps/ios/Keyboard/KeyboardViewController.swift', ['ios', 'arch', 'contracts']],
  ['platforms/linux/native/src/lib.rs', ['linux', 'arch']],
  ['platforms/android/rust/src/lib.rs', ['arch', 'contracts']],
  ['platforms/harmony/rust/src/lib.rs', ['arch', 'contracts']],
]) {
  const plan = computeImpact({
    changedFiles: [file], graph: activeGraph, pausedPlatforms: new Set(['android', 'harmony']),
  });
  for (const key of required) assert.equal(plan[key], true, file + ' requires ' + key);
  assert.equal(plan.android, false);
  assert.equal(plan.harmony, false);
}

// 4. Lazy loading without Rust (docs-only must NEVER invoke cargo metadata)
let unexpectedCargoCall = false;
const failIfCargoInvoked = () => {
  unexpectedCargoCall = true;
  throw new Error('cargo metadata must not be called for docs-only changes');
};
const docsOnly = computeImpact({
  changedFiles: [
    'README.md', 'docs/index.md', 'crates/core/README.md', 'crates/core/src/prompts/README.md',
    'crates/core/src/builtin_styles/README.md', 'crates/core/src/prompts/LICENSE', 'Casks/openless.rb', 'Casks/openless@beta.rb',
  ],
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
  changedFiles: ['apps/ios/App/HomeView.swift'],
  env: { PATH: '' },
  run: failIfCargoInvoked,
});
assert.equal(iosOnly.mode, 'incremental');
assert.deepEqual(
  Object.keys(iosOnly).filter((key) => iosOnly[key] === true),
  ['contracts', 'arch', 'ios'],
  'Swift UI sources need source and contract checks without unrelated client builds',
);

const iosCoreHost = computeImpact({
  changedFiles: ['platforms/ios-host/src/lib.rs'],
  graph: activeGraph,
});
assert.equal(iosCoreHost.ios, true);
assert.equal(iosCoreHost.arch, true);
assert.equal(iosCoreHost.macos, false);

for (const file of ['apps/ios/project.yml', 'apps/ios/Keyboard/KeyboardViewController.swift']) {
  const impact = computeImpact({ changedFiles: [file] });
  assert.ok(impact.contracts && impact.ios, file);
}

for (const file of ['platforms/mobile-sync/Cargo.toml', 'platforms/mobile-sync/src/lib.rs',
  'platforms/mobile-sync/tests/commands.rs']) {
  const plan = computeImpact({ changedFiles: [file], env: { PATH: '' }, run: failIfCargoInvoked });
  assert.deepEqual(
    Object.keys(plan).filter(key => plan[key] === true).sort(),
    ['android', 'android_emulator', 'arch', 'contracts', 'harmony'],
    file,
  );
  const paused = computeImpact({
    changedFiles: [file], pausedPlatforms: new Set(['android', 'harmony']),
    env: { PATH: '' }, run: failIfCargoInvoked,
  });
  assert.deepEqual(Object.keys(paused).filter(key => paused[key] === true), ['contracts', 'arch'], file);
}
assert.equal(unexpectedCargoCall, false);

const iosExplicit = computeImpact({ platformFilter: 'ios' });
assert.equal(iosExplicit.ios, true);
assert.equal(iosExplicit.macos, false);
assert.equal(iosExplicit.contracts, false);

if (activeGraph !== syntheticGraph) {
  for (const pkg of ['application', 'adapters-storage']) {
    const change = computeImpact({ changedFiles: ['crates/' + pkg + '/src/filesystem.rs'], graph: activeGraph });
    for (const target of ['macos','windows','linux','ios','android','harmony','arch']) {
      assert.equal(change[target],true,pkg + ' must check ' + target);
    }
  }
}

// Profile changes must still check consumers and cross-host policy contracts.
for (const file of [
  'platforms/shared/src/lib.rs',
  'platforms/shared/src/ios.rs',
  'platforms/shared/src/platform_policy.rs',
  'platforms/shared/src/platform_policy/newline_policy.rs',
  'platforms/shared/src/platform_policy/keyboard_policy.rs',
  ...['macos', 'windows', 'linux', 'android', 'harmony'].map(host => 'platforms/shared/src/' + host + '.rs'),
  'platforms/shared/src/linux_catalog.rs',
  'platforms/shared/src/linux_catalog/tests.rs',
]) {
  const impact = computeImpact({ changedFiles: [file], graph: activeGraph });
  assert.equal(impact.android_emulator, true, `${file} must check Android runtime contracts`);
  for (const platform of ['contracts', 'arch', 'macos', 'windows', 'linux', 'android', 'harmony', 'ios']) {
    assert.equal(impact[platform], true, `${file} must check ${platform}`);
  }
}

for (const file of ['apps/desktop/src/host_document/mod.rs', 'apps/desktop/src/insertion.rs']) {
  const both = computeImpact({ changedFiles: [file], graph: activeGraph });
  assert.ok(both.macos && both.windows && both.arch, file);
}
for (const [owner, leaves] of Object.entries({
  macos: [
    'browser_scene/mod.rs', 'insertion/unicode_keystroke.rs', 'insertion/macos_streaming_input.rs',
    'shortcuts/macos_dictation_key.rs', 'persistence/credentials/macos_vault.rs',
  ],
  windows: [
    'dictation_references/windows_formats.rs', 'host_document/uia_text.rs', 'mouse_dictation/hook.rs',
    'insertion/windows_ime_ipc.rs', 'insertion/windows_ime_session.rs', 'vocabulary_position.rs',
  ],
})) {
  for (const leaf of leaves) {
    const impact = computeImpact({ changedFiles: ['apps/desktop/src/' + leaf], graph: activeGraph });
    for (const platform of ['macos', 'windows', 'linux']) assert.equal(impact[platform], owner === platform, leaf);
    assert.equal(impact.arch, true, leaf);
  }
}
const macosOnly = computeImpact({
  changedFiles: ['apps/desktop/src/core_adapters/macos.rs'],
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
  changedFiles: ['apps/desktop/src/core_adapters/windows.rs'],
  graph: activeGraph,
});
assert.equal(windowsOnly.windows, true);
assert.equal(windowsOnly.arch, true);
assert.equal(windowsOnly.macos, false);
assert.equal(windowsOnly.android, false);
assert.equal(windowsOnly.ios, false);
assert.equal(windowsOnly.linux, false);
assert.equal(windowsOnly.harmony, false);

// The portable C++ state machine and the Rust sender share a wire contract.
for (const file of [
  'platforms/windows/src/ime_protocol.rs',
  'platforms/windows/ime/src/tsf_session_state.h',
  'platforms/windows/ime/src/text_service.cpp',
  'platforms/windows/ime/tests/tsf_session_state_test.cpp',
  'platforms/windows/ime/src/ime_registration_core.h',
  'platforms/windows/ime/tests/ime_registration_core_test.cpp',
  'platforms/windows/ime/src/setup_main.cpp',
  'platforms/windows/nsis/openless-ime-hooks.nsh',
]) {
  const impact = computeImpact({ changedFiles: [file], graph: activeGraph });
  assert.equal(impact.contracts, true, file);
  assert.equal(impact.windows, true, file);
}

const sharedHostChange = computeImpact({
  changedFiles: ['crates/adapters-desktop/src/lib.rs'],
  graph: activeGraph,
});
assert.equal(sharedHostChange.macos, true);
assert.equal(sharedHostChange.windows, true);
assert.equal(sharedHostChange.arch, true);
assert.equal(sharedHostChange.android, false);
assert.equal(sharedHostChange.ios, false);
assert.equal(sharedHostChange.linux, true);

const remoteTransport = computeImpact({
  changedFiles: ['crates/adapters-desktop/src/remote_server/transport.rs'],
  graph: activeGraph,
});
for (const area of ['contracts', 'macos', 'windows', 'linux', 'arch']) {
  assert.equal(remoteTransport[area], true, area);
}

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
  changedFiles: ['crates/core/src/api.rs'],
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

const enabled = (impact) => Object.keys(impact).filter(key => impact[key] === true).sort();
const styleRelease = 'crates/core/src/builtin_styles/releases/intent-reconstruction-1.3.0.md';
const embedded = new Set();
const coreSrc = join(REPO_ROOT, 'crates/core/src');
for (const path of readdirSync(coreSrc, { recursive: true })) {
  if (!path.endsWith('.rs')) continue;
  const module = join(coreSrc, path);
  const source = readFileSync(module, 'utf8');
  for (const [, asset] of source.matchAll(/\binclude_str!\s*\(\s*"([^"]+\.md)"/g)) {
    embedded.add(relative(REPO_ROOT, join(dirname(module), asset)).replaceAll('\\', '/'));
  }
}
assert.ok(embedded.size > 0, 'Expected compiled Markdown assets in Core');
for (const file of [
  ...embedded,
  'crates/core/src/builtin_styles/releases/nested/new.md',
  String.raw`crates\core\src\prompts\nested\new.md`,
]) {
  const impact = computeImpact({ changedFiles: [file], graph: syntheticGraph });
  const expected = ['android', 'arch', 'harmony', 'ios', 'linux', 'macos', 'windows'];
  expected.push('contracts');
  assert.deepEqual(enabled(impact), expected.sort(), file);
  assert.equal(computeImpact({ changedFiles: [file], graph: { available: false } }).linux, true);
}

for (const file of ['platforms/android/app/build.gradle.kts',
  'platforms/android/app/src/main/java/com/openless/app/mainui/screens/NativeMainScreen.kt']) {
  const plan = computeImpact({ changedFiles: [file], pausedPlatforms: new Set(['android']) });
  assert.deepEqual(enabled(plan), ['contracts']);
}

const capsuleChange = computeImpact({
  changedFiles: ['crates/capsule-core/src/lib.rs'],
  graph: activeGraph,
});
assert.equal(capsuleChange.capsule, true);
assert.equal(capsuleChange.macos, true);
assert.equal(capsuleChange.windows, true);
assert.equal(capsuleChange.arch, true);
assert.equal(capsuleChange.ios, false);

const nativeCapsuleChange = computeImpact({
  changedFiles: ['crates/desktop-ui/src/capsule/panel.rs'],
  graph: activeGraph,
});
assert.deepEqual(
  Object.keys(nativeCapsuleChange).filter((key) => nativeCapsuleChange[key] === true).sort(),
  ['arch', 'capsule', 'contracts', 'linux', 'macos', 'windows'],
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
  changedFiles: ['platforms/harmony/entry/src/main/ets/HarmonyApi.ets'],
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

// Git porcelain normally drops the status prefix on the second path of a rename.
const checkout = mkdtempSync(join(tmpdir(), 'openless-impact-'));
try {
  const git = (...args) => execFileSync('git', [
    '-c', 'user.name=Test', '-c', 'user.email=test@example.invalid', '-c', 'commit.gpgSign=false',
    '-c', 'core.hooksPath=.unused-hooks', ...args,
  ], { cwd: checkout });
  git('init', '-q');
  mkdirSync(join(checkout, dirname(styleRelease)), { recursive: true });
  if (process.platform !== 'win32') {
    const literal = String.raw`crates\core\src\prompts\literal.md`;
    writeFileSync(join(checkout, literal), 'prose');
    const docs = computeImpact({ repoRoot: checkout, baseRef: 'WORKTREE', run: failIfCargoInvoked });
    assert.deepEqual(docs.files, [literal]);
    assert.deepEqual(enabled(docs), []);
    rmSync(join(checkout, literal));
  }
  writeFileSync(join(checkout, styleRelease), 'old style');
  git('add', '--', styleRelease);
  git('commit', '-qm', 'fixture');
  mkdirSync(join(checkout, 'docs'));
  const renamed = process.platform === 'win32' ? 'docs/旧 版本.md' : 'docs/旧\n 版本.md';
  git('mv', '--', styleRelease, renamed);
  const plan = computeImpact({ repoRoot: checkout, baseRef: 'WORKTREE', graph: syntheticGraph });
  assert.deepEqual(plan.files.toSorted(), [styleRelease, renamed].sort());
  assert.ok(plan.contracts && plan.ios && plan.arch);
  const extra = process.platform === 'win32' ? ' new.txt' : ' new.txt ';
  writeFileSync(join(checkout, extra), 'extra');
  assert.deepEqual(resolveChangedFiles('WORKTREE', checkout).sort(), [styleRelease, renamed, extra].sort());
  git('add', '--', extra);
  git('commit', '-qm', 'move');
  assert.deepEqual(resolveChangedFiles('HEAD~1', checkout, true).sort(), [styleRelease, renamed, extra].sort());
} finally {
  rmSync(checkout, { recursive: true, force: true });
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

for (const platformFilter of ['ioss', 'linux,typo', ' , ']) {
  assert.throws(() => computeImpact({ platformFilter }), /Unknown CI area/);
}

const contractsExplicit = computeImpact({ platformFilter: 'contracts' });
assert.deepEqual(
  Object.keys(contractsExplicit).filter((key) => contractsExplicit[key] === true),
  ['contracts'],
);

console.log('build-impact-graph.test.mjs passed');

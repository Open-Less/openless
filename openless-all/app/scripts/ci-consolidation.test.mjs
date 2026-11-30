import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { load } from 'js-yaml';
import { spawnSync } from 'node:child_process';
import vm from 'node:vm';

const path = (name) => new URL(`../../../.github/workflows/${name}`, import.meta.url);
const workflow = (name) => load(readFileSync(path(name), 'utf8'));
const ci = workflow('ci.yml');
const desktopOnly =
  "github.event_name == 'pull_request' && contains(github.event.pull_request.labels.*.name, 'ci:desktop-only')";
const detect = ci.jobs.changes.steps.find((s) => s.id === 'detect');
assert.equal(
  ci.jobs.changes['runs-on'],
  `\${{ ${desktopOnly} && 'macos-latest' || 'ubuntu-latest' }}`,
);
assert.equal(detect.env.DESKTOP_ONLY, `\${{ ${desktopOnly} }}`);
assert.match(detect.run, /desktop-only=\$DESKTOP_ONLY.*\$GITHUB_OUTPUT/);
assert.equal(ci.jobs.changes.outputs['desktop-only'], '${{ steps.detect.outputs.desktop-only }}');
const includeNonDesktop = "needs.changes.outputs.desktop-only != 'true'";
for (const [id, area] of [
  ['ui-motion-browsers', 'frontend'],
  ['android-check', 'android'],
  ['harmony-check', 'harmony'],
]) {
  assert.equal(
    ci.jobs[id].if,
    `${includeNonDesktop} && (github.event_name != 'workflow_dispatch' || inputs.platform == 'all') && needs.changes.outputs.${area} != 'false'`,
  );
}
assert.equal(
  ci.jobs['ui-motion'].if,
  `(github.event_name != 'workflow_dispatch' || (inputs.live_acceptance == 'off' && inputs.platform != 'core-browser' && inputs.platform != 'linux-clipboard' && inputs.platform != 'dictation-materials')) && always() && !(${desktopOnly})`,
);
assert.equal(
  ci.jobs['windows-checks']['runs-on'],
  "${{ needs.changes.outputs.desktop-only == 'false' && 'ubuntu-latest' || 'macos-latest' }}",
);
assert.equal(existsSync(path('check-ios.yml')), false, 'iOS must not run twice');
assert.equal(ci.jobs.changes.outputs.ios, '${{ steps.detect.outputs.ios-device }}');
assert.match(
  ci.jobs.changes.steps.find((s) => s.id === 'detect').run,
  /for area in .* ios-device; do/,
);
for (const id of ['ios-test', 'ios-device-build']) {
  const job = ci.jobs[id];
  assert.ok(job.needs.includes('changes'));
  assert.equal(job['runs-on'], 'xcode-27');
  assert.equal(job.env.CARGO_PROFILE_DEV_DEBUG, 0);
  assert.equal(job.env.CARGO_PROFILE_TEST_DEBUG, 0);
  assert.equal(
    job.if,
    `${includeNonDesktop} && (github.event_name != 'workflow_dispatch' || inputs.platform == 'all') && needs.changes.outputs.ios != 'false'`,
  );
  assert.ok(job.steps.some((s) => s.run?.includes('git diff --exit-code')));
}
assert.equal(ci.jobs['ios-test'].name, 'test', 'preserve the existing required check name');
assert.equal(ci.jobs['ios-device-build'].name, 'device-build');
const test = ci.jobs['ios-test'];
const testCommands = test.steps.map((s) => s.run ?? '').join('\n');
for (const command of [
  'prepare-core.py',
  'swift test',
  'cargo test',
  'cargo clippy',
  'test-interface-resources.py',
  'build-predictions.py',
  'test-predictions.sh',
  'test-audio.sh',
]) {
  assert.ok(testCommands.includes(command), `retain iOS check: ${command}`);
}
const device = ci.jobs['ios-device-build'];
assert.deepEqual(
  device.needs,
  ['changes'],
  'independent iOS checks should reuse the same two VMs in parallel',
);
const deviceCommands = device.steps.map((s) => s.run ?? '').join('\n');
for (const [job, family, workspace, timingPath] of [
  [
    test,
    'ios-host',
    'openless-all/ios/CoreHost -> target',
    'openless-all/ios/CoreHost/target/cargo-timings/',
  ],
  [
    device,
    'ios-device',
    'openless-all/ios/CoreHost -> ../.build/core-ios16',
    'openless-all/ios/.build/core-ios16/cargo-timings/',
  ],
]) {
  const cache = job.steps.find((s) => s.uses === 'swatinem/rust-cache@v2');
  assert.equal(cache.with['shared-key'], family);
  assert.equal(cache.with.workspaces, workspace);
  assert.ok(cache.with.key.includes('steps.xcode.outputs.version'));
  assert.match(
    cache.with['save-if'],
    /github\.ref == 'refs\/heads\/beta'.*github\.event_name == 'push'.*workflow_dispatch/,
  );
  const timing = job.steps.find((s) => s.with?.name === `${family}-cargo-timings`);
  assert.equal(timing.with.path, timingPath);
  assert.equal(timing.with['retention-days'], 7);
  assert.equal(timing.if, '${{ !cancelled() }}');
}
assert.ok(
  device.steps.find((s) => s.uses === 'swatinem/rust-cache@v2').with.key.startsWith('ios16-'),
);
for (const name of [
  'Test shared keyboard contracts',
  'Test mobile Core and iOS Host',
  'Check mobile Core',
  'Test interface resources, predictions and native audio',
]) {
  assert.ok(test.steps.find((s) => s.name === name)['timeout-minutes'] > 0);
}
for (const name of [
  'Prepare native build tools and dependencies',
  'Prepare verified local speech dependencies',
  'Build Rime and test composition',
  'Build the mobile Core and refresh attribution',
  'Build and validate the unsigned iPhone app',
]) {
  assert.ok(device.steps.find((s) => s.name === name)['timeout-minutes'] > 0);
}
assert.ok(testCommands.includes('--locked --timings'));
for (const command of [
  'bootstrap.sh',
  'bootstrap-local-speech.sh',
  'build-rime.sh host',
  'test-rime.sh',
  'build-rime.sh device',
  'build-core.sh device',
  'collect-rust-licenses.py',
  'validate-project.py',
  'build.sh device Release unsigned',
  'package-ipa.py',
]) {
  assert.ok(deviceCommands.includes(command), `retain device check: ${command}`);
}
assert.equal(ci.jobs['linux-egui-package'], undefined, 'Linux CI is paused');
for (const name of ['check-linux-egui.yml', 'release-linux-egui.yml']) {
  assert.equal(
    existsSync(path(name)),
    false,
    `${name} must stay removed while Linux automation is paused`,
  );
}
assert.ok(ci.jobs.changes.outputs.linux);
assert.match(ci.jobs['desktop-shared'].if, /outputs\.core_browser/);
const linux = ci.jobs['linux-validation'];
assert.match(linux.if, /needs\.changes\.outputs\.linux != 'false'/);
assert.deepEqual(ci.on.workflow_dispatch.inputs.platform.options, [
  'all',
  'macos',
  'windows',
  'linux',
  'core-browser',
  'linux-clipboard',
  'dictation-materials',
]);
const focused = ci.jobs['core-browser-validation'];
assert.equal(focused.uses, './.github/workflows/core-browser-validation.yml');
assert.equal(
  focused.needs,
  undefined,
  'focused validation must not depend on the full changes graph',
);
for (const event of ['push', 'pull_request', 'workflow_dispatch']) {
  for (const platform of ci.on.workflow_dispatch.inputs.platform.options) {
    const expression = focused.if
      .replaceAll('github.event_name', JSON.stringify(event))
      .replaceAll('inputs.platform', JSON.stringify(platform))
      .replaceAll('inputs.live_acceptance', '"off"');
    assert.equal(
      vm.runInNewContext(expression),
      event === 'workflow_dispatch' && ['core-browser', 'dictation-materials'].includes(platform),
    );
  }
}
assert.match(ci.jobs.changes.if, /inputs\.platform != 'core-browser'/);
assert.match(ci.jobs['ui-motion'].if, /inputs\.platform != 'core-browser'/);
const clipboardValidation = ci.jobs['linux-clipboard-validation'];
assert.equal(clipboardValidation.uses, './.github/workflows/linux-clipboard-validation.yml');
assert.equal(clipboardValidation.needs, undefined);
for (const event of ['push', 'pull_request', 'workflow_dispatch']) {
  for (const platform of ci.on.workflow_dispatch.inputs.platform.options) {
    for (const acceptance of ['off', 'style']) {
      const expression = clipboardValidation.if
        .replaceAll('github.event_name', JSON.stringify(event))
        .replaceAll('inputs.platform', JSON.stringify(platform))
        .replaceAll('inputs.live_acceptance', JSON.stringify(acceptance));
      assert.equal(
        vm.runInNewContext(expression),
        event === 'workflow_dispatch' && platform === 'linux-clipboard' && acceptance === 'off',
      );
    }
  }
}
assert.match(ci.jobs.changes.if, /inputs\.platform != 'linux-clipboard'/);
assert.match(ci.jobs['ui-motion'].if, /inputs\.platform != 'linux-clipboard'/);
const focusedWorkflow = workflow('core-browser-validation.yml');
assert.deepEqual(Object.keys(focusedWorkflow.on), ['workflow_call']);
assert.deepEqual(Object.keys(focusedWorkflow.jobs), [
  'core-tests',
  'core',
  'linux',
  'tauri-shared',
  'browsers',
]);
const coreTests = focusedWorkflow.jobs['core-tests'];
assert.deepEqual(coreTests.strategy.matrix.configuration, ['default', 'desktop']);
assert.equal(coreTests.strategy['fail-fast'], false);
assert.equal(coreTests.if, '!inputs.shared-only');
assert.ok(
  focusedWorkflow.jobs['tauri-shared'].steps.some(
    (step) =>
      step.run ===
      'cargo test --manifest-path openless-all/app/crates/openless-tauri-shared/Cargo.toml --locked',
  ),
);
const coreCommands = coreTests.steps.map((s) => s.run ?? '').join('\n');
assert.match(coreCommands, /cargo test --locked -p openless-core --lib --timings/);
assert.match(
  coreCommands,
  /cargo test --locked -p openless-core --lib --features ask-attachments --timings/,
);
assert.match(coreCommands, /cargo test --locked -p openless-core --tests --timings/);
assert.match(
  coreCommands,
  /cargo test --locked -p openless-core --tests --features ask-attachments --timings/,
);
assert.doesNotMatch(coreCommands, /--ignored|prepare-core\.py/);
assert.equal(
  coreTests.steps.find((s) => s.uses === 'actions/upload-artifact@v4').with.name,
  'focused-core-${{ matrix.configuration }}-${{ github.sha }}',
);
const coreGate = focusedWorkflow.jobs.core;
assert.equal(coreGate.name, 'Full shared Core (default + desktop attachments)');
assert.deepEqual(coreGate.needs, ['core-tests']);
assert.equal(coreGate.if, 'always() && !inputs.shared-only');
assert.equal(coreGate.steps[0].env.CORE_RESULT, '${{ needs.core-tests.result }}');
for (const result of ['success', 'failure', 'skipped', 'cancelled', '']) {
  assert.equal(
    spawnSync('bash', ['-c', coreGate.steps[0].run], {
      env: { ...process.env, CORE_RESULT: result },
    }).status === 0,
    result === 'success',
    `strict aggregate result: ${result}`,
  );
}
assert.equal(focusedWorkflow.jobs.linux.uses, clipboardValidation.uses);
const clipboardWorkflow = workflow('linux-clipboard-validation.yml');
assert.deepEqual(Object.keys(clipboardWorkflow.on), ['workflow_call']);
assert.deepEqual(Object.keys(clipboardWorkflow.jobs), ['linux']);
const clipboardJob = clipboardWorkflow.jobs.linux;
const linuxRegression = clipboardJob.steps.map((s) => s.run ?? '').join('\n');
assert.match(
  linuxRegression,
  /cargo clippy --locked -p openless-linux-egui --all-targets -- -D warnings/,
);
assert.match(
  linuxRegression,
  /xvfb-run -a cargo test --locked -p openless-linux-egui --lib references_x11_ -- --ignored --test-threads=1/,
);
const focusedBrowsers = focusedWorkflow.jobs.browsers;
assert.deepEqual(focusedBrowsers.strategy.matrix.browser, ['chromium', 'webkit']);
const browserCommand = focusedBrowsers.steps.find(
  (s) => s.name === 'Run Ask, history learning and dictation material specs',
).run;
assert.match(
  browserCommand,
  /npm run test:ui-motion -- e2e\/ask-window\.spec\.ts e2e\/history-learning\.spec\.ts e2e\/dictation-materials\.spec\.ts --project=/,
);
const materialHosts = ci.jobs['dictation-material-hosts'];
assert.equal(materialHosts.uses, './.github/workflows/dictation-material-hosts.yml');
assert.equal(materialHosts.needs, undefined);
for (const event of ['push', 'pull_request', 'workflow_dispatch']) {
  for (const platform of ci.on.workflow_dispatch.inputs.platform.options) {
    for (const acceptance of ['off', 'style']) {
      const expression = materialHosts.if
        .replaceAll('github.event_name', JSON.stringify(event))
        .replaceAll('inputs.platform', JSON.stringify(platform))
        .replaceAll('inputs.live_acceptance', JSON.stringify(acceptance));
      assert.equal(
        vm.runInNewContext(expression),
        event === 'workflow_dispatch' && platform === 'dictation-materials' && acceptance === 'off',
      );
    }
  }
}
assert.match(ci.jobs.changes.if, /inputs\.platform != 'dictation-materials'/);
assert.match(ci.jobs['ui-motion'].if, /inputs\.platform != 'dictation-materials'/);
const hostJob = workflow('dictation-material-hosts.yml').jobs.hosts;
assert.deepEqual(
  hostJob.strategy.matrix.include.map(({ os }) => os),
  ['macos-latest', 'windows-latest'],
);
assert.equal(hostJob.strategy['fail-fast'], false);
const hostCommands = hostJob.steps.map((step) => step.run ?? '').join('\n');
assert.match(
  hostCommands,
  /cargo test --locked --manifest-path "\$HOST_DIR\/Cargo.toml" --lib dictation_references::/,
);
assert.match(hostCommands, /cargo test --locked -p openless-capsule --features ui,host/);
assert.match(hostJob.steps.at(-1).if, /always\(\)/);
assert.match(hostJob.steps.at(-1).run, /Unowned validation output/);
for (const job of [coreTests, clipboardJob, focusedBrowsers]) {
  assert.ok(job.steps.at(-1).name.startsWith('Clean owned'));
  assert.match(job.steps.at(-1).if, /always\(\)/);
  assert.match(job.steps.at(-1).run, /test ! -L/);
}
const focusedLinux = linux.steps.find(
  (s) => s.name === 'Check recording materials on the Linux host',
);
assert.equal(focusedLinux.if, "github.event_name == 'workflow_dispatch'");
assert.match(focusedLinux.run, /cargo test --locked -p openless-core --lib references_/);
assert.match(focusedLinux.run, /cargo test --locked -p openless-linux-egui --lib/);
assert.match(focusedLinux.run, /cargo check --locked -p openless-linux-egui --bins/);
assert.match(
  linux.steps.find((s) => s.name === 'Package and verify locally').if,
  /ci:validate-linux/,
);
assert.equal(linux['runs-on'], 'ubuntu-latest');
assert.equal(linux['timeout-minutes'], 45);
assert.equal(linux.defaults.run['working-directory'], 'openless-all/app');
assert.deepEqual(linux.permissions, { contents: 'read' });
assert.ok(ci.on.pull_request.types.includes('labeled'), 'adding the opt-in label must trigger CI');
assert.ok(linux.steps.some((s) => s.uses === './.github/actions/setup-linux-dependencies'));
assert.equal(
  linux.steps.find((s) => s.uses === 'actions/setup-node@v4').with['node-version'],
  '22',
);
assert.equal(
  linux.steps.find((s) => s.uses === 'dtolnay/rust-toolchain@stable').with.components,
  'clippy',
);
assert.deepEqual(linux.steps.find((s) => s.uses === 'swatinem/rust-cache@v2').with, {
  workspaces: 'openless-all/app -> target',
  key: 'linux-validation',
  'save-if': false,
});
assert.ok(linux.steps.every((s) => !/upload|release|publish/.test(s.uses ?? '')));
const linuxCommands = linux.steps.map((s) => s.run ?? '').join('\n');
for (const command of [
  'cargo metadata --no-deps --locked --offline --format-version 1 --manifest-path Cargo.toml >/dev/null',
  'cargo metadata --no-deps --locked --offline --format-version 1 --manifest-path ../linux/egui/Cargo.toml >/dev/null',
  'cargo test --locked -p openless-linux-egui',
  'cargo clippy --locked -p openless-linux-egui --all-targets -- -D warnings',
  'cargo build --locked --release -p openless-linux-egui',
  'cmake -S ../linux/fcitx5-plugin -B ../linux/fcitx5-plugin/build',
  'cmake --build ../linux/fcitx5-plugin/build -j',
  'ctest --test-dir ../linux/fcitx5-plugin/build --output-on-failure',
  'export OPENLESS_LINUX_VERSION="${APP_VERSION%%+*}-${REVISION}"',
  'bash ../linux/scripts/package-linux-egui.sh',
  'bash ../linux/scripts/verify-linux-egui-packages.sh',
])
  assert.ok(linuxCommands.includes(command), `Linux validation retains ${command}`);
assert.doesNotMatch(linuxCommands, /gh release|gh api|upload-artifact|curl|wget/);
// Evaluate the exact guard over default push/PR and explicit opt-in cases.
for (const event of ['push', 'pull_request', 'workflow_dispatch']) {
  for (const labels of [[], ['unrelated'], ['ci:validate-linux']]) {
    for (const platform of ['all', 'macos', 'windows', 'linux']) {
      for (const changed of [false, true]) {
        const expression = linux.if
          .replaceAll('github.event_name', JSON.stringify(event))
          .replaceAll('inputs.platform', JSON.stringify(platform))
          .replace(
            "contains(github.event.pull_request.labels.*.name, 'ci:validate-linux')",
            String(labels.includes('ci:validate-linux')),
          );
        assert.equal(
          vm.runInNewContext(
            expression
              .replaceAll('needs.changes.outputs.linux', JSON.stringify(String(changed)))
              .replaceAll('needs.changes.outputs.desktop-only', '"false"'),
          ),
          (event !== 'workflow_dispatch' && changed) ||
            (event === 'pull_request' && labels.includes('ci:validate-linux')) ||
            (event === 'workflow_dispatch' && platform === 'linux'),
        );
      }
    }
  }
}
assert.equal(
  ci.jobs['windows-frontend'],
  undefined,
  'do not launch a duplicate Windows frontend VM',
);
const stable = ci.jobs.windows;
const windowsContracts = stable.steps.find(
  (s) => s.name === 'Run the platform-sensitive contracts',
);
assert.equal(windowsContracts.if, undefined);
assert.match(
  windowsContracts.run,
  /^node scripts\/frontend-test-runner\.mjs --platform-only windows$/m,
);
assert.match(
  windowsContracts.run,
  /^node scripts\/desktop-platform-isolation-contract\.test\.mjs$/m,
);
const frontend = stable.steps.find((s) => s.name === 'Build the frontend for the Tauri context');
assert.equal(frontend.if, undefined);
assert.ok(stable.steps.indexOf(frontend) < stable.steps.indexOf(windowsContracts));
assert.ok(
  stable.steps.indexOf(windowsContracts) <
    stable.steps.findIndex((s) => s.name === 'Compile Rust backend unit tests (Windows)'),
  'fail fast on contract errors',
);
assert.equal(stable.steps.find((s) => s.name === 'Check Windows prerequisites').if, undefined);
assert.equal(stable.steps.filter((s) => s.name === 'Check PowerShell scripts').length, 1);
assert.equal(
  ci.jobs.macos.steps.find((s) => s.name === 'Build frontend and run frontend/contract tests').run,
  'npm test',
);
assert.ok(
  ci.jobs['windows-checks'].needs.includes('windows'),
  'the Windows gate must include frontend failures',
);
const cache = workflow('cache-maintenance.yml');
assert.equal(cache.permissions['pull-requests'], 'read');
assert.match(
  cache.jobs.report.steps[0].with.ref,
  /github\.event_name == 'pull_request'.*github\.event\.repository\.default_branch/,
);
assert.equal(cache.jobs.report.steps[0].with['persist-credentials'], false);
assert.match(
  cache.jobs.report.steps.find((s) => s.run).run,
  /--prune --keep-family 2 --prune-budget/,
);
const sync = workflow('sync-micyou.yml');
assert.equal(sync.jobs.candidate.permissions?.contents ?? sync.permissions.contents, 'read');
assert.equal(
  sync.jobs.candidate.steps.find((s) => s.id === 'sync').env.GH_TOKEN,
  '${{ github.token }}',
);
console.log('CI consolidation and maintenance contracts passed');

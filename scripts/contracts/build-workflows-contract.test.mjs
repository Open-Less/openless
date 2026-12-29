import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import yaml from 'js-yaml';
import { Evaluator, Lexer, Parser, data } from '@actions/expressions';
import { parseWorkspaces } from '../cicd/lib/rust-cache.mjs';
import { REPO_ROOT } from '../cicd/lib/context.mjs';

const workflowsDir = join(REPO_ROOT, '.github', 'workflows');
const actionsDir = join(REPO_ROOT, '.github', 'actions');

const workflowFiles = readdirSync(workflowsDir)
  .filter((f) => f.endsWith('.yml'))
  .sort();
assert.deepEqual(
  workflowFiles,
  ['build.yml', 'ci.yml', 'contributions.yml', 'distribute.yml', 'ios-dev-ipa.yml', 'linux-packages.yml', 'release.yml'],
  'Workflow topology must include the dedicated iOS development delivery entry point',
);

const WRITE_ALLOWED_JOBS = new Set([
  'release.yml:preflight',
  'release.yml:publish',
  'distribute.yml:homebrew-cask',
  'distribute.yml:cache-prune',
]);

for (const wfName of workflowFiles) {
  const wfPath = join(workflowsDir, wfName);
  const raw = readFileSync(wfPath, 'utf8');
  const doc = yaml.load(raw);

  assert.equal(
    doc.permissions?.contents,
    'read',
    `${wfName} must default to top-level permissions.contents = read`,
  );

  for (const job of Object.values(doc.jobs)) {
    for (const step of job.steps ?? []) {
      if (step.uses !== './.github/actions/setup-rust') continue;
      assert.ok(!('registry-workspaces' in step.with), 'All jobs use the root Cargo.lock');
      const workspaces = parseWorkspaces(step.with.workspaces);
      for (const { root } of workspaces) {
        assert.ok(existsSync(join(root, 'Cargo.toml')), 'Missing manifest for ' + root);
      }
      if (step.with.targets === 'aarch64-apple-ios') {
        assert.deepEqual(workspaces.map(entry => entry.target), [join(REPO_ROOT, 'apps/ios/.build/core-ios16')]);
      }
    }
  }

  if (wfName === 'distribute.yml') {
    const release = yaml.load(readFileSync(join(workflowsDir, 'release.yml'), 'utf8'));
    assert.deepEqual(doc.on.workflow_run, { workflows: [release.name], types: ['completed'] });
    assert.ok(doc.on.release.types.includes('published'));
    assert.ok(doc.on.schedule.length);
    const sync = doc.jobs['homebrew-cask'];
    assert.match(sync.if, /workflow_run\.conclusion == 'success'/);
    assert.match(sync.if, /workflow_run\.head_repository\.full_name == github\.repository/);
    assert.match(sync.if, /event_name == 'schedule'/);
    assert.deepEqual(sync.strategy.matrix.channel, ['stable', 'beta']);
    assert.equal(sync.strategy['fail-fast'], false);
    assert.match(sync.concurrency.group, /matrix\.channel/);
    assert.equal(sync.steps[0].with.ref, '${{ github.event.repository.default_branch }}');
    assert.equal(sync.steps[0].with['persist-credentials'], false);
    assert.match(sync.steps.at(-1).run, /release homebrew "\$TARGET_TAG" --channel "\$CHANNEL" --pr/);
  }

  if (wfName === 'contributions.yml') {
    assert.ok(doc.on.pull_request.types.includes('edited'));
    assert.ok(doc.on.issues.types.includes('unlabeled'));
    assert.equal(doc.permissions.issues, 'read');
    const runs = doc.jobs.metadata.steps.filter(step => step.run);
    assert.equal(runs.length, 2);
    for (const { run } of runs) assert.match(run, /node scripts\/cicd\/lib\/contributions\.mjs/);
  }

  if (wfName === 'ios-dev-ipa.yml') {
    assert.deepEqual(Object.keys(doc.on).sort(), ['push', 'workflow_dispatch']);
    assert.deepEqual(doc.on.push.branches, ['design/mobile-ios-ui-baseline']);
    continue;
  }

  if (['ci.yml', 'build.yml', 'release.yml'].includes(wfName)) {
    const inputs = doc.on.workflow_dispatch.inputs;
    const choices = (inputs.platform ?? inputs.platforms).options;
    for (const paused of ['android', 'harmony', 'frontend']) {
      assert.ok(!choices.includes(paused), `${wfName} must exclude ${paused}`);
    }
  }

  // Inside reusable workflows, github.event_name inherits the caller's trigger
  // (e.g. 'push' or 'workflow_dispatch'), never 'workflow_call'.
  assert.doesNotMatch(
    raw,
    /github\.event_name\s*==\s*['"]workflow_call['"]/,
    `${wfName} must not check github.event_name == 'workflow_call' (use a workflow_call-only input instead)`,
  );

  if (wfName === 'ci.yml') {
    const { jobs } = doc;
    const impact = (...args) => {
      const result = spawnSync(process.execPath, ['scripts/cicd/cli.mjs', 'impact', ...args], {
        cwd: REPO_ROOT, encoding: 'utf8',
      });
      assert.equal(result.status, 0, result.stderr);
      return JSON.parse(result.stdout);
    };
    for (const plan of [
      impact('--platform', 'all'),
      impact('--files', 'platforms/shared/src/android.rs'),
    ]) {
      for (const area of ['contracts', 'arch', 'macos', 'windows', 'linux', 'ios', 'capsule']) {
        assert.equal(plan[area], true, area);
      }
      for (const platform of ['android', 'android_emulator', 'harmony']) {
        assert.equal(plan[platform], false, platform);
      }
    }
    for (const platform of ['android', 'harmony']) {
      const plan = impact('--files', `platforms/${platform}/rust/src/lib.rs`);
      assert.ok(!Object.values(plan).includes(true), platform);
      assert.ok(!Object.hasOwn(jobs, platform), `${platform} routine CI job must stay removed`);
      assert.ok(!jobs['ci-gate'].needs.includes(platform), platform);
    }
    const iosPlan = impact('--files', 'apps/ios/App/HomeView.swift');
    assert.deepEqual(Object.keys(iosPlan).filter((key) => iosPlan[key] === true), ['ios']);
    const iosCorePlan = impact('--files', 'platforms/ios-host/src/lib.rs');
    assert.equal(iosCorePlan.ios, true);
    assert.equal(iosCorePlan.macos, false);

    assert.ok(!Object.hasOwn(jobs, 'frontend'), 'legacy frontend job must stay removed');
    assert.ok(!Object.hasOwn(jobs, 'frontend-contracts'), 'legacy frontend-contracts job must stay removed');
    assert.ok(!Object.hasOwn(jobs.plan.outputs, 'frontend'));
    assert.doesNotMatch(raw, /build-frontend|setup-node-deps|openless-all\/app\/dist|openless-all\/app\/package-lock\.json/);

    assert.ok(Object.hasOwn(jobs.plan.outputs, 'contracts'));
    assert.ok(Object.hasOwn(jobs.plan.outputs, 'arch'));
    assert.ok(Object.hasOwn(jobs, 'contracts'));
    assert.ok(Object.hasOwn(jobs, 'arch'));
    assert.ok(jobs['ci-gate'].needs.includes('contracts'));
    assert.ok(jobs['ci-gate'].needs.includes('arch'));
    assert.ok(
      jobs.contracts.steps.some((step) => step.run?.includes('scripts/cicd/cli.mjs check contracts')),
      'contracts job must run ./build check contracts',
    );
    assert.ok(
      jobs.contracts.steps.some((step) => step.with?.['cache-dependency-path'] === 'scripts/package-lock.json'),
      'contracts job must cache scripts/package-lock.json',
    );
    assert.ok(
      jobs.arch.steps.some((step) => step.uses === './.github/actions/setup-rust' && String(step.with?.components).includes('clippy')),
      'arch job must install pinned Rust toolchain with clippy',
    );
    assert.ok(
      jobs.arch.steps.some((step) => step.run?.includes('cargo install --locked cargo-deny')),
      'arch job must install locked cargo-deny',
    );
    assert.ok(
      jobs.arch.steps.some((step) => step.run?.includes('scripts/cicd/cli.mjs check arch')),
      'arch job must run ./build check arch',
    );

    assert.ok(jobs['ci-gate'].needs.includes('linux-packages'));
    assert.equal(jobs['linux-packages'].uses, './.github/workflows/linux-packages.yml');
    assert.ok(Object.hasOwn(jobs.plan.outputs, 'ios'));
    assert.ok(Object.hasOwn(jobs, 'ios'));
    assert.equal(jobs.ios['runs-on'], 'xcode-27');
    // Evaluate the actual GitHub expression, including the label projection.
    const apple = jobs.plan.steps.find(step => step.id === 'apple');
    const runner = apple.env.MACOS_RUNNER.trim().slice(3, -2);
    const tokens = new Lexer(runner).lex().tokens;
    const selection = new Parser(tokens, ['github', 'inputs'], []).parse();
    const repository = 'Open-Less/openless';
    function selectMac({ event = 'pull_request', head = repository, labels = [], input, attempt = 1 } = {}) {
      const pull_request = { head: { repo: { full_name: head } }, labels: labels.map(name => ({ name })) };
      const context = JSON.parse(JSON.stringify({
        github: {
          event_name: event, repository, run_attempt: attempt,
          event: event === 'pull_request' ? { pull_request } : {},
        },
        inputs: { macos_runner: input },
      }), data.reviver);
      return new Evaluator(selection, context).evaluate().coerceString();
    }
    assert.ok(doc.on.pull_request.types.includes('labeled'));
    assert.equal(selectMac(), 'xcode-27');
    assert.equal(selectMac({ labels: ['ci:macos-latest'] }), 'macos-latest');
    assert.equal(selectMac({ labels: ['ci:macos-latest', 'ci:macos-15'], attempt: 2 }), 'macos-15');
    assert.equal(selectMac({ labels: ['ci:macos-15-intel', 'self-hosted'], input: 'macos-15-intel' }), 'xcode-27');
    assert.equal(selectMac({ head: 'fork/openless', labels: ['ci:macos-15'] }), 'macos-latest');
    assert.equal(selectMac({ event: 'push' }), 'macos-latest');
    for (const input of doc.on.workflow_dispatch.inputs.macos_runner.options) {
      assert.equal(selectMac({ event: 'workflow_dispatch', input }), input);
    }
    assert.equal(jobs.macos['runs-on'], '${{ needs.plan.outputs.macos_runner }}');
    assert.equal(jobs.plan.outputs.share_apple, '${{ steps.apple.outputs.shared }}');
    assert.equal(jobs.plan.outputs.macos_runner, '${{ steps.apple.outputs.runner }}');
    assert.equal(jobs.macos.if, "needs.plan.outputs.macos == 'true' && needs.plan.outputs.share_apple != 'true'");
    const desktop = jobs.ios.steps.find(s => s.id === 'desktop');
    assert.equal(desktop.if, "needs.plan.outputs.share_apple == 'true'");
    for (const job of [jobs.ios, jobs.macos]) {
      const step = job.steps.find(s => s.id === 'desktop');
      assert.equal(step.uses, './.github/actions/check-macos-desktop');
      assert.ok(!step['continue-on-error']);
      assert.equal(job.outputs.macos_result, '${{ steps.desktop.outcome }}');
      assert.equal(step.env.OPENLESS_BUNDLE_ID, 'com.openless.app.nativeqa');
      assert.match(job.steps.find(s => s.uses === './.github/actions/setup-rust').with['cache-key'], /steps\.xcode\.outputs\.version/);
    }
    assert.equal(jobs.ios.outputs.ios_result, '${{ steps.ios_checks.outcome }}');
    const macSteps = yaml.load(readFileSync(join(actionsDir, 'check-macos-desktop/action.yml'), 'utf8')).runs.steps;
    assert.match(macSteps[0].run, /uname -m.*!= arm64/);
    assert.ok(macSteps.some(s => s.run?.includes('macos-dmg-layout.test.py')));
    assert.ok(macSteps.some(s => s.run?.includes('macos-accessibility-guide.test.mjs')));
    assert.ok(macSteps.some(s => s.run?.includes('cli.mjs check macos') && !s['continue-on-error']));
    assert.ok(macSteps.some(s => s.uses === './.github/actions/smoke-desktop' && !s['continue-on-error']));
    assert.ok(jobs['ci-gate'].needs.includes('macos'));
    if (process.platform !== 'win32') {
      for (const [MACOS, IOS, MACOS_RUNNER, shared] of [
        ['true', 'true', 'xcode-27', true],
        ['true', 'false', 'xcode-27', false],
        ['false', 'true', 'xcode-27', false],
        ['true', 'true', 'macos-latest', false],
        ['true', 'true', 'macos-15', false],
      ]) {
        const result = spawnSync('bash', ['-euc', `
          GITHUB_OUTPUT=$(mktemp)
          trap 'rm -f "$GITHUB_OUTPUT"' EXIT
          ${apple.run}
          cat "$GITHUB_OUTPUT"
        `], {
          env: { ...process.env, MACOS, IOS, MACOS_RUNNER }, encoding: 'utf8',
        });
        assert.equal(result.status, 0, result.stderr);
        assert.equal(result.stdout, `runner=${MACOS_RUNNER}\nshared=${shared}\n`);
      }
      const gate = jobs['ci-gate'].steps[0];
      const outcomes = Object.fromEntries(Object.keys(gate.env).map(key => [key, 'success']));
      const checkGate = overrides => spawnSync('bash', ['-euc', gate.run], {
        env: { ...process.env, ...outcomes, IOS_REQUIRED: 'true', MACOS_REQUIRED: 'true', MACOS: 'skipped', ...overrides },
      }).status;
      assert.equal(checkGate({}), 0);
      for (const missing of ['', 'skipped', 'failure', 'cancelled']) {
        assert.equal(checkGate({ MACOS_TESTS: missing }), 1);
        assert.equal(checkGate({ IOS_TESTS: missing }), 1);
      }
      assert.equal(checkGate({ IOS: 'failure' }), 1);
      assert.equal(checkGate({ MACOS: 'failure' }), 1);
      assert.equal(checkGate({ IOS_REQUIRED: 'false', IOS: 'skipped', IOS_TESTS: '', MACOS: 'success' }), 0);
    }
    const prepareSpeech = jobs.ios.steps.findIndex(
      (step) => step.run?.includes('bootstrap-local-speech.sh'),
    );
    const checkDevice = jobs.ios.steps.findIndex(
      (step) => step.run === 'bash apps/ios/scripts/check-catalyst-types.sh --device',
    );
    assert.ok(
      prepareSpeech >= 0 && checkDevice > prepareSpeech,
      'type-check the iOS UI after native headers are ready',
    );
    assert.ok(
      !jobs.ios.steps[checkDevice]['continue-on-error'],
      'device type errors must fail the PR',
    );
    const swiftCheck = readFileSync(join(REPO_ROOT, 'apps/ios/scripts/check-catalyst-types.sh'), 'utf8');
    assert.match(swiftCheck, /--show-sdk-version[\s\S]*27\.0\*[\s\S]*-D OPENLESS_PRE_DUO_SDK/);
    assert.ok(jobs['ci-gate'].needs.includes('ios'));
    for (const job of ['linux-contracts', 'core-tests', 'core-lints']) {
      assert.ok(Object.hasOwn(jobs, job), job);
      assert.ok(jobs['ci-gate'].needs.includes(job), job);
    }
    assert.match(jobs['core-tests'].steps.find((step) => step.run?.includes('cargo test'))?.run ?? '', /-p openless-core -p openless-ask-host/);
    const steps = jobs['core-tests'].steps;
    const sharedTests = steps.find((step) => step.run?.includes('cargo test'))?.run ?? '';
    for (const pkg of ['domain', 'application', 'adapters-storage']) {
      assert.ok(sharedTests.split(/\s+/).includes('openless-' + pkg), pkg);
    }
    assert.ok(jobs.plan.steps.some(step =>
      !step.if && step.run === 'node scripts/contracts/repo-docs-and-boundaries-contract.test.mjs'));
    const acceptance = 'scripts/cicd/lib/acceptance/portable-storage.sh';
    assert.ok(steps.some(step => step.run === `bash ${acceptance}` && !step['continue-on-error']));
    assert.equal(steps.find(step => step.uses?.startsWith('actions/setup-node@')).with['node-version'], '26');
    const script = readFileSync(join(REPO_ROOT, acceptance), 'utf8');
    for (const gate of ['set -euo pipefail', '-p openless-sync-protocol', '-p openless-sync-client',
      'node crates/sync-protocol/interop/verify.mjs', '-p openless-core', 'two_backends_sync_merge_revoke_recover_and_disconnect_over_dav']) {
      assert.ok(script.includes(gate), gate);
    }
    const installDenyStep = jobs.arch.steps.find((step) => step.run?.includes('cargo install --locked cargo-deny'));
    assert.match(installDenyStep?.run ?? '', /sha256sum -c -/, 'prebuilt cargo-deny must verify pinned SHA-256 before extraction');
    assert.equal(jobs.macos.steps.find((step) => step.uses === './.github/actions/setup-rust')?.with?.['registry-key'], 'darwin-cargo-registry');
    assert.equal(jobs.ios.steps.find((step) => step.uses === './.github/actions/setup-rust')?.with?.['registry-key'], 'darwin-cargo-registry');
    assert.equal(jobs.windows.steps.find((step) => step.uses === './.github/actions/setup-rust')?.with?.['registry-key'], 'windows-cargo-registry');
    assert.match(
      jobs['linux-contracts'].steps.find((step) => step.run?.includes('private_wallet_roundtrip'))?.run ?? '',
      /--package openless-desktop-host --package openless-linux-host --package openless-linux-runtime --lib -- private_wallet_roundtrip/,
      'private_wallet_roundtrip must preserve runtime feature unification to avoid rebuilding Core',
    );
    assert.doesNotMatch(raw, /cargo test .*openless-harmony-host/);
  }

  if (wfName === 'build.yml') {
    assert.equal(doc.jobs.linux.uses, './.github/workflows/linux-packages.yml');
    assert.deepEqual(doc.on.schedule, [{ cron: '0 20 * * *' }]);
    assert.ok(doc.on.workflow_dispatch.inputs.platform.options.includes('ios'));
    assert.ok(Object.hasOwn(doc.jobs, 'ios'));
    assert.ok(!Object.hasOwn(doc.jobs, 'frontend'), 'GPUI builds do not consume the legacy web bundle');
    const plan = doc.jobs.plan.steps.find((step) => step.id === 'resolve').run;
    for (const platform of ['android', 'harmony']) {
      assert.ok(!Object.hasOwn(doc.jobs, platform), `${platform} packaging job must stay removed`);
      assert.ok(!plan.includes(`build_${platform}`), platform);
    }
    assert.match(plan, /ios\) ios=true/);
  }

  if (wfName === 'release.yml') {
    assert.doesNotMatch(raw, /ANDROID_KEYSTORE|signAndroidApks|upload_appgallery: true/);
    assert.ok(doc.on.workflow_dispatch.inputs.skip_candidate, 'release.yml exposes skip_candidate for one-command releases');
    const candidateStep = doc.jobs.preflight.steps.find((step) => step.id === 'candidate');
    assert.match(String(candidateStep?.if ?? ''), /skip_candidate/);
  }

  if (wfName === 'build.yml') {
    assert.doesNotMatch(raw, /printf 'MARKETING_VERSION/);
    assert.match(raw, /version check --github-output/);
    assert.equal(doc.jobs.macos.steps.find((step) => step.uses === './.github/actions/setup-rust')?.with?.['registry-key'], 'darwin-cargo-registry');
    assert.equal(doc.jobs.ios.steps.find((step) => step.uses === './.github/actions/setup-rust')?.with?.['registry-key'], 'darwin-cargo-registry');
    assert.equal(doc.jobs.windows.steps.find((step) => step.uses === './.github/actions/setup-rust')?.with?.['registry-key'], 'windows-cargo-registry');
  }

  for (const [jobId, job] of Object.entries(doc.jobs ?? {})) {
    const qualified = `${wfName}:${jobId}`;
    const hasWrite = Object.values(job.permissions ?? {}).includes('write');
    if (hasWrite) {
      assert.ok(
        WRITE_ALLOWED_JOBS.has(qualified),
        `Unexpected write permission granted to ${qualified}`,
      );
      for (const step of job.steps ?? []) {
        if (!step.uses) continue;
        assert.ok(
          step.uses.startsWith('actions/'),
          `Privileged job ${qualified} must only invoke official actions/* (got ${step.uses})`,
        );
      }
    }

    if (job['runs-on'] === 'xcode-27' && wfName === 'ci.yml') {
      assert.match(
        String(job.if ?? ''),
        /github\.event\.pull_request\.head\.repo\.full_name\s*==\s*github\.repository/,
        `Custom xcode-27 job ${qualified} must block untrusted fork pull_requests`,
      );
    }

    for (const step of job.steps ?? []) {
      if (
        step.uses &&
        !step.uses.startsWith('actions/') &&
        !step.uses.startsWith('./')
      ) {
        assert.match(
          step.uses,
          /@[0-9a-f]{40}$/,
          `Third-party action in ${qualified} must be pinned to a 40-char commit SHA: ${step.uses}`,
        );
        if (step.uses.startsWith('microsoft/setup-msbuild@')) {
          assert.equal(
            'msbuild-version' in (step.with ?? {}),
            false,
            `setup-msbuild v2 in ${qualified} uses vs-version, not msbuild-version`,
          );
        }
      }

      if (step.run) {
        assert.doesNotMatch(
          step.run,
          /\$\{\{[\s\S]*?\}\}/,
          `Raw GitHub expression interpolation inside run: is forbidden in ${qualified} (${step.name || 'step'}); bind via env: instead`,
        );
      }

      if (step.run && (!step.shell || step.shell === 'bash') && process.platform !== 'win32') {
        const check = spawnSync('bash', ['-n'], { input: step.run, encoding: 'utf8' });
        assert.equal(
          check.status,
          0,
          `Bash syntax error in ${qualified} (${step.name || 'step'}): ${check.stderr}`,
        );
      }
    }
  }
}

const actionNames = readdirSync(actionsDir);
assert.ok(!actionNames.includes('build-frontend'), 'build-frontend action must stay removed');
assert.ok(!actionNames.includes('setup-node-deps'), 'setup-node-deps action must stay removed');

for (const actionName of actionNames) {
  const actionPath = join(actionsDir, actionName, 'action.yml');
  assert.ok(existsSync(actionPath), `Missing action.yml in ${actionName}`);
  const actionSource = readFileSync(actionPath, 'utf8');
  assert.doesNotMatch(actionSource, /\$\{\{[^}]*\bvars\./, `Pass repository variables into composite action ${actionName} as inputs`);
  const doc = yaml.load(actionSource);
  for (const step of doc.runs?.steps ?? []) {
    if (step.uses && !step.uses.startsWith('actions/') && !step.uses.startsWith('./')) {
      assert.match(
        step.uses,
        /@[0-9a-f]{40}$/,
        `Third-party action in composite action ${actionName} must be SHA-pinned: ${step.uses}`,
      );
      if (step.uses.startsWith('dtolnay/rust-toolchain@') && step.uses !== 'dtolnay/rust-toolchain@master') {
        assert.equal(
          'toolchain' in (step.with ?? {}),
          false,
          `Branch-pinned dtolnay/rust-toolchain in ${actionName} does not accept with.toolchain`,
        );
      }
    }
    if (step.run) {
      assert.doesNotMatch(
        step.run,
        /\$\{\{[\s\S]*?\}\}/,
        `Raw GitHub expression interpolation inside run: is forbidden in composite action ${actionName}`,
      );
    }
    if (step.run && step.shell === 'bash' && process.platform !== 'win32') {
      const check = spawnSync('bash', ['-n'], { input: step.run, encoding: 'utf8' });
      assert.equal(check.status, 0, `Bash syntax error in ${actionName}: ${check.stderr}`);
    }
  }
}

const cacheIosNative = yaml.load(readFileSync(join(actionsDir, 'cache-ios-native', 'action.yml'), 'utf8'));
assert.deepEqual(
  cacheIosNative.runs.steps.filter((step) => step.uses).map((step) => step.uses),
  ['actions/cache/restore@v5', 'actions/cache@v5'],
  'cache-ios-native must restore read-only on PRs and restore+save on trusted branches',
);
assert.match(
  String(cacheIosNative.runs.steps[1].if ?? ''),
  /github\.event_name == 'pull_request'/,
);
assert.match(
  String(cacheIosNative.runs.steps[2].if ?? ''),
  /github\.event_name != 'pull_request'/,
);

const setupRust = readFileSync(join(actionsDir, 'setup-rust', 'action.yml'), 'utf8');
const rustSteps = yaml.load(setupRust).runs.steps;
const install = rustSteps.findIndex((step) => step.name?.startsWith('Install Rust toolchain'));
const isolate = rustSteps.findIndex((step) => step.run?.includes('RUSTUP_HOME='));
const verify = rustSteps.findIndex((step) => step.run?.includes('rustc --print sysroot'));
assert.ok(isolate >= 0 && isolate < install && install < verify,
  'Isolate the hosted Mac toolchain before installation and verify the active compiler afterwards');
for (const step of [rustSteps[isolate], rustSteps[verify]]) {
  assert.equal(step.if, "runner.os == 'macOS' && runner.environment == 'github-hosted'");
  assert.equal(step.shell, 'bash');
  assert.ok(step.run.includes('set -euo pipefail'));
}
assert.ok(rustSteps[isolate].run.includes('RUSTUP_HOME=$RUNNER_TEMP/openless-rustup" >> "$GITHUB_ENV"'));
assert.doesNotMatch(rustSteps[isolate].run, /CARGO_HOME|\.rustup\b/);
assert.ok(rustSteps[verify].run.includes('-ef "$RUNNER_TEMP/openless-rustup/toolchains"'));
assert.match(setupRust, /"\$mem_gib" -le 10/, 'setup-rust must keep low-memory runners capped at 2 jobs');
assert.match(setupRust, /inputs\.desktop-package == 'true' \|\| runner\.os == 'Windows'/);

console.log('build-workflows-contract.test.mjs passed');

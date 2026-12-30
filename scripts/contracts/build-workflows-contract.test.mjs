import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs';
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
        if (root === join(REPO_ROOT, 'services/cloud-sync')) {
          const pin = spawnSync('git', ['ls-files', '--stage', 'services/cloud-sync'], { cwd: REPO_ROOT, encoding: 'utf8' });
          assert.equal(pin.status, 0, pin.stderr);
          assert.match(pin.stdout, /^160000 [a-f0-9]{40} 0\tservices\/cloud-sync\n$/);
          assert.ok(job.steps.slice(0, job.steps.indexOf(step)).some(s =>
            s.run?.includes('git submodule update --init --depth 1 -- services/cloud-sync') &&
            s.run.includes('test -f services/cloud-sync/Cargo.toml') && !s.if && !s['continue-on-error']));
        } else {
          assert.ok(existsSync(join(root, 'Cargo.toml')), 'Missing manifest for ' + root);
        }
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
      assert.deepEqual(Object.keys(plan).filter(key => plan[key] === true), ['contracts', 'arch'], platform);
      assert.equal(plan.android_emulator, false);
      assert.ok(!Object.hasOwn(jobs, platform), `${platform} routine CI job must stay removed`);
      assert.ok(!jobs['ci-gate'].needs.includes(platform), platform);
    }
    const iosPlan = impact('--files', 'apps/ios/App/HomeView.swift');
    assert.deepEqual(Object.keys(iosPlan).filter((key) => iosPlan[key] === true), ['contracts', 'arch', 'ios']);
    const iosCorePlan = impact('--files', 'platforms/ios-host/src/lib.rs');
    assert.equal(iosCorePlan.ios, true);
    assert.equal(iosCorePlan.macos, false);

    assert.ok(!Object.hasOwn(jobs, 'frontend'), 'legacy frontend job must stay removed');
    assert.ok(!Object.hasOwn(jobs, 'frontend-contracts'), 'legacy frontend-contracts job must stay removed');
    assert.ok(!Object.hasOwn(jobs.plan.outputs, 'frontend'));
    assert.doesNotMatch(raw, /build-frontend|setup-node-deps|openless-all\/app\/dist|openless-all\/app\/package-lock\.json/);

    assert.equal(jobs.plan.outputs.checks, '${{ steps.impact.outputs.checks }}');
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
    assert.ok(Object.hasOwn(jobs, 'ios'));
    assert.equal(jobs.ios['runs-on'], 'xcode-27');
    // Evaluate the actual GitHub expression, including the label projection.
    const apple = jobs.plan.steps.find(step => step.id === 'impact');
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
    assert.equal(selectMac(), 'macos-latest');
    assert.equal(selectMac({ labels: ['ci:xcode-27'] }), 'xcode-27');
    assert.equal(selectMac({ labels: ['ci:xcode-27', 'ci:macos-latest'] }), 'macos-latest');
    assert.ok(doc.on.pull_request.types.includes('unlabeled'));
    assert.deepEqual(doc.on.merge_group.types, ['checks_requested']);
    assert.equal(selectMac({ labels: ['ci:macos-latest'] }), 'macos-latest');
    assert.equal(selectMac({ labels: ['ci:macos-latest', 'ci:macos-15'], attempt: 2 }), 'macos-15');
    assert.equal(selectMac({ labels: ['ci:macos-15-intel', 'self-hosted'], input: 'macos-15-intel' }), 'macos-latest');
    assert.equal(selectMac({ head: 'fork/openless', labels: ['ci:macos-15'] }), 'macos-latest');
    assert.equal(selectMac({ event: 'push' }), 'macos-latest');
    for (const input of doc.on.workflow_dispatch.inputs.macos_runner.options) {
      assert.equal(selectMac({ event: 'workflow_dispatch', input }), input);
    }
    assert.equal(jobs.macos['runs-on'], '${{ needs.plan.outputs.macos_runner }}');
    assert.equal(jobs.plan.outputs.share_apple, '${{ steps.impact.outputs.share_apple }}');
    assert.equal(jobs.plan.outputs.macos_runner, '${{ steps.impact.outputs.macos_runner }}');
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
    for (const contract of ['macos-accessibility-guide', 'macos-audio-usage-description-contract', 'homebrew-openless-notify']) {
      const path = 'scripts/contracts/' + contract + '.test.mjs';
      assert.ok(macSteps.some(s => s.run?.includes(path) && !s.if && !s['continue-on-error']));
      assert.equal(impact('--files', path, '--jobs').checks.macos, true);
    }
    assert.ok(macSteps.some(s => s.run?.includes('cli.mjs check macos') && !s['continue-on-error']));
    assert.ok(macSteps.some(s => s.uses === './.github/actions/smoke-desktop' && !s['continue-on-error']));
    assert.ok(jobs['ci-gate'].needs.includes('macos'));
    const gate = jobs['ci-gate'];
    assert.equal(gate.if, 'always()');
    const gateStep = gate.steps[0];
    assert.equal(gateStep.shell, 'node {0}');
    assert.equal(gateStep.env.NEEDS, '${{ toJSON(needs) }}');
    const evaluateCondition = (code, values) => {
      const expression = code.trim().replace(/^\$\{\{\s*|\s*\}\}$/g, '');
      const ast = new Parser(new Lexer(expression).lex().tokens, Object.keys(values), []).parse();
      return new Evaluator(ast, JSON.parse(JSON.stringify(values), data.reviver)).evaluate().coerceString();
    };
    function route(platform, runner, fork = false) {
      const github = {
        event_name: 'pull_request',
        repository,
        event: { pull_request: { head: { repo: { full_name: fork ? 'fork/openless' : repository } } } },
      };
      const allow = evaluateCondition(apple.env.ALLOW_IOS, { github });
      assert.equal(allow, String(!fork));
      const plan = impact('--platform', platform, '--macos-runner', runner, '--allow-ios', allow, '--jobs');
      assert.deepEqual(new Set(gate.needs), new Set(['plan', ...Object.keys(plan.checks)]));
      assert.deepEqual(new Set(Object.keys(jobs)), new Set([...gate.needs, 'ci-gate']));
      const needs = {
        plan: { result: 'success', outputs: {
          checks: JSON.stringify(plan.checks), share_apple: String(plan.share_apple), macos_runner: runner,
        }},
      };
      for (const [id, required] of Object.entries(plan.checks)) {
        const actual = evaluateCondition(jobs[id].if, { github, needs });
        assert.equal(actual, String(required), platform + '/' + id);
        needs[id] = { result: required ? 'success' : 'skipped' };
      }
      if (plan.checks.ios) needs.ios.outputs = { ios_result: 'success' };
      if (plan.share_apple) needs.ios.outputs.macos_result = 'success';
      if (plan.checks.macos) needs.macos.outputs = { macos_result: 'success' };
      return needs;
    }

    function checkGate(needs, expected, reason) {
      const result = spawnSync(process.execPath, ['-'], {
        input: gateStep.run, encoding: 'utf8', env: { ...process.env, NEEDS: JSON.stringify(needs) },
      });
      assert.equal(result.status, expected, result.stdout + result.stderr);
      if (reason) assert.ok(result.stderr.includes(reason), result.stderr);
    }
    for (const area of doc.on.workflow_dispatch.inputs.platform.options) {
      const planned = route(area, 'macos-latest');
      checkGate(planned, 0);
      if (['desktop', 'linux-x11'].includes(area)) assert.equal(planned['linux-packages'].result, 'skipped');
    }
    const all = route('all', 'macos-latest');
    for (const [id, job] of Object.entries(all)) {
      assert.equal(job.result, 'success', id);
      for (const status of ['skipped', 'failure', 'cancelled', undefined]) {
        checkGate({ ...all, [id]: { ...job, result: status } }, 1, id === 'plan' ? 'Plan' : id);
      }
    }
    const combined = route('all', 'xcode-27');
    // Execute the plan shell and independently read what a downstream job receives.
    if (process.platform !== 'win32') {
      const root = mkdtempSync(join(tmpdir(), 'openless-ci-'));
      const output = join(root, 'github-output');
      try {
        const run = (step, prefix, env) => spawnSync('bash', ['-e', '-c', prefix + '\n' + step.run], {
          cwd: REPO_ROOT, encoding: 'utf8',
          env: { ...process.env, GITHUB_OUTPUT: output, RUNNER_TEMP: root, ...env },
        });
        const result = run(apple, '', {
          BASE_SHA: '', INPUT_PLATFORM: 'all', PR_LABELS: '', ALLOW_IOS: 'true', MACOS_RUNNER: 'xcode-27',
        });
        assert.equal(result.status, 0, result.stderr);
        const actual = Object.fromEntries(readFileSync(output, 'utf8').trim().split('\n').map(line => {
          const split = line.indexOf('=');
          return [line.slice(0, split), line.slice(split + 1)];
        }));
        for (const [name, value] of Object.entries(combined.plan.outputs)) assert.equal(actual[name], value, name);
        const appleCore = jobs.ios.steps.find(s => s.run?.includes('seventy_three_seconds_rotates'));
        const wallet = jobs['linux-contracts'].steps.find(s => s.run?.includes('private_wallet_roundtrip'));
        for (const step of [appleCore, wallet]) {
          assert.ok(step && !step['continue-on-error']);
          const zero = run(step, "sudo() { return 0; }\ncargo() { echo 'test result: ok. 0 passed'; }");
          assert.notEqual(zero.status, 0, step.name + ' accepted zero matching tests');
          const ok = run(step, [
            'sudo() { return 0; }',
            'cargo() { for name in "$@"; do echo "test suite::$name ... ok"; done; }',
          ].join('\n'));
          assert.equal(ok.status, 0, ok.stderr + ok.stdout);
        }
        const x11Step = jobs.linux.steps.find(s => s.run?.includes('references_x11_'));
        const failed = run(x11Step, "sudo() { return 0; }\nxvfb-run() { echo 'test result: ok. 1 passed'; return 2; }");
        assert.notEqual(failed.status, 0, 'X11 runner failure hidden behind tee');
      } finally {
        rmSync(root, { recursive: true, force: true });
      }
    }
    assert.equal(combined.macos.result, 'skipped');
    assert.equal(combined.ios.result, 'success');
    checkGate(combined, 0);
    checkGate({ ...combined, macos: { result: 'failure' } }, 1, 'macos');
    for (const scenario of [all, combined]) {
      for (const area of ['ios', 'macos']) {
        const id = area === 'ios' || scenario === combined ? 'ios' : 'macos';
        for (const status of ['skipped', 'failure', 'cancelled', 'abandoned', undefined]) {
          const outputs = { ...scenario[id].outputs, [area + '_result']: status };
          checkGate({ ...scenario, [id]: { result: 'success', outputs } }, 1, area + '-tests');
        }
      }
    }
    for (const runner of ['macos-latest', 'macos-15', 'xcode-27']) {
      assert.equal(route('macos', runner).macos.result, 'success');
      assert.equal(route('ios', runner).macos.result, 'skipped');
    }
    const fork = route('all', 'macos-latest', true);
    assert.equal(fork.ios.result, 'skipped');
    assert.equal(fork.macos.result, 'success');
    checkGate(fork, 0);
    checkGate({ ...all, plan: { result: 'success', outputs: {} } }, 1);
    checkGate({ ...all, unknown: { result: 'skipped' } }, 1, 'unknown');
    const swiftCheck = readFileSync(join(REPO_ROOT, 'apps/ios/scripts/check-catalyst-types.sh'), 'utf8');
    assert.match(swiftCheck, /--show-sdk-version[\s\S]*27\.0\*[\s\S]*-D OPENLESS_PRE_DUO_SDK/);
    assert.ok(jobs['ci-gate'].needs.includes('ios'));
    for (const job of ['linux-contracts', 'core-tests', 'core-lints']) {
      assert.ok(Object.hasOwn(jobs, job), job);
      assert.ok(jobs['ci-gate'].needs.includes(job), job);
    }
    const steps = jobs['core-tests'].steps;
    assert.ok(steps.some(step => !step.if && !step['continue-on-error'] &&
      step.run === 'node scripts/cicd/cli.mjs check core'));
    const x11 = jobs.linux.steps.find(step => step.run?.includes('references_x11_'));
    assert.ok(x11 && !x11.if && !x11['continue-on-error']);
    assert.match(x11.run, /x11_hotkeys::tests::xvfb::/);
    const smoke = yaml.load(readFileSync(join(actionsDir, 'smoke-desktop/action.yml'), 'utf8')).runs.steps;
    const gpui = smoke.find(s => s.run?.includes('verify-desktop.mjs gpui'));
    assert.equal(gpui?.if, "runner.os == 'Linux'");
    assert.ok(!gpui['continue-on-error']);
    assert.match(gpui.run, /dbus-run-session -- xvfb-run/);
    assert.ok(smoke.some(s => s.run?.includes('fonts-noto-cjk') && !s['continue-on-error']));
    const tray = smoke.find(step => step.run?.includes('test-tray-reconnect.sh'));
    assert.equal(tray?.if, "runner.os == 'Linux'");
    assert.ok(!tray['continue-on-error']);
    const dictionary = smoke.find(step => step.run?.includes('check-dictionary-surface.py'));
    const painted = dictionary.run.indexOf('linux-first-frame.py');
    const actions = dictionary.run.indexOf('python3 "$checker" "$app"');
    assert.ok(painted >= 0 && painted < actions, 'The Dictionary fixture must wait for paint before AT-SPI actions');
    assert.doesNotMatch(dictionary.run.slice(0, painted), /xdotool windowactivate/,
      'Activating the window can wake a stalled X11 event loop');
    assert.match(dictionary.run.slice(0, painted), /--minimized[\s\S]*assert_main_hidden[\s\S]*--frontend=auto/,
      'A new window must paint when forwarded to a desktop with no main window');
    const launch = smoke.find(step => step.run?.includes('check-desktop-surface.py'));
    for (const mode of ['guide', 'pages', 'zh-pages']) {
      assert.ok(launch.run.includes(`"$app" ${mode} "$window" "$RUNNER_TEMP"`), mode);
    }
    assert.match(launch.run, /--frontend=auto[\s\S]*linux-first-frame\.py.*--window-only reopened/);
    assert.ok(!dictionary['continue-on-error']);
    assert.ok(jobs.plan.steps.some(step =>
      !step.if && step.run === 'node scripts/contracts/repo-docs-and-boundaries-contract.test.mjs'));
    const audio = jobs['linux-contracts'].steps.find(s =>
      s.run?.includes('bash platforms/linux/scripts/test-input-inventory.sh target/debug/openless-cli --audio'));
    assert.equal(audio?.if, "inputs.platform != 'linux-x11'");
    assert.ok(!audio['continue-on-error']);
    const acceptance = 'scripts/cicd/lib/acceptance/portable-storage.sh';
    const checkout = steps.findIndex(step => step.run?.includes('git submodule update --init --depth 1 -- services/cloud-sync'));
    const sync = steps.findIndex(step => step.run === `bash ${acceptance} --with-server`);
    assert.ok(checkout >= 0 && sync > checkout);
    for (const i of [checkout, sync]) assert.ok(!steps[i].if && !steps[i]['continue-on-error']);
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

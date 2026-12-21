import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import yaml from 'js-yaml';
import { REPO_ROOT } from '../../../scripts/cicd/lib/context.mjs';

const workflowsDir = join(REPO_ROOT, '.github', 'workflows');
const actionsDir = join(REPO_ROOT, '.github', 'actions');

const workflowFiles = readdirSync(workflowsDir)
  .filter((f) => f.endsWith('.yml'))
  .sort();
assert.deepEqual(
  workflowFiles,
  ['build.yml', 'ci.yml', 'distribute.yml', 'ios-dev-ipa.yml', 'linux-packages.yml', 'release.yml'],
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

  if (wfName === 'ios-dev-ipa.yml') {
    assert.deepEqual(Object.keys(doc.on).sort(), ['push', 'workflow_dispatch']);
    assert.deepEqual(doc.on.push.branches, ['design/mobile-ios-ui-baseline']);
    continue;
  }

  if (['ci.yml', 'build.yml', 'release.yml'].includes(wfName)) {
    const inputs = doc.on.workflow_dispatch.inputs;
    const choices = (inputs.platform ?? inputs.platforms).options;
    for (const paused of ['android', 'harmony']) {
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
      impact('--files', 'openless-all/android/rust/src/platform_profile.rs'),
    ]) {
      for (const platform of ['frontend', 'macos', 'windows', 'linux', 'ios', 'capsule']) {
        assert.equal(plan[platform], true, platform);
      }
      for (const platform of ['android', 'android_emulator', 'harmony']) {
        assert.equal(plan[platform], false, platform);
      }
    }
    for (const platform of ['android', 'harmony']) {
      const plan = impact('--files', `openless-all/${platform}/rust/src/lib.rs`);
      assert.ok(!Object.values(plan).includes(true), platform);
      assert.ok(!Object.hasOwn(jobs, platform), `${platform} routine CI job must stay removed`);
      assert.ok(!jobs['ci-gate'].needs.includes(platform), platform);
    }
    const iosPlan = impact('--files', 'openless-all/ios/App/HomeView.swift');
    assert.deepEqual(Object.keys(iosPlan).filter((key) => iosPlan[key] === true), ['ios']);
    const iosCorePlan = impact('--files', 'openless-all/ios/CoreHost/src/lib.rs');
    assert.equal(iosCorePlan.ios, true);
    assert.equal(iosCorePlan.macos, false);
    assert.ok(jobs['ci-gate'].needs.includes('linux-packages'));
    assert.equal(jobs['linux-packages'].uses, './.github/workflows/linux-packages.yml');
    assert.ok(Object.hasOwn(jobs.plan.outputs, 'ios'));
    assert.ok(Object.hasOwn(jobs, 'ios'));
    assert.equal(jobs.ios['runs-on'], 'xcode-27');
    assert.ok(jobs['ci-gate'].needs.includes('ios'));
    assert.ok(!Object.hasOwn(jobs, 'frontend-contracts'));
    for (const job of ['linux-contracts', 'core-tests', 'core-lints']) {
      assert.ok(Object.hasOwn(jobs, job), job);
      assert.ok(jobs['ci-gate'].needs.includes(job), job);
    }
    assert.doesNotMatch(raw, /\bneeds\.ios(?:-build)?\./);
    const harmonyCache = '${{ runner.temp }}/openless-harmony-cache';
    assert.equal(jobs.harmony.env?.OPENLESS_CACHE_ROOT, undefined,
      'runner context must not be used in job-level env');
    assert.ok(jobs.harmony.steps.some((step) =>
      step.run === 'echo "OPENLESS_CACHE_ROOT=$RUNNER_TEMP/openless-harmony-cache" >> "$GITHUB_ENV"'),
      'Harmony cache must be configured from the runner environment in a step');
    for (const step of jobs.harmony.steps.filter((step) => step.uses?.startsWith('actions/cache/'))) {
      assert.ok(
        step.with.path.split('\n').filter(Boolean).every((path) => path.startsWith(`${harmonyCache}/`)),
        'Harmony Rime cache must stay outside checkout on restore and save',
      );
    }
    const nativeBuild = readFileSync(
      join(REPO_ROOT, 'openless-all/harmony/scripts/build-harmony-app.sh'),
      'utf8',
    );
    assert.ok(nativeBuild.includes('export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$CACHE_ROOT/harmony/rust-target}"'));
    assert.ok(nativeBuild.includes('python3 "$APP_ROOT/scripts/build-mobile-rime.py" harmony'));
    assert.ok(
      nativeBuild.includes("Path(os.environ['CARGO_TARGET_DIR']) / 'aarch64-unknown-linux-ohos/release/libopenless_harmony_host.so'"),
      'Native HAP staging must use the actual outer Cargo target, not a hard-coded cache target',
    );
    assert.match(jobs['core-tests'].steps.find((step) => step.run?.includes('cargo test'))?.run ?? '', /-p openless-core -p openless-ask-host/);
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
  }

  for (const [jobId, job] of Object.entries(doc.jobs ?? {})) {
    const qualified = `${wfName}:${jobId}`;
    const hasWrite = Object.values(job.permissions ?? {}).includes('write');
    if (hasWrite) {
      assert.ok(
        WRITE_ALLOWED_JOBS.has(qualified),
        `Unexpected write permission granted to ${qualified}`,
      );
    }

      if (hasWrite) {
        for (const step of job.steps ?? []) {
          if (!step.uses) continue;
          assert.ok(
            step.uses.startsWith('actions/'),
            `Privileged job ${qualified} must only invoke official actions/* (got ${step.uses})`,
          );
          assert.notEqual(
            step.uses,
            './.github/actions/setup-node-deps',
            `Privileged job ${qualified} must not run npm install/ci lifecycle scripts`,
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

for (const actionName of readdirSync(actionsDir)) {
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

console.log('build-workflows-contract.test.mjs passed');

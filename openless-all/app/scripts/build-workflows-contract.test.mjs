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
const requiredWorkflowFiles = [
  'build.yml',
  'ci.yml',
  'distribute.yml',
  'ios-dev-ipa.yml',
  'linux-packages.yml',
  'release.yml',
];
const temporaryCompatibilityWorkflowFiles = ['android-apk.yml', 'release-tauri.yml'];
assert.deepEqual(
  workflowFiles.filter((f) => requiredWorkflowFiles.includes(f)),
  requiredWorkflowFiles,
  'Workflow topology must include the dedicated iOS development delivery entry point',
);
assert.deepEqual(
  workflowFiles.filter(
    (f) => !requiredWorkflowFiles.includes(f) && !temporaryCompatibilityWorkflowFiles.includes(f),
  ),
  [],
  'Workflow topology contains an unexpected workflow file',
);

for (const compatibilityName of temporaryCompatibilityWorkflowFiles) {
  const compatibilityDoc = yaml.load(
    readFileSync(join(workflowsDir, compatibilityName), 'utf8'),
  );
  assert.deepEqual(
    Object.keys(compatibilityDoc.on).sort(),
    ['workflow_dispatch'],
    `${compatibilityName} is a temporary dispatch-only compatibility entry point`,
  );
  assert.equal(
    compatibilityDoc.permissions?.contents,
    'read',
    `${compatibilityName} must not grant write permissions`,
  );
  assert.deepEqual(
    Object.keys(compatibilityDoc.permissions ?? {}).sort(),
    ['contents'],
    `${compatibilityName} must not grant any permission other than contents: read`,
  );

  const expectedJobs = compatibilityName === 'android-apk.yml'
    ? {
        android: {
          uses: './.github/workflows/build.yml',
          with: {
            platform: 'android',
            mode: 'fast',
            android_abis: 'all',
            smoke: false,
            source_ref: '${{ github.sha }}',
            release_signing: true,
          },
          secrets: 'inherit',
        },
      }
    : {
        macos: {
          uses: './.github/workflows/build.yml',
          with: { platform: 'macos', mode: 'fast', smoke: true },
          secrets: 'inherit',
        },
        windows: {
          uses: './.github/workflows/build.yml',
          with: { platform: 'windows', mode: 'fast', smoke: true },
          secrets: 'inherit',
        },
      };
  assert.deepEqual(
    compatibilityDoc.jobs,
    expectedJobs,
    `${compatibilityName} must preserve its bounded artifact-only delegation shape`,
  );

  for (const job of Object.values(expectedJobs)) {
    assert.equal(
      job.uses,
      './.github/workflows/build.yml',
      `${compatibilityName} must delegate to the unified build workflow`,
    );
  }
}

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

  // Inside reusable workflows, github.event_name inherits the caller's trigger
  // (e.g. 'push' or 'workflow_dispatch'), never 'workflow_call'.
  assert.doesNotMatch(
    raw,
    /github\.event_name\s*==\s*['"]workflow_call['"]/,
    `${wfName} must not check github.event_name == 'workflow_call' (use a workflow_call-only input instead)`,
  );

  if (wfName === 'ci.yml') {
    const { jobs } = doc;
    assert.ok(jobs['ci-gate'].needs.includes('linux-packages'));
    assert.equal(jobs['linux-packages'].uses, './.github/workflows/linux-packages.yml');
    assert.ok(!doc.on.workflow_dispatch.inputs.platform.options.includes('ios'));
    assert.ok(!Object.hasOwn(jobs.plan.outputs, 'ios'));
    for (const iosJob of ['ios', 'ios-build']) {
      assert.ok(!Object.hasOwn(jobs, iosJob));
      assert.ok(!jobs['ci-gate'].needs.includes(iosJob));
    }
    assert.doesNotMatch(raw, /\bneeds\.ios(?:-build)?\./);
  }

  if (wfName === 'build.yml') {
    assert.equal(doc.jobs.linux.uses, './.github/workflows/linux-packages.yml');
    assert.deepEqual(doc.on.schedule, [{ cron: '0 20 * * *' }]);
    assert.ok(doc.on.workflow_dispatch.inputs.platform.options.includes('ios'));
    assert.ok(Object.hasOwn(doc.jobs, 'ios'));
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
  const doc = yaml.load(readFileSync(actionPath, 'utf8'));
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

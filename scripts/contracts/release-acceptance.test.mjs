import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { Evaluator, Lexer, Parser, data } from '@actions/expressions';
import yaml from 'js-yaml';
import { REPO_ROOT } from '../cicd/lib/context.mjs';
import { findReleaseCandidate } from '../cicd/lib/release/candidate.mjs';
import { acceptRelease } from '../cicd/lib/release/acceptance.mjs';

const workflow = name => yaml.load(readFileSync(join(REPO_ROOT, '.github/workflows', name + '.yml'), 'utf8'));
const build = workflow('build');
const release = workflow('release');
const sha = 'a'.repeat(40);
const repository = 'Open-Less/openless';
const tag = 'v2.0.5-Beta.5-tauri';
const checks = ['verify-macos-dmg', 'verify-windows-install', 'verify-linux-install'];

function evaluate(expression, context) {
  if (typeof expression !== 'string') return String(expression);
  const text = expression.trim().replace(/^\$\{\{|\}\}$/g, '');
  const cancelled = { name: 'cancelled', minArgs: 0, maxArgs: 0, call: () => new data.BooleanData(false) };
  const tree = new Parser(new Lexer(text).lex().tokens, Object.keys(context), [cancelled]).parse();
  return new Evaluator(tree, JSON.parse(JSON.stringify(context), data.reviver),
    new Map([['cancelled', cancelled]])).evaluate().coerceString();
}

// Run the real plan, substituting only the runner's checkout SHA.
function plan(event, platform, options = {}) {
  const github = { event_name: event, ref: event === 'push' ? 'refs/tags/' + tag : 'refs/heads/beta', sha };
  const inputs = { platform, mode: 'fast', smoke: false, ...options };
  const step = build.jobs.plan.steps.find(s => s.id === 'resolve');
  const root = mkdtempSync(join(tmpdir(), 'release-plan-'));
  const output = join(root, 'output');
  try {
    const env = Object.fromEntries(Object.entries(step.env).map(([key, value]) =>
      [key, evaluate(value, { github, inputs, vars: {} })]));
    const result = spawnSync('bash', ['-ec', 'git() { [[ "$*" == "rev-parse HEAD" ]] && echo "$GITHUB_SHA"; }\n' + step.run], {
      encoding: 'utf8', cwd: REPO_ROOT, env: { ...process.env, ...env, GITHUB_OUTPUT: output,
        GITHUB_EVENT_NAME: event, GITHUB_REF: github.ref, GITHUB_SHA: sha },
    });
    assert.equal(result.status, 0, result.stderr + result.stdout);
    const values = Object.fromEntries(readFileSync(output, 'utf8').trim().split('\n').map(line => {
      const i = line.indexOf('=');
      return [line.slice(0, i), line.slice(i + 1)];
    }));
    const outputs = Object.fromEntries(Object.entries(build.jobs.plan.outputs).map(([key, value]) =>
      [key, evaluate(value, { github, inputs, steps: { resolve: { outputs: values } } })]));
    return { github, inputs, needs: { plan: { outputs, result: 'success' }, windows: { result: 'success' } } };
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

if (process.platform !== 'win32') {
  for (const event of ['push', 'workflow_dispatch']) {
    test(event + ' requires all fresh installer jobs for signed packages', () => {
      const { smoke, release_signing, mode } = release.jobs.packages.with;
      const ctx = event === 'push' ? plan(event, 'all', { smoke, release_signing, mode, source_ref: sha })
        : plan(event, 'release-candidate', { smoke: build.on.workflow_dispatch.inputs.smoke.default });
      assert.equal(ctx.needs.plan.outputs.mode, 'release');
      assert.equal(ctx.needs.plan.outputs.release_signing, 'true');
      assert.deepEqual(checks.map(id => evaluate(build.jobs[id].if, ctx)), ['true', 'true', 'true']);
    });
  }
}

test('neither automatic nor explicit reuse accepts a configuration marker', () => {
  const source = { id: 42, head_sha: sha, head_branch: 'beta', repository_id: 1, head_repository_id: 1 };
  const run = { ...source, path: '.github/workflows/build.yml', event: 'workflow_dispatch', status: 'completed',
    conclusion: 'success', run_attempt: 1, repository: { id: 1, full_name: repository }, head_repository: { id: 1 } };
  const artifacts = ['macos-aarch64', 'macos-x86_64', 'windows-x64', 'linux-x86_64', 'ios-arm64']
    .map((target, i) => ({ name: 'openless-' + target, id: i + 1, expired: false, workflow_run: source,
      size_in_bytes: 1024, digest: 'sha256:' + '1'.repeat(64) }));
  const marker = { ...artifacts[0], name: 'release-candidate-v1', id: 6 };
  function api(path) {
    if (path.endsWith('/runs/42')) return run;
    if (path.includes('/runs?')) return { workflow_runs: [run] };
    if (path.includes('/artifacts?name=')) return { artifacts: [marker] };
    return { artifacts: [...artifacts, marker] };
  }
  for (const requestedRun of ['', '42']) {
    assert.equal(findReleaseCandidate({ sha, tag, repository, requestedRun, api }), null);
  }
});

test('unverified manual reuse cannot reach publication', () => {
  const inputs = { reuse_run_id: '42' };
  const needs = { preflight: { result: 'success', outputs: { candidate_run: '', tag_sha: sha } },
    packages: { result: 'skipped' }, 'sign-promoted': { result: 'success' } };
  assert.equal(evaluate(release.jobs.publish.if, { inputs, needs }), 'false');
});

test('publication consumes the exact accepted IDs and pins the source SHA', () => {
  const { publish, packages } = release.jobs;
  const [download] = publish.steps.filter(step => step.uses?.startsWith('actions/download-artifact@'));
  const fresh = { result: 'success', outputs: { accepted_sha: sha, artifact_ids: '1,2,3,4' } };
  const preflight = { result: 'success', outputs: { tag_sha: sha, candidate_run: '', candidate_artifacts: '' } };
  const ctx = { inputs: {}, github: { run_id: 12 }, needs: { preflight, packages: fresh } };
  assert.equal(evaluate(packages.with.source_ref, ctx), sha);
  assert.equal(evaluate(packages.if, ctx), 'true');
  assert.equal(evaluate(publish.if, ctx), 'true');
  assert.equal(evaluate(download.with['run-id'], ctx), '12');
  assert.equal(evaluate(download.with['artifact-ids'], ctx), '1,2,3,4');
  for (const job of [publish, ...checks.map(id => build.jobs[id]), workflow('linux-packages').jobs.collect]) {
    const downloads = job.steps.filter(step => step.uses?.startsWith('actions/download-artifact@'));
    assert.equal(downloads.length, 1);
    assert.equal(downloads[0].with['digest-mismatch'], 'error');
    assert.ok(!downloads[0]['continue-on-error']);
  }
  for (const outputs of [{ ...fresh.outputs, accepted_sha: 'b'.repeat(40) }, { accepted_sha: sha }, {}]) {
    assert.equal(evaluate(publish.if, { ...ctx, needs: { preflight, packages: { ...fresh, outputs } } }), 'false');
  }
  for (const result of ['failure', 'cancelled', 'skipped']) {
    assert.equal(evaluate(publish.if, { ...ctx, needs: { preflight, packages: { ...fresh, result } } }), 'false');
  }
  ctx.inputs.reuse_run_id = '42';
  assert.equal(evaluate(packages.if, ctx), 'false');
  assert.equal(evaluate(publish.if, ctx), 'false');
  preflight.outputs.candidate_run = '42';
  ctx.needs.packages = { result: 'skipped' };
  assert.equal(evaluate(publish.if, ctx), 'false');
  preflight.outputs.candidate_artifacts = '5,6,7,8';
  assert.equal(evaluate(publish.if, ctx), 'true');
  assert.equal(evaluate(download.with['run-id'], ctx), '42');
  assert.equal(evaluate(download.with['artifact-ids'], ctx), '5,6,7,8');
  ctx.inputs = {};
  assert.equal(evaluate(publish.if, ctx), 'true');
});

if (process.platform !== 'win32') {
  test('partial repairs run only applicable installer checks and diagnostics stay manual', () => {
    for (const [platform, expected] of [
      ['macos', [checks[0]]], ['macos-aarch64', [checks[0]]], ['macos-x86_64', []],
      ['windows', [checks[1]]], ['linux', [checks[2]]],
    ]) {
      const ctx = plan('workflow_dispatch', platform, { mode: 'release', release_signing: true, source_ref: sha });
      assert.deepEqual(checks.filter(id => evaluate(build.jobs[id].if, ctx) === 'true'), expected);
      assert.equal(evaluate(build.jobs.accept.if, ctx), 'true');
      assert.equal(evaluate(build.jobs.accept.steps.at(-1).if, ctx), 'false');
      ctx.needs.windows.result = 'failure';
      assert.equal(evaluate(build.jobs[checks[1]].if, ctx), 'false');
    }
    for (const ctx of [plan('schedule', 'macos'), plan('workflow_dispatch', 'all'),
      plan('workflow_dispatch', 'macos', { warm_release_cache: true, smoke: true }),
      plan('pull_request', 'all', { smoke: true })]) {
      assert.deepEqual(checks.filter(id => evaluate(build.jobs[id].if, ctx) === 'true'), []);
      assert.notEqual(evaluate(build.jobs.accept.if, ctx), 'true');
    }
    const diagnostics = plan('workflow_dispatch', 'windows', { smoke: true });
    diagnostics.needs.windows.result = 'failure';
    assert.equal(evaluate(build.jobs[checks[1]].if, diagnostics), 'true');
    assert.throws(() => plan('workflow_dispatch', 'release-candidate', { warm_release_cache: true }), /cache warming off/);
  });

  test('explicit reuse fails before draft mutation for absent, mismatched or incomplete candidates', () => {
    const steps = release.jobs.preflight.steps;
    const guard = steps.find(step => step.env?.ACCEPTED);
    assert.ok(steps.indexOf(guard) < steps.findIndex(step => step.id === 'prep'));
    for (const [run_id, artifact_ids, status] of [['', '', 1], ['43', '1,2', 1], ['42', '', 1], ['42', '1,2', 0]]) {
      const ctx = { inputs: { reuse_run_id: '42' }, steps: { candidate: { outputs: { run_id, artifact_ids } } } };
      assert.equal(evaluate(guard.if, ctx), 'true');
      const env = Object.fromEntries(Object.entries(guard.env).map(([key, value]) => [key, evaluate(value, ctx)]));
      assert.equal(spawnSync('bash', ['-ec', guard.run], { env }).status, status);
    }
  });
}

test('signed acceptance fails closed on each planned job and package, including retries', () => {
  const gate = build.jobs.accept;
  const required = ['plan', 'macos', 'windows', 'linux', 'ios', ...checks];
  assert.deepEqual(gate.needs.toSorted(), required.toSorted());
  assert.equal(gate.steps.find(step => step.id === 'accept').env.BUILD_RESULTS, '${{ toJSON(needs) }}');
  assert.equal(gate.steps.at(-1).with.name, '${{ steps.accept.outputs.receipt }}');
  assert.ok(!gate.steps.at(-1)['continue-on-error']);
  for (const key of ['accepted_sha', 'artifact_ids']) {
    assert.equal(build.on.workflow_call.outputs[key].value, '${{ jobs.accept.outputs.' + key + ' }}');
    assert.equal(gate.outputs[key], '${{ steps.accept.outputs.' + key + ' }}');
  }
  const needs = Object.fromEntries(required.map(id => [id, { result: 'success' }]));
  const outputs = { source_sha: sha, release_tag: tag, cache_only: 'false', release_signing: 'true',
    mode: 'release', smoke: 'true' };
  needs.macos.outputs = { aarch64_id: '1', x86_64_id: '2' };
  needs.windows.outputs = { artifact_id: '3' };
  needs.linux.outputs = { artifact_id: '4' };
  needs.ios.outputs = { artifact_id: '5' };
  needs.plan.outputs = outputs;
  const artifacts = ['macos-aarch64', 'macos-x86_64', 'windows-x64', 'linux-x86_64', 'ios-arm64']
    .map((target, i) => ({ name: 'openless-' + target, id: i + 1, expired: false, workflow_run: { id: 42, head_sha: sha },
      size_in_bytes: 1024, digest: 'sha256:' + '1'.repeat(64) }));
  const accept = overrides => acceptRelease({ needs, artifacts, platform: 'all', sourceRef: sha,
    runId: 42, attempt: 1, ...overrides });
  const accepted = accept();
  assert.deepEqual(accepted.artifactIds, [1, 2, 3, 4, 5]);
  assert.deepEqual(accept({ platform: 'release-candidate' }), accepted);
  assert.notEqual(accept({ attempt: 2 }).receipt, accepted.receipt);
  assert.throws(() => accept({ runSha: 'b'.repeat(40) }), /invalid release artifacts/);
  assert.throws(() => accept({ runId: 43 }), /invalid release artifacts/);
  for (const id of required) {
    for (const result of ['skipped', 'failure', 'cancelled', '']) {
      assert.throws(() => accept({ needs: { ...needs, [id]: { ...needs[id], result } } }), /did not succeed/);
    }
  }
  for (const change of [{ source_sha: 'b'.repeat(40) }, { cache_only: 'true' }, { release_signing: 'false' },
    { mode: 'fast' }, { smoke: 'false' }]) {
    assert.throws(() => accept({ needs: { ...needs, plan: { result: 'success', outputs: { ...outputs, ...change } } } }),
      /signed release plan/);
  }
  for (const artifact of artifacts) {
    assert.throws(() => accept({ artifacts: artifacts.filter(item => item !== artifact) }), /invalid release artifacts/);
  }
  for (const original of artifacts) {
    const replaced = artifacts.map(asset => asset === original ? { ...asset, id: 99 } : asset);
    assert.throws(() => accept({ artifacts: replaced }), /artifact ID changed/);
  }
  needs.ios.result = 'skipped';
  outputs.release_tag = 'v2.0.5-tauri';
  assert.deepEqual(accept().artifactIds, [1, 2, 3, 4]);
  needs['verify-macos-dmg'].result = 'skipped';
  assert.throws(() => accept({ platform: 'macos' }), /verify-macos-dmg/);
  assert.deepEqual(accept({ platform: 'macos-x86_64' }).artifactIds, [2]);
  assert.deepEqual(accept({ platform: 'windows' }).artifactIds, [3]);
  assert.deepEqual(accept({ platform: 'linux' }).artifactIds, [4]);
});

test('unsigned Beta drafts cannot produce receipts for signed iOS reuse', () => {
  const issueReceipt = build.jobs.accept.steps.at(-1);
  const sign = build.jobs.ios.steps.find(s => s.run?.includes('sign-ios-device.py'));
  for (const [platform, full_beta, channel, reusable] of [
    ['all', false, 'beta', false], ['all', true, 'beta', true],
    ['release-candidate', false, 'beta', true], ['all', false, 'stable', true],
    ['windows', false, 'stable', false],
  ]) {
    const ctx = { inputs: { platform, full_beta }, needs: { plan: { outputs: { channel } } } };
    if (channel === 'beta') assert.equal(evaluate(sign.if, ctx), String(reusable));
    assert.equal(evaluate(issueReceipt.if, ctx), String(reusable), JSON.stringify(ctx));
  }
});

test('installers receive the exact uploaded packages in either matrix completion order', () => {
  const { jobs } = build;
  const linux = workflow('linux-packages');
  const upload = (job, id, matrix = {}) => {
    const step = job.steps.find(s => s.uses?.startsWith('actions/upload-artifact@') &&
      /^(openless-|linux-)/.test(s.with.name));
    assert.ok(step?.id);
    const steps = { [step.id]: { outputs: { 'artifact-id': id } } };
    // The runner omits empty outputs when combining matrix jobs.
    return Object.fromEntries(Object.entries(job.outputs).map(([key, expr]) =>
      [key, evaluate(expr, { steps, matrix })]).filter(([, value]) => value));
  };
  const download = (job, needs) => {
    const { with: inputs } = job.steps.find(s => s.uses?.startsWith('actions/download-artifact@'));
    assert.equal(inputs.name, undefined);
    assert.equal(inputs.pattern, undefined);
    return evaluate(inputs['artifact-ids'], { needs });
  };
  const apple = [upload(jobs.macos, '1', { arch: 'aarch64' }), upload(jobs.macos, '2', { arch: 'x86_64' })];
  for (const outputs of [{ ...apple[0], ...apple[1] }, { ...apple[1], ...apple[0] }]) {
    assert.deepEqual(outputs, { aarch64_id: '1', x86_64_id: '2' });
    assert.equal(download(jobs[checks[0]], { macos: { outputs } }), '1');
  }
  const windows = upload(jobs.windows, '3');
  assert.equal(windows.artifact_id, '3');
  assert.equal(download(jobs[checks[1]], { windows: { outputs: windows } }), '3');
  const packageIds = { ...upload(linux.jobs.package, '11', { format: 'deb' }),
    ...upload(linux.jobs.package, '12', { format: 'rpm' }) };
  assert.equal(download(linux.jobs.collect, { package: { outputs: packageIds } }), '11,12');
  const collect = { outputs: upload(linux.jobs.collect, '4') };
  const artifact_id = evaluate(linux.on.workflow_call.outputs.artifact_id.value, { jobs: { collect } });
  assert.equal(artifact_id, '4');
  assert.equal(download(jobs[checks[2]], { linux: { outputs: { artifact_id } } }), '4');
  assert.equal(upload(jobs.ios, '5').artifact_id, '5');
});

import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import test from 'node:test';
import { data, Evaluator, Lexer, Parser } from '@actions/expressions';
import yaml from 'js-yaml';
import { REPO_ROOT } from '../../../scripts/cicd/lib/context.mjs';

const readYaml = (path) => yaml.load(readFileSync(join(REPO_ROOT, '.github', path), 'utf8'));
const action = readYaml('actions/setup-android-gradle/action.yml');
const cache = action.runs.steps.find((step) => step.id === 'cache');
const android = (name) => readYaml(`workflows/${name}.yml`).jobs.android.steps;
const setup = (step) => step.uses === './.github/actions/setup-android-gradle';
const check = android('ci').find(setup);
const build = android('build');
const release = build.find(setup);
const apk = build.find((step) => step.id === 'apk');

function evaluate(expression, context) {
  const source = expression.trim().replace(/^\$\{\{(.*)\}\}$/s, '$1');
  const { tokens } = new Lexer(source).lex();
  const ast = new Parser(tokens, Object.keys(context), []).parse();
  return new Evaluator(ast, JSON.parse(JSON.stringify(context), data.reviver))
    .evaluate()
    .coerceString();
}

function cacheMode(
  step,
  { branch = 'beta', event = 'push', abi = 'x86_64', warm = true, signing = false } = {},
) {
  const github = { ref: 'refs/heads/' + branch, event_name: event };
  const needs = {
    plan: { outputs: { cache_only: String(warm), release_signing: String(signing) } },
  };
  const inputs = {
    'read-only': evaluate(step.with['read-only'], { github, needs, matrix: { abi } }),
  };
  const writable = evaluate(cache.env.WRITABLE, { github, inputs });
  const steps = { cache: { outputs: { writable } } };
  return action.runs.steps
    .filter((s) => s.uses?.startsWith('actions/cache') && evaluate(s.if, { steps }) === 'true')
    .map((s) => s.uses);
}

test('only trusted checks and x86_64 release warmups can save Gradle dependencies', () => {
  const read = ['actions/cache/restore@v5'];
  const write = ['actions/cache@v5'];
  assert.deepEqual(cacheMode(check, { event: 'pull_request' }), read);
  assert.deepEqual(cacheMode(check, { branch: 'feature' }), read);
  assert.deepEqual(cacheMode(release, { signing: true, warm: false }), read);
  assert.deepEqual(cacheMode(release, { signing: true }), read);
  assert.deepEqual(cacheMode(release, { warm: false }), read);
  assert.deepEqual(cacheMode(release, { abi: 'aarch64' }), read);
  assert.deepEqual(cacheMode(release, { branch: 'feature' }), read);
  for (const branch of ['main', 'beta']) {
    assert.deepEqual(cacheMode(check, { branch }), write);
    assert.deepEqual(cacheMode(release, { branch, event: 'workflow_dispatch' }), write);
  }
});

test('only an exact Gradle hit can skip the x86_64 warmup when Rust and Rime hit', () => {
  function shouldBuild(hit, abi = 'x86_64', warm = true) {
    const result = evaluate(action.outputs['cache-hit'].value, {
      steps: { restore: { outputs: {} }, maintain: { outputs: { 'cache-hit': hit } } },
    });
    const steps = {
      rust: { outputs: { 'cache-hit': 'true' } },
      'rime-cache': { outputs: { 'cache-hit': 'true' } },
      [release.id]: { outputs: { 'cache-hit': result } },
    };
    const needs = { plan: { outputs: { cache_only: String(warm) } } };
    return evaluate(apk.if, { needs, steps, matrix: { abi } });
  }
  assert.equal(shouldBuild(''), 'true');
  assert.equal(shouldBuild('false'), 'true'); // prefix fallback
  assert.equal(shouldBuild('true'), 'false');
  assert.equal(shouldBuild('false', 'aarch64'), 'false');
  assert.equal(shouldBuild('true', 'x86_64', false), 'true');
});

test(
  'Gradle snapshot keys track build inputs and prefer same-profile restores',
  {
    skip: process.platform === 'win32',
  },
  (t) => {
    const root = mkdtempSync(join(tmpdir(), 'openless-gradle-'));
    t.after(() => rmSync(root, { recursive: true, force: true }));
    const actionPath = join(root, '.github/actions/setup-android-gradle');
    const home = join(root, 'gradle');
    const output = join(root, 'outputs');
    function put(path, text) {
      mkdirSync(dirname(path), { recursive: true });
      writeFileSync(path, text);
    }
    for (const script of ['patch-android-shizuku-deps', 'copy-android-scaffolding']) {
      put(join(root, 'openless-all/android/scripts', script + '.mjs'), script);
    }

    function snapshot(step, { app = '1', cli = '2', tauri = '2', mirror = 'original' } = {}) {
      put(
        join(root, 'openless-all/app/package-lock.json'),
        JSON.stringify({
          version: app,
          packages: { 'node_modules/@tauri-apps/cli': { version: cli } },
        }),
      );
      put(
        join(root, 'openless-all/app/src-tauri/Cargo.lock'),
        `name = "openless"\nversion = "${app}"\nname = "tauri"\nversion = "${tauri}"\n`,
      );
      put(join(actionPath, 'mirror.init.gradle'), mirror);
      put(output, '');
      execFileSync('bash', ['-c', cache.run], {
        cwd: root,
        env: {
          PATH: process.env.PATH,
          RUNNER_OS: 'Linux',
          RUNNER_ARCH: 'X64',
          WRITABLE: 'true',
          CACHE_PROFILE: evaluate(cache.env.CACHE_PROFILE, { inputs: step.with }),
          GITHUB_ACTION_PATH: actionPath,
          GITHUB_OUTPUT: output,
          GRADLE_USER_HOME: home,
        },
      });
      assert.equal(readFileSync(join(home, 'init.d/openless-mirror.init.gradle'), 'utf8'), mirror);
      const raw = readFileSync(output, 'utf8');
      const key = raw.match(/^key=(.+)$/m)[1];
      const prefixes = raw.match(/restore-keys<<END_KEYS\n([\s\S]+?)\nEND_KEYS/)[1].split('\n');
      return { key, prefixes };
    }

    const prefix = ['gradle-android-v1', 'Linux', 'X64', ''].join('-');
    for (const [step, profile] of [
      [check, 'check'],
      [release, 'release'],
    ]) {
      const { key, prefixes } = snapshot(step);
      assert.deepEqual(prefixes, [prefix + profile + '-', prefix]);
      assert.ok(key.startsWith(prefixes[0]));
      assert.match(key.slice(prefixes[0].length), /^[0-9a-f]{64}$/);
    }
    const base = snapshot(check).key;
    assert.equal(snapshot(check, { app: '2' }).key, base);
    for (const change of [{ cli: '3' }, { tauri: '3' }, { mirror: 'updated' }]) {
      assert.notEqual(snapshot(check, change).key, base);
    }
    for (const step of action.runs.steps.filter((s) => s.uses?.startsWith('actions/cache'))) {
      assert.equal(step.with.key, '${{ steps.cache.outputs.key }}');
      assert.equal(step.with['restore-keys'], '${{ steps.cache.outputs.restore-keys }}');
    }
  },
);

import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, matchesGlob } from 'node:path';
import { pathToFileURL } from 'node:url';
import { test } from 'node:test';
import yaml from 'js-yaml';
import { Evaluator, Lexer, Parser, data } from '@actions/expressions';
import { IOS_ROOT, REPO_ROOT } from '../cicd/lib/context.mjs';
import { buildRustWorkspaceGraph } from '../cicd/lib/impact.mjs';

function readYaml(path) {
  return yaml.load(readFileSync(join(REPO_ROOT, '.github', path), 'utf8'));
}

const dev = readYaml('workflows/ios-dev-ipa.yml');
const ci = readYaml('workflows/ci.yml');

test('Dev IPA push paths cover shared iOS dependencies and toolchain inputs', () => {
  const graph = buildRustWorkspaceGraph(REPO_ROOT, { quiet: true });
  assert.ok(graph.available, 'Cargo metadata is required to verify iOS triggers');
  for (const path of [
    'apps/ios/RimeBridge/OLRimeSession.mm',
    ...[...graph.closureDirs.get('ios')].map(dir => dir + '/src/lib.rs'),
    '.cargo/config.toml',
    'rust-toolchain.toml',
    'version.json',
  ]) {
    assert.ok(dev.on.push.paths.some(pattern => matchesGlob(path, pattern)), `Dev IPA misses ${path}`);
  }
});

test('iOS workflow steps delegate SDK and LocalSpeech verification to the shared CLI', () => {
  for (const workflow of [ci, dev]) {
    const job = workflow.jobs.ios ?? workflow.jobs['ios-test'];
    const checks = job.steps.filter(step => step.run?.startsWith('node scripts/cicd/cli.mjs check ios'));
    assert.equal(checks.length, 1);
    assert.ok(!checks[0].if && !checks[0]['continue-on-error']);
    for (const step of job.steps) {
      assert.doesNotMatch(step.run ?? '', /check-catalyst-types\.sh|bootstrap-local-speech\.sh|swift test/);
    }
  }
  const build = dev.jobs['ios-device-build'];
  assert.equal(build.needs, 'ios-test');
  assert.ok(build.steps.some(step => step.run?.includes('shasum -a 256 -c SHA256SUMS.txt')));
  assert.ok(build.steps.some(step => step.uses?.startsWith('actions/upload-artifact@')));
  assert.ok(!build.steps.some(step => step.run?.includes('swift test')));
});

const cacheInputs = [
  '.vendor/librime/src/rime_api.h',
  'Resources/Rime/build/pinyin_simp.table.bin',
  'Resources/Licenses/librime-LICENSE.txt',
  'Resources/Licenses/boost-LICENSE.txt',
  'Frameworks/device/libOpenLessRime.a',
  '.build-tools/XcodeGen/.build/release/xcodegen',
  '.build-tools/XcodeGen/SettingPresets/base.yml',
  '.build/rime-host/install/lib/librime.dylib',
];

function runFixture(operation, restoredFiles, failingScript = '') {
  const root = mkdtempSync(join(tmpdir(), 'openless-ios-check-'));
  try {
    const ios = join(root, 'apps/ios');
    const bin = join(root, 'bin');
    mkdirSync(ios, { recursive: true });
    mkdirSync(bin);
    symlinkSync('/bin/sh', join(bin, 'sh'));
    cpSync(join(REPO_ROOT, 'scripts/cicd/lib'), join(root, 'scripts/cicd/lib'), { recursive: true });
    for (const input of restoredFiles) {
      const path = join(ios, input);
      mkdirSync(dirname(path), { recursive: true });
      writeFileSync(path, 'fixture');
    }
    for (const command of ['bash', 'brew', 'cargo', 'cmake', 'python3', 'swift']) {
      writeFileSync(join(bin, command), `#!/bin/sh
printf 'invoked: %s %s\n' "${command}" "$*"
if [ -n "$FAIL_SCRIPT" ] && [ "${command}" = bash ] && [ "$1" = "$FAIL_SCRIPT" ]; then exit 17; fi
`, { mode: 0o755 });
    }
    const platform = pathToFileURL(join(root, 'scripts/cicd/lib/platforms/ios.mjs')).href;
    const result = spawnSync(process.execPath, ['--input-type=module', '-e', `
      Object.defineProperty(process, 'platform', { value: 'darwin' });
      const { buildIos, checkIos } = await import(${JSON.stringify(platform)});
      ${operation};
    `], {
      cwd: root,
      env: { PATH: bin, OPENLESS_DERIVED_DATA: join(ios, 'derived'), FAIL_SCRIPT: failingScript },
      encoding: 'utf8',
    });
    return {
      status: result.status,
      log: result.stdout.split('\n').filter(line => line.startsWith('invoked: ')).join('\n'),
      stderr: result.stderr,
    };
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

test('cold and warm device builds run Rime composition before packaging', () => {
  for (const files of [[], cacheInputs, cacheInputs.slice(0, -1)]) {
    const result = runFixture('buildIos({ packageIpa: false })', files);
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.log, /invoked: bash scripts\/test-rime\.sh[\s\S]*invoked: bash scripts\/build\.sh device Release unsigned/);
    assert.equal(result.log.includes('scripts/build-rime.sh host'), files.length !== cacheInputs.length);
    assert.equal(result.log.includes('scripts/build-rime.sh device'), files.length === 0);
  }
  const failed = runFixture('buildIos({ packageIpa: false })', cacheInputs, 'scripts/test-rime.sh');
  assert.notEqual(failed.status, 0);
  assert.doesNotMatch(failed.log, /scripts\/build\.sh/);
});

test('the shared iOS check runs SDK, speech, Rime, and audio verification on both cache paths', () => {
  for (const files of [[], cacheInputs]) {
    const result = runFixture('checkIos({ skipCoreTests: true })', files);
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.log, /bootstrap-local-speech\.sh[\s\S]*check-catalyst-types\.sh --device/);
    assert.equal(result.log.match(/swift test --package-path apps\/ios\/Packages\/LocalSpeech/g)?.length, 1);
    assert.match(result.log, /swift test --package-path apps\/ios\/Packages\/OpenLessShared --no-parallel/);
    assert.match(result.log, /cargo test --manifest-path platforms\/ios-host\/Cargo\.toml/);
    assert.match(result.log, /cargo clippy --manifest-path platforms\/ios-host\/Cargo\.toml/);
    assert.doesNotMatch(result.log, /cargo (?:test|clippy) --manifest-path Cargo\.toml/);
    for (const script of ['test-rime', 'test-rime-vocabulary', 'test-predictions', 'test-audio', 'test-voice-runtime']) {
      assert.ok(result.log.includes(`invoked: bash scripts/${script}.sh`), script);
    }
    assert.equal(result.log.includes('scripts/build-rime.sh host'), files.length === 0);
    assert.doesNotMatch(result.log, /build-rime\.sh device/);
  }
  const full = runFixture('checkIos()', cacheInputs);
  assert.equal(full.status, 0, full.stderr);
  assert.match(full.log, /cargo test --manifest-path Cargo\.toml -p openless-core --lib --locked/);
  assert.match(full.log, /cargo clippy --manifest-path Cargo\.toml -p openless-core/);

  const failed = runFixture('checkIos()', cacheInputs, 'scripts/test-rime-vocabulary.sh');
  assert.notEqual(failed.status, 0);
  assert.doesNotMatch(failed.log, /scripts\/test-predictions\.sh/);
  assert.match(readFileSync(join(IOS_ROOT, 'scripts/test.sh'), 'utf8'), /node .*scripts\/cicd\/cli\.mjs.*check ios/);
});

test('host checks cannot publish an incomplete device dependency cache', () => {
  const action = readYaml('actions/cache-ios-native/action.yml');
  for (const job of [ci.jobs.ios, dev.jobs['ios-test']]) {
    const cache = job.steps.find(step => step.uses === './.github/actions/cache-ios-native');
    assert.equal(String(cache.with['include-device']), 'false');
  }
  const saveAllowed = action.runs.steps[0].env.SAVE_ALLOWED.trim().slice(3, -2);
  const expression = new Parser(new Lexer(saveAllowed).lex().tokens, ['github', 'inputs'], []).parse();
  for (const [event, ref, push, expected] of [
    ['pull_request', 'refs/pull/1/merge', 'false', 'false'],
    ['pull_request', 'refs/pull/1/merge', 'true', 'false'],
    ['push', 'refs/heads/main', 'false', 'true'],
    ['push', 'refs/heads/beta', 'false', 'true'],
    ['push', 'refs/heads/design/mobile-ios-ui-baseline', 'false', 'false'],
    ['push', 'refs/heads/design/mobile-ios-ui-baseline', 'true', 'true'],
    ['workflow_dispatch', 'refs/heads/other', 'false', 'true'],
  ]) {
    const context = JSON.parse(JSON.stringify({
      github: { event_name: event, ref },
      inputs: { 'save-on-push': push },
    }), data.reviver);
    assert.equal(new Evaluator(expression, context).evaluate().coerceString(), expected, `${event} ${ref}`);
  }
  const caches = action.runs.steps.filter(step => step.uses?.startsWith('actions/cache'));
  const hostCaches = caches.filter(step => step.with.key.includes('host-key'));
  const deviceCaches = caches.filter(step => step.with.key.includes('device-key'));
  for (const entries of [hostCaches, deviceCaches]) {
    assert.deepEqual(entries.map(step => step.uses), ['actions/cache/restore@v5', 'actions/cache@v5']);
    assert.equal(entries[0].with.path, entries[1].with.path);
  }
  assert.ok(deviceCaches.every(step => step.if.includes("inputs.include-device == 'true'")));
  const { run } = action.runs.steps[0];
  assert.match(run, /host-paths<<[\s\S]*apps\/ios\/\.build\/rime-host\/install/);
  assert.match(run, /device-paths<<[\s\S]*apps\/ios\/Frameworks\/device\/libOpenLessRime\.a/);

  const core = readYaml('actions/cache-ios-core/action.yml');
  const steps = dev.jobs['ios-device-build'].steps;
  const save = steps.find(step => step.uses === 'actions/cache/save@v5');
  assert.ok(core.outputs.paths?.value);
  assert.equal(save?.with?.path, '${{ steps.ios_core.outputs.paths }}');
  assert.ok(steps.indexOf(save) > steps.findIndex(step => step.run?.includes('shasum -a 256 -c SHA256SUMS.txt')));
});

test('Rime bootstrap can resume an interrupted checkout over restored headers', () => {
  const root = mkdtempSync(join(tmpdir(), 'openless-rime-bootstrap-'));
  try {
    const ios = join(root, 'ios');
    const bin = join(root, 'bin');
    const rime = join(ios, '.vendor/librime');
    mkdirSync(bin);
    mkdirSync(join(ios, 'scripts'), { recursive: true });
    mkdirSync(join(rime, '.git'), { recursive: true });
    mkdirSync(join(rime, 'src'));
    mkdirSync(join(ios, '.vendor/boost_1_85_0/boost'), { recursive: true });
    writeFileSync(join(rime, 'src/rime_api.h'), 'restored header');
    cpSync(join(IOS_ROOT, 'scripts/bootstrap.sh'), join(ios, 'scripts/bootstrap.sh'));
    symlinkSync('/usr/bin/dirname', join(bin, 'dirname'));
    symlinkSync('/bin/mkdir', join(bin, 'mkdir'));
    writeFileSync(join(bin, 'git'), `#!${process.execPath}
const { existsSync, mkdirSync, readFileSync, writeFileSync } = require('node:fs');
const { join } = require('node:path');
const [option, directory, command, ...args] = process.argv.slice(2);
const git = join(directory, '.git');
if (option === 'init') {
  mkdirSync(git, { recursive: true });
  process.exit(0);
}
const remote = join(git, 'origin');
const head = join(git, 'HEAD-FIXTURE');
const fetched = join(git, 'FETCH-FIXTURE');
if (command === 'remote' && args[0] === 'get-url') process.exit(existsSync(remote) ? 0 : 1);
if (command === 'remote' && args[0] === 'add') writeFileSync(remote, args.at(-1));
if (command === 'cat-file') process.exit(existsSync(fetched) ? 0 : 1);
if (command === 'fetch') {
  if (!existsSync(remote)) process.exit(2);
  writeFileSync(fetched, args.at(-1));
}
if (command === 'rev-parse') {
  if (!existsSync(head)) process.exit(1);
  console.log(readFileSync(head, 'utf8'));
}
if (command === 'checkout') {
  if (!args.includes('--force') && existsSync(join(directory, 'src/rime_api.h'))) process.exit(3);
  if (args.includes('--force') && existsSync(head)) process.exit(4);
  writeFileSync(head, args.at(-1));
}
`, { mode: 0o755 });
    for (let attempt = 0; attempt < 2; attempt += 1) {
      const result = spawnSync('/bin/bash', [join(ios, 'scripts/bootstrap.sh'), '--rime-only'], {
        cwd: ios,
        env: { PATH: bin },
        encoding: 'utf8',
      });
      assert.equal(result.status, 0, result.stderr);
    }
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { cpSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { Evaluator, Lexer, Parser, data } from '@actions/expressions';
import yaml from 'js-yaml';
import { IOS_ROOT, REPO_ROOT, resolvePythonCommand } from '../cicd/lib/context.mjs';

const script = 'apps/ios/scripts/test-simulator.py';
const project = yaml.load(readFileSync(join(IOS_ROOT, 'project.yml'), 'utf8'));
const workflow = yaml.load(readFileSync(join(REPO_ROOT, '.github/workflows/ios-dev-ipa.yml'), 'utf8'));

test('only an explicit Dev IPA dispatch adds the simulator smoke tests after the normal checks', () => {
  const input = workflow.on.workflow_dispatch.inputs.simulator_smoke;
  assert.equal(input.type, 'boolean');
  assert.equal(input.default, false);
  const { steps } = workflow.jobs['ios-test'];
  const smoke = steps.find(step => step.run === 'python3 ' + script);
  assert.ok(smoke && !smoke['continue-on-error']);
  const checks = steps.find(step => step.run === 'node scripts/cicd/cli.mjs check ios');
  assert.ok(checks && !checks.if && !checks['continue-on-error'] && steps.indexOf(checks) < steps.indexOf(smoke));
  const expr = new Parser(new Lexer(smoke.if).lex().tokens, ['github', 'inputs'], []).parse();
  for (const [event, enabled, expected] of [
    ['push', true, false], ['workflow_dispatch', false, false], ['workflow_dispatch', true, true],
  ]) {
    const context = JSON.parse(JSON.stringify({
      github: { event_name: event }, inputs: { simulator_smoke: enabled },
    }), data.reviver);
    assert.equal(new Evaluator(expr, context).evaluate().coerceString(), String(expected));
  }
});

const py = resolvePythonCommand();
const python = execFileSync(py.command, [...py.prefixArgs, '-c', 'import sys; print(sys.executable)'], { encoding: 'utf8' }).trim();
const id = '731E0001-5432-4123-81A2-613F80000890';
const runtime = 'com.apple.CoreSimulator.SimRuntime.iOS-27-1';
const cases = [
  'EndToEndVoiceAndSenseVoiceTests/testCoreBridgeRetriesInitializationAfterStorageBecomesAvailable',
  'EndToEndVoiceAndSenseVoiceTests/testLiveCoreHostVocabularyGroupsCreateSwitchAndKeyboardSnapshot',
  'EndToEndVoiceAndSenseVoiceTests/testLiveCoreHostCorrectionSyncAndColdVoiceRecordIngestion',
  'EndToEndVoiceAndSenseVoiceTests/testCancellingDuringHostProbePreventsCaptureAndHandoff',
  'IOSPermissionLayerTests/testOnDemandAudioControllerNeverPretendsAuthorizedWhenUndeterminedOrDenied',
  'OpenLessUITests/testAccountSettingsDockVisibilityAfterFastSwipeBack',
];
const passed = cases.map(name => ({ nodeType: 'Test Case', nodeIdentifier: name + '()', result: 'Passed' }));

const root = mkdtempSync(join(tmpdir(), 'openless-ios-smoke-'));
after(() => rmSync(root, { recursive: true, force: true }));
cpSync(join(REPO_ROOT, script), join(root, script));
const log = join(root, 'commands');
for (const cmd of ['node', 'xcrun', 'xcodebuild']) {
  writeFileSync(join(root, cmd), `#!/bin/sh
printf '%s' "${cmd}" >> "$LOG"
printf '|%s' "$@" >> "$LOG"
printf '\\n' >> "$LOG"
if [ "$FAIL" = signal ] && [ "${cmd}" = xcodebuild ]; then kill -TERM "$PPID"; fi
if [ "$FAIL" = "${cmd}" ] || [ "$FAIL" = "$1" ] || [ "$FAIL" = "$2" ]; then exit 19; fi
case "$1 $2" in
  "simctl list") printf '%s' "$RUNTIMES" ;;
  "simctl create") printf '%s' "$DEVICE" ;;
  "xcresulttool get") printf '%s' "$RESULT" ;;
esac
`, { mode: 0o755 });
}

function run({ tests = passed, fail = '', device = id, installed = true } = {}) {
  writeFileSync(log, '');
  const result = spawnSync(python, [script], {
    cwd: root, encoding: 'utf8', env: {
      PATH: root, TMPDIR: root, LOG: log, FAIL: fail, DEVICE: device, IOS_SIMULATOR_ID: 'booted',
      RUNTIMES: JSON.stringify({ runtimes: [
        { identifier: runtime, version: '27.1', isAvailable: installed },
        { identifier: 'com.apple.CoreSimulator.SimRuntime.iOS-28-0', version: '28.0', isAvailable: false },
        { identifier: 'com.apple.CoreSimulator.SimRuntime.tvOS-28-0', version: '28.0', isAvailable: true },
      ] }),
      RESULT: JSON.stringify({ testNodes: [{ nodeType: 'Test Plan', children: tests }] }),
    },
  });
  assert.ifError(result.error);
  const commands = readFileSync(log, 'utf8').trim().split('\n').map(line => line.split('|'));
  const build = commands.find(([command]) => command === 'xcodebuild');
  if (build) assert.ok(!existsSync(build[build.indexOf('-derivedDataPath') + 1]));
  return { ...result, commands, build };
}

test('the smoke plan runs both scheme targets on only its new simulator and reads the matching result', () => {
  const { status, stderr, commands, build } = run();
  assert.equal(status, 0, stderr);
  const value = key => build[build.indexOf(key) + 1];
  const targets = project.schemes[value('-scheme')].test.targets;
  assert.ok(targets.includes('OpenLessAppTests') && targets.includes('OpenLessUITests'));
  const expected = cases.map(name => {
    const target = name.startsWith('OpenLessUITests/') ? 'OpenLessUITests' : 'OpenLessAppTests';
    return `-only-testing:${target}/${name}`;
  });
  assert.deepEqual(build.filter(arg => arg.startsWith('-only-testing:')).sort(), expected.sort());
  assert.equal(value('-destination'), 'platform=iOS Simulator,id=' + id);
  assert.equal(value('-parallel-testing-enabled'), 'NO');
  assert.equal(value('-testLanguage'), 'en');
  assert.ok(build.includes('test') && build.includes('CODE_SIGN_IDENTITY=-') && !build.includes('-allowProvisioningUpdates'));
  assert.deepEqual(commands.find(([cmd]) => cmd === 'node').slice(0, 7),
    ['node', 'scripts/cicd/cli.mjs', 'ios', '--target', 'simulator', '--mode', 'debug']);
  const sim = commands.filter(([, action]) => action === 'simctl');
  assert.deepEqual(sim[0], ['xcrun', 'simctl', 'list', 'runtimes', '--json']);
  assert.equal(sim[1][2], 'create');
  assert.deepEqual(sim[1].slice(-2), ['iPhone 15 Pro', runtime]);
  assert.deepEqual(sim.slice(2), [
    ['xcrun', 'simctl', 'bootstatus', id, '-b'], ['xcrun', 'simctl', 'shutdown', id], ['xcrun', 'simctl', 'delete', id],
  ]);
  assert.deepEqual(commands.find(([, action]) => action === 'xcresulttool'),
    ['xcrun', 'xcresulttool', 'get', 'test-results', 'tests', '--path', value('-resultBundlePath')]);
});

for (const [scenario, tests] of [
  ['empty', []],
  ['missing UI', passed.slice(0, -1)],
  ['substituted', [...passed.slice(1), { ...passed[0], nodeIdentifier: 'SomethingElse/testOther()' }]],
  ['duplicate', [...passed, passed[0]]],
  ['skipped', [{ ...passed[0], result: 'Skipped' }, ...passed.slice(1)]],
  ['failed', [{ ...passed[0], result: 'Failed' }, ...passed.slice(1)]],
]) {
  test(`a successful build cannot hide ${scenario} results`, () => {
    const { status, commands } = run({ tests });
    assert.notEqual(status, 0);
    assert.deepEqual(commands.at(-1), ['xcrun', 'simctl', 'delete', id]);
  });
}

for (const options of [{ installed: false }, { fail: 'node' }, { fail: 'create' }, { device: 'booted' }, { device: 'unavailable' }]) {
  test(`no simulator is touched after setup fails with ${JSON.stringify(options)}`, () => {
    const { status, commands, build } = run(options);
    assert.notEqual(status, 0);
    assert.equal(build, undefined);
    assert.ok(!commands.some(([, , op]) => ['bootstatus', 'shutdown', 'delete'].includes(op)));
  });
}

for (const fail of ['bootstatus', 'xcodebuild', 'signal', 'xcresulttool', 'shutdown', 'delete']) {
  test(`propagate ${fail} failure and attempt deletion of only the owned simulator`, () => {
    const { status, commands } = run({ fail });
    assert.notEqual(status, 0, fail);
    assert.deepEqual(commands.at(-1), ['xcrun', 'simctl', 'delete', id]);
  });
}

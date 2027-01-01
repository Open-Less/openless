#!/usr/bin/env node
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { existsSync, lstatSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { REPO_ROOT, runCommand } from '../context.mjs';
import { buildLocal } from '../platforms/local.mjs';

const [mode, parent = tmpdir()] = process.argv.slice(2);
if (!['doctor', 'gpui', 'cancel'].includes(mode)) {
  throw new Error('Usage: verify-desktop.mjs doctor | gpui [evidence-parent] | cancel [evidence-parent]');
}
const metadata = JSON.parse(runCommand('cargo', [
  'metadata', '--locked', '--offline', '--no-deps', '--format-version', '1',
], { capture: true }).stdout);
assert.equal(realpathSync(metadata.workspace_root), realpathSync(REPO_ROOT));
const desktop = process.platform === 'linux' ? 'openless-linux-desktop' : 'openless-desktop';
for (const [pkg, target] of [['openless-ui', 'overlay_reentrancy'], [desktop, 'openless']]) {
  const owner = metadata.packages.find(p => p.name === pkg);
  assert.ok(owner?.targets.some(t => t.name === target), 'Missing Cargo target ' + target);
  console.log(owner.name, owner.version, target);
}
if (mode === 'doctor') process.exit(0);

const proof = mkdtempSync(join(resolve(parent), 'openless-proof-'));
console.log('Evidence', proof);
const home = mkdtempSync(join(tmpdir(), 'openless-home-'));
const env = { ...process.env };
for (const name of Object.keys(env)) {
  if (name.startsWith('OPENLESS_') || name === 'CARGO_BUILD_TARGET') delete env[name];
}
if (process.platform === 'linux') {
  delete env.WAYLAND_DISPLAY;
  delete env.ZED_HEADLESS;
}
const target = resolve(process.env.OPENLESS_VERIFY_TARGET_DIR || join(REPO_ROOT, 'target/verify-openless'));
env.CARGO_TARGET_DIR = target;
env.CARGO_PROFILE_DEV_DEBUG ??= '0';
env.CARGO_PROFILE_TEST_DEBUG ??= '0';

function drive(executable, args, name, profile = home) {
  const command = [executable, ...args];
  const result = spawnSync(executable, args, {
    cwd: REPO_ROOT, timeout: 120000, encoding: 'utf8',
    env: { ...env, HOME: profile, CFFIXED_USER_HOME: profile, USERPROFILE: profile, APPDATA: profile, LOCALAPPDATA: profile,
      TMPDIR: profile, TEMP: profile, TMP: profile, OPENLESS_NO_GLOBAL_HOTKEYS: '1',
      XDG_CONFIG_HOME: join(profile, '.config'), XDG_CACHE_HOME: join(profile, '.cache'),
      XDG_DATA_HOME: join(profile, '.local', 'share'), XDG_RUNTIME_DIR: profile },
  });
  const record = { command, status: result.status, signal: result.signal,
    error: result.error?.message, stdout: result.stdout, stderr: result.stderr };
  writeFileSync(join(proof, name + '.json'), JSON.stringify(record, null, 2) + '\n');
  assert.equal(result.status, 0, result.error?.message ?? result.stderr);
  return result.stdout;
}

try {
  if (mode === 'gpui') {
    const build = runCommand('cargo', ['test', '--locked', '--package', 'openless-ui',
      '--test', 'overlay_reentrancy', '--no-run', '--message-format=json-render-diagnostics'],
    { env, capture: true });
    const binary = build.stdout.trim().split('\n').map(line => JSON.parse(line))
      .find(msg => msg.target?.name === 'overlay_reentrancy' && msg.executable);
    assert.ok(binary, 'GPUI test binary missing');
    const output = drive(binary.executable, [], 'gpui');
    for (const group of ['component gallery', 'vocabulary', 'Styles 760x520', 'Styles 1000x700',
      'Styles 1240x740', 'microphone', 'shared GPUI controls', 'guarded sign-in', 'local appearance']) {
      assert.ok(output.split('\n').some(line => line.startsWith('PASS ' + group)), 'Missing ' + group);
    }
    process.stdout.write(output);
  } else {
    assert.ok(['darwin', 'win32'].includes(process.platform), 'Use the Linux ctl tests on Linux');
    assert.ok(target.endsWith('verify-openless'), 'Use a separate verify-openless target for the app');
    const id = randomUUID();
    env.OPENLESS_APP_DIR_NAME = 'OpenLess Verify ' + id;
    env.OPENLESS_BUNDLE_ID = 'com.openless.verify.' + id;
    const { binaryPath } = buildLocal({ env });
    const identities = [env.OPENLESS_BUNDLE_ID];
    for (const option of ['--cancel', '--cancel-dictation']) {
      // A lock left by the first spelling proves nothing about the second.
      const profile = mkdtempSync(join(home, 'case-'));
      const support = process.platform === 'darwin' ? join(profile, 'Library/Application Support') : profile;
      const dir = join(support, env.OPENLESS_APP_DIR_NAME, process.platform === 'win32' ? 'Data' : '');
      assert.ok(!existsSync(dir));
      drive(binaryPath, [option], option.slice(2), profile);
      assert.ok(lstatSync(join(dir, 'desktop.lock'), { throwIfNoEntry: false })?.isFile(),
        option + ' did not reach the instance lock');
      identities.push(dir);
      if (process.platform === 'darwin') {
        assert.ok(!existsSync('/tmp/' + env.OPENLESS_BUNDLE_ID.replace(/[.-]/g, '_') + '_si.sock'));
      }
    }
    writeFileSync(join(proof, 'identity.txt'), identities.join('\n') + '\n');
  }
} finally {
  rmSync(home, { recursive: true, force: true });
}
writeFileSync(join(proof, 'passed.txt'), mode + ' passed, fixture removed\n');
console.log('PASS', mode, proof);

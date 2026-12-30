import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import yaml from 'js-yaml';

const repo = fileURLToPath(new URL('../../', import.meta.url));
const fixture = 'platforms/linux/scripts/test-real-gtk-field.sh';

test('Linux Host Contracts invokes the GTK fixture', () => {
  const workflow = yaml.load(readFileSync(join(repo, '.github/workflows/ci.yml'), 'utf8'));
  const steps = workflow.jobs['linux-contracts'].steps.filter(step =>
    step.run?.includes(`bash ${fixture} "$RUNNER_TEMP"`));
  assert.equal(steps.length, 1);
  assert.equal(steps[0].if, "inputs.platform != 'linux-x11'");
  assert.ok(!steps[0]['continue-on-error']);
});

function fixtureDouble() {
  const assert = require('node:assert/strict');
  const { spawnSync } = require('node:child_process');
  const { appendFileSync, readFileSync, statSync } = require('node:fs');
  const { createServer } = require('node:net');
  const { basename, dirname, join } = require('node:path');

  const [program, ...args] = process.argv.slice(2);
  const root = dirname(__filename);
  const scenario = readFileSync(join(root, 'scenario'), 'utf8');
  const trace = join(root, 'trace');
  const log = (event) => appendFileSync(trace, event + '\n');
  const hold = () => {
    setInterval(() => {}, 1000);
    process.on('SIGTERM', () => {
      log(`stopped:${program}`);
      process.exit(0);
    });
    log(`waiting:${program}`);
  };

  log(program);
  if (program === 'cargo') {
    assert.deepEqual(args.slice(-4), ['--test', 'native_adapters_contract', '--no-run', '--message-format=json']);
    if (scenario === 'missing-artifact') return;
    console.log(JSON.stringify({
      reason: 'compiler-artifact',
      target: { name: 'native_adapters_contract', kind: ['test'] },
      executable: join(root, 'bin', 'test binary'),
    }));
    return;
  }
  if (program === 'dbus-run-session') {
    assert.equal(args[0], '--');
    assert.equal(basename(dirname(process.env.HOME)).startsWith('openless-gtk.'), true);
    assert.equal(dirname(process.env.HOME), dirname(process.env.XDG_RUNTIME_DIR));
    assert.equal(statSync(process.env.XDG_RUNTIME_DIR).mode & 0o777, 0o700);
    assert.equal(process.env.DBUS_SYSTEM_BUS_ADDRESS, `unix:path=${process.env.XDG_RUNTIME_DIR}/no-system-bus`);
    for (const name of ['DISPLAY', 'WAYLAND_DISPLAY', 'AT_SPI_BUS_ADDRESS', 'DBUS_SESSION_BUS_ADDRESS', 'SWAYSOCK']) {
      assert.equal(process.env[name], undefined, name);
    }
    const child = spawnSync(args[1], args.slice(2), {
      env: { ...process.env, DBUS_SESSION_BUS_ADDRESS: 'test-session' },
      stdio: 'inherit',
    });
    process.exit(child.status ?? 1);
  }
  assert.equal(process.env.DBUS_SESSION_BUS_ADDRESS, 'test-session');
  assert.equal(process.env.DISPLAY, undefined);
  assert.equal(process.env.GDK_BACKEND, 'wayland');
  if (program === 'sway') {
    assert.equal(process.env.WLR_BACKENDS, 'headless');
    assert.equal(process.env.WLR_RENDERER, 'pixman');
    assert.equal(process.env.WLR_LIBINPUT_NO_DEVICES, '1');
    assert.match(readFileSync(args[1], 'utf8'), /^xwayland disable$/m);
    if (scenario === 'no-compositor') {
      console.error('fixture compositor failed');
      process.exit(3);
    }
    hold();
    process.chdir(process.env.XDG_RUNTIME_DIR);
    createServer().listen('wayland-1');
    return;
  }
  assert.equal(process.env.WAYLAND_DISPLAY, 'wayland-1');
  if (program === 'wtype') {
    assert.deepEqual(args, ['-s', '60000']);
    hold();
  } else if (program === 'gdbus') {
    const call = args[args.indexOf('--method') + 1];
    if (call === 'org.freedesktop.DBus.Properties.Set') {
      assert.deepEqual(args.slice(-3), ['org.a11y.Status', 'IsEnabled', '<true>']);
      if (scenario === 'no-accessibility') {
        console.error('private accessibility bus failed');
        process.exit(4);
      }
    } else if (call === 'org.openless.RealTextProbe.Ready') {
      const events = readFileSync(trace, 'utf8').split('\n');
      const ready = ['wtype', 'gtk-probe'].every((child) => events.includes(`waiting:${child}`));
      console.log(ready ? '(true,)' : '(false,)');
    } else if (call === 'org.a11y.Bus.GetAddress') {
      console.log("('test-accessibility-bus',)");
    } else {
      assert.equal(call, 'org.a11y.atspi.Registry.GetRegisteredEvents');
      assert.equal(args[args.indexOf('--address') + 1], 'test-accessibility-bus');
    }
  } else if (program === 'gtk-probe') {
    if (scenario === 'probe-exits') {
      console.error('fixture widget failed');
      process.exit(5);
    }
    hold();
  } else {
    assert.equal(program, 'test binary');
    assert.deepEqual(args, ['--ignored', '--exact', 'real_gtk_field', '--test-threads=1', '--format=pretty', '--show-output']);
    assert.equal(process.env.OPENLESS_REAL_TEXT_PROBE, '1');
    if (scenario === 'zero-tests') {
      console.log('test result: ok. 0 passed; 0 failed; 0 ignored');
    } else if (scenario === 'failed-test') {
      console.log('test real_gtk_field ... FAILED');
      process.exit(6);
    } else {
      console.log('test real_gtk_field ... ok');
    }
  }
}

function shellQuote(value) {
  return "'" + value.replaceAll("'", "'\"'\"'") + "'";
}

function runFixture(scenario) {
  const root = mkdtempSync(join(tmpdir(), 'openless-gtk-contract-'));
  try {
    const bin = join(root, 'bin');
    const runnerTemp = join(root, 'runner temp');
    mkdirSync(bin);
    mkdirSync(runnerTemp);
    writeFileSync(join(root, 'scenario'), scenario);
    writeFileSync(join(root, 'trace'), '');
    writeFileSync(join(root, 'double.cjs'), `(${fixtureDouble})();\n`);
    const command = `exec ${shellQuote(process.execPath)} ${shellQuote(join(root, 'double.cjs'))}`;
    const python = spawnSync('sh', ['-c', 'command -v python3'], { encoding: 'utf8' });
    assert.equal(python.status, 0, python.stderr);
    for (const name of ['cargo', 'dbus-run-session', 'sway', 'wtype', 'gdbus', 'test binary']) {
      const missingWidget = scenario === 'no-widget' && name === 'gdbus'
        ? 'case "$*" in *org.openless.RealTextProbe.Ready) echo "(false,)"; exit;; esac\n'
        : '';
      writeFileSync(join(bin, name), `#!/bin/sh\n${missingWidget}${command} ${shellQuote(name)} "$@"\n`, { mode: 0o700 });
    }
    writeFileSync(join(bin, 'python3'),
      `#!/bin/sh\nif [ "$1" = "-c" ]; then exec ${shellQuote(python.stdout.trim())} "$@"; fi\n${command} gtk-probe "$@"\n`,
      { mode: 0o700 });
    // Keep the missing-widget readiness check quick without changing the fixture's bounds.
    if (scenario === 'no-widget') {
      writeFileSync(join(bin, 'sleep'), '#!/bin/sh\nexec /bin/sleep .01\n', { mode: 0o700 });
    }
    const result = spawnSync('bash', [resolve(repo, fixture), runnerTemp], {
      cwd: repo,
      encoding: 'utf8',
      timeout: 30_000,
      env: {
        ...process.env,
        PATH: `${bin}:${process.env.PATH}`,
        DISPLAY: ':host',
        WAYLAND_DISPLAY: 'host-wayland',
        AT_SPI_BUS_ADDRESS: 'test-external-a11y',
        DBUS_SESSION_BUS_ADDRESS: 'test-external-session',
        DBUS_SYSTEM_BUS_ADDRESS: 'test-external-system',
        SWAYSOCK: 'host-sway',
      },
    });
    assert.ifError(result.error);
    assert.deepEqual(readdirSync(runnerTemp), [], result.stdout + result.stderr);
    const trace = readFileSync(join(root, 'trace'), 'utf8').trim().split('\n');
    return { ...result, trace, output: result.stdout + result.stderr };
  } finally {
    rmSync(root, { force: true, recursive: true });
  }
}

for (const [scenario, status, diagnostic, started, stopped] of [
  ['passed', 0, /test real_gtk_field \.\.\. ok/, true, ['gtk-probe', 'sway', 'wtype']],
  ['missing-artifact', 1, /one native_adapters_contract executable/, false, []],
  ['no-compositor', 1, /fixture compositor failed/, false, []],
  ['no-accessibility', 4, /private accessibility bus failed/, false, ['sway']],
  ['probe-exits', 1, /fixture widget failed/, false, ['sway']],
  ['no-widget', 1, /GTK fixture did not gain focus/, false, ['sway']],
  ['zero-tests', 1, /real_gtk_field did not report success/, true, ['gtk-probe', 'sway', 'wtype']],
  ['failed-test', 6, /test real_gtk_field \.\.\. FAILED/, true, ['gtk-probe', 'sway', 'wtype']],
]) {
  test(`GTK acceptance fixture handles ${scenario}`, { skip: process.platform === 'win32' }, () => {
    const result = runFixture(scenario);
    assert.equal(result.status, status, result.output);
    assert.match(result.output, diagnostic);
    assert.equal(result.trace.includes('test binary'), started);
    const startedChildren = result.trace
      .filter((event) => event.startsWith('waiting:')).map((event) => event.slice(8));
    const stoppedChildren = result.trace
      .filter((event) => event.startsWith('stopped:')).map((event) => event.slice(8));
    assert.deepEqual(stoppedChildren.sort(), startedChildren.sort(), result.trace.join('\n'));
    for (const child of stopped) assert.ok(stoppedChildren.includes(child), result.trace.join('\n'));
  });
}

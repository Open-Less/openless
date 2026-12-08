import assert from 'node:assert/strict';
import {
  mkdtempSync,
  mkdirSync,
  writeFileSync,
  copyFileSync,
  chmodSync,
  rmSync,
  readFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import vm from 'node:vm';

const root = new URL('../../../', import.meta.url);
const load = (path) => readFileSync(new URL(path, root), 'utf8');
const temporary = mkdtempSync(join(tmpdir(), 'openless-launcher-'));
try {
  mkdirSync(join(temporary, 'usr/bin'), { recursive: true });
  mkdirSync(join(temporary, 'usr/lib/openless'), { recursive: true });
  mkdirSync(join(temporary, 'usr/share/openless'), { recursive: true });
  const launcher = join(temporary, 'usr/bin/openless');
  copyFileSync(new URL('openless-all/linux/scripts/openless', root), launcher);
  chmodSync(launcher, 0o755);
  writeFileSync(join(temporary, 'usr/share/openless/version'), 'OpenLess test-234\n');
  for (const frontend of ['qt', 'gtk']) {
    const path = join(temporary, `usr/lib/openless/openless-${frontend}`);
    writeFileSync(
      path,
      `#!/usr/bin/env bash\nprintf '${frontend}'; printf ' <%s>' "$@"; printf '\\n'\n`,
    );
    chmodSync(path, 0o755);
  }
  const webMock = join(temporary, 'usr/lib/openless/openless-linux-web');
  writeFileSync(
    webMock,
    `#!/usr/bin/env bash\nprintf 'web'; printf ' <%s>' "$@"; printf '\\n'\n`,
  );
  chmodSync(webMock, 0o755);
  // Explicit Bash invocation also works on Windows with Git Bash installed.
  const run = (args = []) => {
    const result = spawnSync('bash', [launcher.replaceAll('\\', '/'), ...args], { encoding: 'utf8' });
    assert.equal(result.status, args.includes('--frontend=other') || args.includes('--bad') ||
      (args.length === 1 && args[0] === '--frontend') ? 2 : 0,
    result.error?.message ?? result.stderr);
    return result;
  };
  assert.equal(run().stdout.trim(), 'qt <>');
  assert.equal(run(['--frontend=gtk', '--minimized']).stdout.trim(), 'gtk <--minimized>');
  assert.equal(run(['--minimized', '--frontend', 'gtk']).stdout.trim(), 'gtk <--minimized>');
  assert.equal(run(['--frontend=qt']).status, 0);
  assert.equal(run(['--frontend=auto']).stdout.trim(), 'qt <>');
  assert.equal(run(['--headless']).stdout.trim(), 'web <--headless>');
  assert.equal(run(['ctl', 'status']).stdout.trim(), 'web <--ctl> <status>');
  assert.equal(run(['cli', 'dictate', '--copy']).stdout.trim(), 'web <--ctl> <dictate> <--copy>');
  assert.equal(run(['--frontend=other']).status, 2);
  assert.equal(run(['--frontend']).status, 2);
  assert.equal(run(['--bad']).status, 2);
  assert.equal(run(['--version']).stdout.trim(), 'OpenLess test-234');
  assert.match(run(['--help']).stdout, /Default frontend: qt/);
  // Fallback from missing qt binary to gtk automatically
  rmSync(join(temporary, 'usr/lib/openless/openless-qt'));
  assert.equal(run().stdout.trim(), 'gtk <>');
  assert.equal(run(['--frontend=auto']).stdout.trim(), 'gtk <>');
  // CLI-only release: no installed UI shell, and no display/session required.
  rmSync(join(temporary, 'usr/lib/openless/openless-gtk'));
  for (const args of [[], ['--frontend=auto'], ['--frontend=qt'], ['--frontend=gtk']]) {
    const result = run(args);
    assert.equal(result.status, 0, result.stderr);
    assert.equal(result.stdout.trim(), 'web <--headless>');
    assert.match(result.stderr, /CLI-only mode/);
  }
  assert.equal(run(['ctl', 'events', '--json']).stdout.trim(), 'web <--ctl> <events> <--json>');
  assert.equal(run(['--frontend=other']).status, 2);

  // Exercise the shared injected bridge itself, including a read-only browser
  // Clipboard object. Direct native copy must survive a failed optional shim.
  const header = load('openless-all/linux/shared/web_host_bridge.h');
  const source = header.match(/R"OPENLESS\(([\s\S]*?)\)OPENLESS"/)[1];
  const messages = [];
  const window = { addEventListener() {}, __openlessEngine: 'webkitgtk' };
  const clipboard = Object.freeze({ writeText() {} });
  const timers = [];
  const requests = [];
  const context = {
    window,
    navigator: { clipboard },
    document: { readyState: 'complete', documentElement: { dataset: {} } },
    alert: (message) => messages.push(message),
    // Model the browser event loop without running readiness synchronously.
    setTimeout: (callback, delay) => { timers.push({ callback, delay }); },
    fetch: (url, options) => {
      requests.push({ url, ...JSON.parse(options.body) });
      // A pending keyring probe must not block bridge setup or native copy.
      return new Promise(() => {});
    },
    console,
  };
  vm.runInNewContext(source, context);
  assert.equal(requests.length, 0);
  assert.equal(timers.length, 1);
  assert.equal(timers[0].delay, 0);
  timers[0].callback();
  assert.equal(requests[0].url, '/api/invoke');
  assert.equal(requests[0].command, 'desktop_ready');
  await window.__openlessCopyText('history text 中文');
  window.__openlessSetInputRegions([]);
  assert.deepEqual(messages, ['openless-copy:history text 中文', 'openless-input-regions:[]']);
  assert.equal(context.document.documentElement.dataset.olEngine, 'webkitgtk');

  // Document-start injection waits for DOM readiness, also fire-and-forget.
  let domReady;
  requests.length = 0;
  timers.length = 0;
  context.document.readyState = 'loading';
  context.document.addEventListener = (name, callback, options) => {
    assert.equal(name, 'DOMContentLoaded');
    assert.equal(options.once, true);
    domReady = callback;
  };
  vm.runInNewContext(source, context);
  assert.equal(timers.length, 0);
  assert.equal(requests.length, 0);
  domReady();
  assert.equal(requests[0].command, 'desktop_ready');

  // Rejected readiness requests are swallowed instead of becoming unhandled.
  context.fetch = () => Promise.reject(new Error('keyring unavailable'));
  domReady();
  await new Promise(setImmediate);

  const qt = load('openless-all/linux/qt/src/main.cpp');
  const gtk = load('openless-all/linux/gtk/src/main.cpp');
  for (const host of [qt, gtk]) {
    assert.ok(host.includes('/openless.lock'));
    assert.ok(host.includes('/openless-host.sock'));
    assert.ok(host.includes('kOpenlessWebHostScript'));
  }
  assert.match(qt, /XShapeCombineRectangles/);
  assert.match(gtk, /gdk_surface_set_input_region/);
  console.log('Linux dual-frontend launcher, shared native copy and input-region contracts passed');
} finally {
  rmSync(temporary, { recursive: true, force: true });
}

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';
const read = name => readFileSync(new URL('../../harmony/entry/src/main/ets/' + name, import.meta.url), 'utf8');
const code = ts.transpileModule(read('data/LoginSession.ets').replace(/^import.*\n/gm, ''), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText;
const tick = async () => { for (let i = 0; i < 5; i++) await new Promise(r => setImmediate(r)); };
const flow = () => ({ flowId: 'real-flow-id', userCode: 'ABCD-EFGH',
  verificationUri: 'https://github.com/login/device', intervalSecs: 5, expiresInSecs: 600 });
function process(vault = { pending: null }, overrides = {}) {
  let now = 1000000, next = 0;
  const timers = new Map(), storage = new Map(), calls = [];
  const Api = {
    githubDeviceFlowStart: async () => { calls.push('persist'); vault.pending = { ...flow(), expiresAt: now + 600000 }; return flow(); },
    githubDeviceFlowResume: async () => {
      calls.push('resume');
      if (!vault.pending) return null;
      if (vault.pending.expiresAt <= now) { vault.pending = null; return null; }
      return { ...vault.pending, expiresInSecs: Math.floor((vault.pending.expiresAt - now) / 1000) };
    },
    githubDeviceFlowPoll: async () => { calls.push('poll'); vault.pending = null; return { kind: 'authorized', login: 'fixture-user' }; },
    githubDeviceFlowCancel: async () => { calls.push('cancel'); vault.pending = null; },
    copyText: async () => calls.push('copy'),
    openExternalUrl: async () => calls.push('browser'),
    ...overrides,
  };
  const exports = {};
  vm.runInNewContext(code, { exports, Api,
    AppStorage: { get: k => storage.get(k), setOrCreate: (k, v) => storage.set(k, v) },
    Date: class extends Date { static now() { return now; } },
    setTimeout: (cb, delay) => { const id = ++next; timers.set(id, { cb, delay }); return id; },
    clearTimeout: id => timers.delete(id),
  });
  return { session: exports.LoginSession, Api, storage, timers, calls, vault,
    snapshot: () => storage.get('githubLogin'),
    advance: ms => { now += ms; },
    async fire() {
      const [id, entry] = timers.entries().next().value;
      timers.delete(id); now += entry.delay; entry.cb(); await tick(); return entry.delay;
    },
  };
}

test('durable start displays code without browser or clipboard side effects; a killed process restores polling', async () => {
  const vault = { pending: null };
  const killed = process(vault);
  await killed.session.start();
  assert.deepEqual(killed.calls, ['persist']);
  assert.match(killed.snapshot().message, /先复制授权码/);
  assert.equal(killed.snapshot().code, 'ABCD-EFGH');
  assert.equal(killed.timers.size, 1);
  // No JS/static/timer state from killed is reused in the new VM.
  const cold = process(vault);
  await cold.session.resume();
  await cold.session.resume(); // entering account and foreground are idempotent
  assert.equal(cold.timers.size, 1);
  assert.equal(cold.snapshot().busy, true);
  assert.equal(cold.snapshot().code, 'ABCD-EFGH');
  assert.equal(cold.snapshot().uri, 'https://github.com/login/device');
  assert.equal(await cold.fire(), 5000);
  assert.equal(cold.snapshot().login, 'fixture-user');
  assert.equal(cold.snapshot().busy, false);
  assert.equal(cold.snapshot().code, '');
  assert.equal(vault.pending, null);
  assert.equal(cold.timers.size, 0);
  assert.deepEqual(cold.calls, ['resume', 'poll']);
});

test('expiry and manual cancellation remove the durable session and cannot be restored', async () => {
  for (const expire of [false, true]) {
    const p = process(); await p.session.start();
    if (expire) { p.advance(600001); await p.fire(); }
    else await p.session.cancel();
    assert.equal(p.vault.pending, null);
    assert.equal(p.timers.size, 0);
    assert.equal(p.snapshot().code, '');
    const cold = process(p.vault); await cold.session.resume();
    assert.equal(cold.timers.size, 0);
    assert.equal(cold.calls.includes('poll'), false);
  }
});

test('slow_down, temporary network failure and duplicate foreground requests keep one loop and retain pending credentials', async () => {
  const p = process(); await p.session.start();
  p.Api.githubDeviceFlowPoll = async () => ({ kind: 'slowDown' });
  await p.fire();
  assert.equal([...p.timers.values()][0].delay, 10000);
  p.Api.githubDeviceFlowPoll = async () => { throw new Error('offline'); };
  await p.fire();
  assert.notEqual(p.vault.pending, null);
  assert.equal(p.timers.size, 1);
  await Promise.all([p.session.resume(), p.session.resume()]);
  assert.equal(p.timers.size, 1);
  await p.session.cancel();
});

test('cancel while start is awaiting persistence never launches browser and clears late-created flow', async () => {
  let release;
  const p = process(undefined, { githubDeviceFlowStart: () => new Promise(resolve => { release = resolve; }) });
  const starting = p.session.start();
  await p.session.cancel();
  release(flow()); await starting;
  assert.equal(p.calls.includes('browser'), false);
  assert.equal(p.timers.size, 0);
  assert.equal(p.snapshot().busy, false);
});

test('failed secure persistence never opens browser; failed cancel is visible and retryable', async () => {
  const p = process(undefined, { githubDeviceFlowStart: async () => { throw new Error('vault failed'); } });
  await p.session.start();
  assert.equal(p.calls.includes('browser'), false);
  assert.equal(p.snapshot().busy, false);
  assert.match(p.snapshot().message, /登录准备失败/);
  const q = process(); await q.session.start();
  q.Api.githubDeviceFlowCancel = async () => { throw new Error('locked'); };
  await assert.rejects(q.session.cancel());
  assert.match(q.snapshot().message, /取消登录未能保存/);
  q.Api.githubDeviceFlowCancel = async () => { q.vault.pending = null; };
  await q.session.cancel();
  assert.equal(q.vault.pending, null);
});

test('actual Harmony bridge awaits vault persistence and saves token before pending cleanup', async () => {
  const bridgeCode = ts.transpileModule(read('HarmonyApi.ets').replace(/^import.*\n/gm, ''), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;
  let changes = [{ account: 'github_pending_device_flow', value: 'private-vault-record' }];
  let release, settled = false;
  const writes = [], exports = {};
  vm.runInNewContext(bridgeCode, { exports, console, VoiceClient: class {},
    nativeHost: { invokeAsync: async command => {
      if (command === '__credential_writes') return JSON.stringify({ ok: true, value: changes });
      if (command === '__ack_credential_writes') { changes = []; return JSON.stringify({ ok: true }); }
      if (command === '__revision_snapshot') return JSON.stringify({ ok: true, value: {} });
      return JSON.stringify({ ok: true, value: flow() });
    } },
    publishVoiceConfiguration: async () => assert.fail('OAuth must not depend on unrelated voice publication'),
  });
  const api = new exports.HarmonyApi();
  api.persistCredential = async args => { writes.push(args.account); await new Promise(resolve => { release = resolve; }); };
  const starting = api.invokeAsync('github_device_flow_start', '{}').then(value => { settled = true; return value; });
  await tick();
  assert.equal(settled, false, 'caller cannot open browser before Asset.add resolves');
  release(); assert.equal(JSON.parse(await starting).ok, true);
  changes = [{ account: 'github_pending_device_flow', value: null }, { account: 'marketplace.github_token', value: 'secret-token' }];
  writes.length = 0;
  api.persistCredential = async args => { writes.push(args.account); };
  assert.equal(JSON.parse(await api.invokeAsync('github_device_flow_poll', '{}')).ok, true);
  assert.deepEqual(writes, ['marketplace.github_token', 'github_pending_device_flow']);
});

test('cold restore follows secure hydration; foreground and page entry restore but page teardown never cancels', () => {
  const index = read('pages/Index.ets');
  assert.ok(index.indexOf('await Api.bridgeOf().restoreCredentials()') < index.indexOf('LoginSession.resume()'));
  assert.match(read('components/AppShell.ets'), /else LoginSession.resume\(\)/);
  for (const [file, component] of [['pages/SettingsPage.ets', 'SettingsPage'], ['pages/LibraryPages.ets', 'StylePage']]) {
    const source = read(file).slice(read(file).indexOf('export struct ' + component));
    const teardown = source.slice(source.indexOf('  aboutToDisappear()'), source.indexOf('\n  private ', source.indexOf('  aboutToDisappear()')));
    assert.doesNotMatch(teardown, /cancelLogin|LoginSession.cancel/);
    assert.match(source, /LoginSession.resume\(\)/);
  }
});

// Run with compiled ImeActorController.js as argv[2]; no device/native library required.
const assert = require('node:assert/strict');
const { ImeActorController } = require(process.argv[2]);
function deferred() { let resolve; const promise = new Promise(r => { resolve = r; }); return { promise, resolve }; }
function fake(gate) {
  const calls = [];
  return { calls,
    async create(config) { calls.push(['create', config]); if (gate) await gate.promise; return '18446744073709551615'; },
    async dispatch(handle, frame) { calls.push(['dispatch', handle, frame]); return '{"ok":true,"response":"opaque"}'; },
    async destroy(handle) { calls.push(['destroy', handle]); return '{"ok":true}'; }
  };
}
(async () => {
  const disabled = new ImeActorController(() => { throw Error('never instantiate'); });
  await assert.rejects(disabled.create('{}'), /disabled/);
  await assert.rejects(disabled.dispatchJson('{}'), /disabled/);
  await assert.rejects(disabled.destroy(), /disabled/);
  const native = fake(); const b = new ImeActorController(() => native, true);
  await assert.rejects(b.dispatchJson('{}'), /lifecycle/);
  assert.equal(await b.create('{"dataset":"1","replica":"2"}'), '18446744073709551615');
  await assert.rejects(b.create('{}'), /lifecycle/);
  const frame = '{"version":1,"request":"1","command":{"command":"clear_rejections"}}';
  assert.equal(await b.dispatchJson(frame), '{"ok":true,"response":"opaque"}');
  assert.equal(native.calls[1][2], frame);
  const close = b.destroy(); assert.equal(b.destroy(), close); await close;
  await assert.rejects(b.dispatchJson('{}'), /lifecycle/);
  assert.equal(native.calls.filter(c => c[0] === 'destroy').length, 1);

  const gate = deferred(); const n = fake(gate); const q = new ImeActorController(() => n, true);
  const created = q.create('{}'); await Promise.resolve();
  const work = Array.from({length:31}, (_, i) => q.dispatchJson(String(i)));
  await assert.rejects(q.dispatchJson('over budget'), /busy/);
  const other = new ImeActorController(() => fake(), true);
  await other.create('{}'); await other.destroy(); // independent instance progresses
  const terminal = q.destroy(); await assert.rejects(q.dispatchJson('late'), /lifecycle/);
  assert.equal(n.calls.length, 1); gate.resolve();
  await created; await Promise.all(work); await terminal;
  assert.equal(n.calls[32][0], 'destroy');
  assert.deepEqual(n.calls.slice(1,32).map(c => c[2]), Array.from({length:31}, (_, i) => String(i)));

  const failing = new ImeActorController(() => ({
    async create() { throw Error('create failed'); },
    async dispatch() { assert.fail('must not dispatch'); },
    async destroy() { assert.fail('no handle'); }
  }), true);
  await assert.rejects(failing.create('{}'), /create failed/);
  await assert.rejects(failing.dispatchJson('{}'), /lifecycle/); await failing.destroy();

  let attempts = 0;
  const retry = new ImeActorController(() => ({
    async create() { return '1'; },
    async dispatch() { assert.fail('closed'); },
    async destroy(handle) { assert.equal(handle, '1'); if (++attempts === 1) throw Error('queue unavailable'); return '{"ok":true}'; }
  }), true);
  await retry.create('{}'); await assert.rejects(retry.destroy(), /queue unavailable/);
  await assert.rejects(retry.dispatchJson('late'), /lifecycle/); await retry.destroy();
  assert.equal(attempts, 2);

  const limited = new ImeActorController(() => fake(), true);
  await assert.rejects(limited.create('x'.repeat(257)), /limit/);
  await limited.create('{}');
  await assert.rejects(limited.dispatchJson('\0'), /limit/);
  await assert.rejects(limited.dispatchJson('界'.repeat(6*1024*1024)), /limit/);
  await limited.destroy();
  console.log('IME ArkTS-controller contracts: PASS (disabled, lifecycle, FIFO, budget, isolation, destroy, failure, UTF-8/NUL)');
})().catch(error => { console.error(error); process.exitCode = 1; });

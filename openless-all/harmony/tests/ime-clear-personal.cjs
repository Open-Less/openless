'use strict';
/*
 * Regression: clearPersonal must not claim success on failure.
 * Failure signals (based on the production command/event path in
 * ImeLiveController.ts and InputSession.ets `clearActorPersonal` ->
 * `live.clearPersonal()`):
 *   - an event named `rank32_persistence_failure`
 *   - an event named `rejected`
 *   - an event carrying `ok:false`
 *   - the outer native reply carrying `ok:false` (call() throws)
 * Each must show the retry hint, never the success hint, and must keep
 * the touch samples. The normal path (all four clears acknowledged)
 * is unchanged: success hint shown, samples dropped, nothing new
 * (no flush_personal / personal_dir) is dispatched.
 *
 * Loads the REAL production ImeLiveController (transpiled with the
 * TypeScript compiler from NODE_PATH, same harness as
 * ime-digit-phrase.cjs) against a mock native actor. Simulated data
 * only: no clipboard, recording, or personal data is touched.
 *
 * Run with TypeScript on the module path:
 *        node tests/ime-clear-personal.cjs
 */
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const ts = require('typescript');

const root = path.resolve(__dirname, '..');
const ctrlPath = path.join(root, 'entry/src/main/ets/imeactor/ImeLiveController.ts');
const SUCCESS_HINT = '已清除本地实验会话学习与校准';
const FAILURE_HINT = '清除本地学习失败，请重试';
const EXPECTED_ORDER = ['clear_touch_calibration', 'clear_rejections', 'delete_all_learning', 'reset_symbol_frequency'];

function loadProduction(file, stubs) {
  const source = fs.readFileSync(file, 'utf8');
  const out = ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2020, module: ts.ModuleKind.CommonJS },
    reportDiagnostics: true,
  });
  const errors = (out.diagnostics || []).filter(d => d.category === ts.DiagnosticCategory.Error);
  assert.equal(errors.length, 0, 'transpile errors in ' + file + ': ' +
    errors.map(e => ts.flattenDiagnosticMessageText(e.messageText, '\n')).join('; '));
  const mod = { exports: {} };
  const localRequire = (id) => {
    if (stubs && Object.prototype.hasOwnProperty.call(stubs, id)) return stubs[id];
    throw new Error('unexpected import ' + id + ' from ' + file);
  };
  new Function('module', 'exports', 'require', out.outputText)(mod, mod.exports, localRequire);
  return mod.exports;
}

// Real dependency modules (no logic copied): same loading as ime-digit-phrase.cjs.
const policy = loadProduction(path.join(root, 'entry/src/main/ets/inputmethod/FrontendPolicy.ts'), {});
const nativePinyin = loadProduction(path.join(root, 'entry/src/main/ets/inputmethod/NativePinyin.ts'), {});
const ctrl = loadProduction(ctrlPath, {
  '../inputmethod/FrontendPolicy': policy,
  '../inputmethod/NativePinyin': nativePinyin,
});
const { ImeLiveController } = ctrl;
assert.equal(typeof ImeLiveController, 'function', 'production ImeLiveController must load');

/* Mock native actor. `behaviour(cmdName)` returns one of:
 *   { events: [...] }        -> outer ok:true with those wire events (default: [])
 *   { outerOkFalse: true }   -> outer { ok:false } (call() throws)
 * Every dispatched command name is recorded in order. */
function makeEnv(behaviour) {
  const commands = [];
  const renders = [];
  const native = async (op, handle, payload) => {
    if (op === 'dispatch' || op === 'dispatch_revoked') {
      const cmd = JSON.parse(payload).command || {};
      commands.push(cmd.command);
      const b = behaviour(cmd.command) || {};
      if (b.outerOkFalse) return JSON.stringify({ ok: false, error: 'simulated_outer_failure' });
      return JSON.stringify({ ok: true, response: JSON.stringify({ events: b.events || [] }) });
    }
    return JSON.stringify({ ok: true });
  };
  const port = {
    capture: async () => ({
      state: {
        editor: 'e1', document_revision: 'd1', selection: { start: 0, end: 0 },
        field: 'normal', verified: true, composing_region: false, document: '',
      },
      before: '', after: '',
    }),
    execute: async () => ({ outcome: 'applied', replaced: '', snapshot: undefined }),
    backspace: async () => {},
  };
  const controller = new ImeLiveController(
    native, port, async () => [],
    (raw, rows, hint) => { renders.push({ raw, rows, hint }); },
    () => {}, false, false, false, {}, () => {}, undefined, async () => [],
  );
  // `samples` is TS-private only; in the transpiled JS it is a plain field.
  controller.samples = [{ key: 'a', point: { x: 1, y: 2 } }];
  return { controller, commands, renders };
}

const tick = () => new Promise(res => setImmediate(res));
async function flush(n = 40) { for (let i = 0; i < n; i++) await tick(); }
const hints = (env) => env.renders.map(r => r.hint);

let passed = 0, failed = 0;
function check(name, fn) {
  return Promise.resolve().then(fn).then(
    () => { passed++; console.log('PASS ' + name); },
    (e) => { failed++; console.log('FAIL ' + name + ': ' + (e && e.message || e)); });
}

async function runClear(behaviour) {
  const env = makeEnv(behaviour);
  env.controller.clearPersonal();
  await flush();
  return env;
}

function assertFailure(env, dispatched) {
  assert.ok(hints(env).includes(FAILURE_HINT),
    'failure hint must be shown, hints=' + JSON.stringify(hints(env)));
  assert.ok(!hints(env).includes(SUCCESS_HINT),
    'success hint must never be shown on failure, hints=' + JSON.stringify(hints(env)));
  assert.equal(env.controller.samples.length, 1, 'touch samples must be kept on failure (retryable)');
  assert.deepEqual(env.commands, dispatched,
    'dispatched commands must stop at the failed clear (no flush_personal/personal_dir), got ' +
    JSON.stringify(env.commands));
}

async function main() {
  await check('prediction dictionary keeps valid scalar boundaries and drops invalid rows before cap', async () => {
    const { controller } = makeEnv(() => ({}));
    const before = '𠀀'.repeat(128);
    controller.capture = async () => ({ before });
    controller.predictor = async () => ['', '  ', before + '字', before, ...Array(16).fill('预报'), '变化'];
    let dictionary;
    controller.command = async body => { dictionary = body.dictionary; return { events: [] }; };
    await controller.predict();
    assert.deepEqual(dictionary, [before, '预报', '变化'].map((next, i) => ({ left: before, next, weight: 1000 - i })));
    controller.predictor = async () => ['', before + '字'];
    await controller.predict();
    assert.deepEqual(dictionary, []);
  });
  for (const queued of [true, false]) await check('core fallback with settings queued ' + (queued ? 'before' : 'during') + ' lookup', async () => {
    const { controller, renders, commands } = makeEnv(name => name === 'predict_next'
      ? { events: [{ event: 'predicted', candidates: [{ text: '晚上' }] }] } : {});
    controller.capture = async () => ({ before: '今天' });
    let finish;
    controller.predictor = () => new Promise(resolve => { finish = resolve; });
    controller.enqueue(() => controller.predict());
    if (!queued) await tick();
    controller.configureUx(true, false, false);
    await flush(4);
    const completed = commands.slice();
    if (finish) finish(['迟到']);
    await controller.tail;
    await tick();
    assert.equal(Boolean(finish), !queued);
    assert.deepEqual(completed, ['predict_next', 'configure_ux']);
    assert.deepEqual(commands, completed);
    assert.deepEqual(renders.map(r => r.rows.map(row => row.text)), [['晚上']]);
  });
  for (const action of ['input', 'close']) await check('pending predictor yields to ' + action, async () => {
    const { controller, commands } = makeEnv(() => ({}));
    controller.capture = async () => ({ before: '今天', state: { document_revision: '1' } });
    let finish;
    controller.predictor = () => new Promise(resolve => { finish = resolve; });
    controller.editDraft = async (_, text) => { controller.raw = text; };
    controller.query = async () => {};
    controller.enqueue(() => controller.predict());
    await tick();
    assert.equal(typeof finish, 'function');
    if (action === 'input') controller.input('n'); else controller.close();
    let drained = false;
    const drainedQueue = controller.tail.then(() => { drained = true; });
    await flush(4);
    const beforeResult = drained;
    finish(['晚上']);
    await drainedQueue;
    assert.ok(beforeResult, 'queue waited for optional model');
    if (action === 'input') assert.equal(controller.raw, 'n');
    assert.ok(!commands.includes('predict_next'));
  });
  for (const phase of ['idle', 'outcome_unknown']) await check('late core prediction preserves draft: ' + phase, async () => {
    const { controller, renders } = makeEnv(() => ({}));
    controller.capture = async () => ({ before: '' });
    let respond;
    controller.native = () => new Promise(resolve => { respond = resolve; });
    const pending = controller.predict();
    await tick();
    controller.sequence++;
    controller.raw = 'ni';
    controller.revision = '9';
    controller.scope = 'new';
    const events = [{ event: 'state', phase, scope: 'old', snapshot: { revision: '8', raw: { text: '' } } },
      { event: 'predicted', candidates: [{ text: '晚上' }] }];
    respond(JSON.stringify({ ok: true, response: JSON.stringify({ events }) }));
    await pending;
    assert.equal(controller.raw, 'ni');
    assert.equal(controller.revision, '9');
    assert.equal(controller.scope, 'new');
    assert.equal(controller.blocked, phase === 'outcome_unknown');
    assert.deepEqual(renders, []);
  });
  for (const field of ['sequence', 'focus']) await check('discard delayed prediction after ' + field + ' changes', async () => {
    const { controller, commands, renders } = makeEnv(() => ({}));
    controller.capture = async () => ({ before: '今天' });
    let finish;
    controller.predictor = () => new Promise(resolve => { finish = resolve; });
    const pending = controller.predict();
    await tick();
    controller[field]++;
    finish(['晚上']);
    await pending;
    assert.deepEqual(commands, []);
    assert.deepEqual(renders, []);
  });
  await check('optional prediction failure preserves core suggestions', async () => {
    const { controller, renders } = makeEnv(() => ({ events: [{ event: 'predicted', candidates: [{ text: '晚上' }] }] }));
    controller.capture = async () => ({ before: '今天' });
    controller.predictor = async () => { throw Error('unavailable'); };
    await controller.predict();
    assert.equal(renders[0].rows[0].text, '晚上');
  });
  for (const scenario of ['disabled', 'prediction', 'stale', 'replaced', 'unknown', 'valid']) {
    await check('candidate preference: ' + scenario, async () => {
      const { controller: c, commands } = makeEnv(() => ({}));
      c.learning = scenario !== 'disabled';
      c.revision = '8';
      const row = { id: scenario === 'prediction' ? 'prediction' : '1', text: '你', revision: '8' };
      c.rows = [row];
      const presentation = { ...row };
      if (scenario === 'stale') presentation.revision = '7';
      c.candidateAction(presentation, scenario === 'unknown' ? 'other' : 'pin');
      if (scenario === 'replaced') c.rows = [{ ...row, text: '妳' }];
      await flush();
      assert.deepEqual(commands, scenario === 'valid' ? ['candidate_action'] : []);
    });
  }
  // Normal path unchanged: all four clears acknowledged -> success hint,
  // samples dropped, exact original command order, nothing new dispatched.
  await check('ok-success-path-unchanged', async () => {
    const env = await runClear(() => ({ events: [] }));
    assert.deepEqual(env.commands, EXPECTED_ORDER,
      'normal path must dispatch the four original clears in order, got ' + JSON.stringify(env.commands));
    assert.ok(!env.commands.includes('flush_personal') && !env.commands.includes('personal_dir'),
      'no flush_personal/personal_dir call may be added');
    assert.ok(hints(env).includes(SUCCESS_HINT),
      'success hint must be shown on the normal path, hints=' + JSON.stringify(hints(env)));
    assert.ok(!hints(env).includes(FAILURE_HINT), 'failure hint must not appear on the normal path');
    assert.equal(env.controller.samples.length, 0, 'samples must be dropped after a confirmed clear');
  });

  // rank32_persistence_failure on delete_all_learning (3rd clear).
  await check('rank32_persistence_failure-no-success', async () => {
    const env = await runClear((name) =>
      name === 'delete_all_learning'
        ? { events: [{ event: 'rank32_persistence_failure' }] }
        : { events: [] });
    assertFailure(env, ['clear_touch_calibration', 'clear_rejections', 'delete_all_learning']);
  });

  await check('unknown-state-stops-clear', async () => {
    const env = await runClear(() => ({ events: [{ event: 'state', phase: 'outcome_unknown' }] }));
    assertFailure(env, ['clear_touch_calibration']);
  });

  // rejected on the first clear: nothing after it may be claimed done.
  await check('rejected-no-success', async () => {
    const env = await runClear((name) =>
      name === 'clear_touch_calibration'
        ? { events: [{ event: 'rejected' }] }
        : { events: [] });
    assertFailure(env, ['clear_touch_calibration']);
  });

  // ok:false carried on a wire event of the last clear.
  await check('event-ok-false-no-success', async () => {
    const env = await runClear((name) =>
      name === 'reset_symbol_frequency'
        ? { events: [{ event: 'symbol_frequency_reset', ok: false }] }
        : { events: [] });
    assertFailure(env, EXPECTED_ORDER);
  });

  // Outer ok:false on clear_rejections: call() throws; still failure, no success.
  await check('outer-ok-false-no-success', async () => {
    const env = await runClear((name) =>
      name === 'clear_rejections' ? { outerOkFalse: true } : { events: [] });
    assertFailure(env, ['clear_touch_calibration', 'clear_rejections']);
  });

  console.log('\nproduction: ' + ctrlPath.replace(root + path.sep, ''));
  console.log(failed === 0 ? `ALL PASS (${passed}/${passed})` : `FAIL (${passed} passed, ${failed} failed)`);
  process.exit(failed ? 1 : 0);
}

main().catch(e => { console.log('FAIL harness: ' + (e && e.stack || e)); process.exit(1); });

'use strict';
/*
 * Regression: configured pure-digit snippet phrases must be recalled in the
 * non-T9 path. A pure-digit draft matches formulaDraft, and query() used to
 * return early there, so a configured trigger such as 4823447996 never
 * reached plan_pro/publish_pro.
 *
 * Loads the REAL production ImeLiveController (transpiled with the
 * TypeScript compiler from NODE_PATH, executing its real input/query/
 * command methods against a mock native actor + port). No logic is
 * re-implemented here except the mock wire replies.
 *
 * Run with TypeScript available: node tests/ime-digit-phrase.cjs
 */
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const ts = require('typescript');

const root = path.resolve(__dirname, '..');
const ctrlPath = path.join(root, 'entry/src/main/ets/imeactor/ImeLiveController.ts');
const DIGIT_TRIGGER = '4823447996'; // task object id; also a valid 10-digit trigger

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

// Real dependency modules (no logic copied): FrontendPolicy + NativePinyin.
const policy = loadProduction(path.join(root, 'entry/src/main/ets/inputmethod/FrontendPolicy.ts'), {});
const nativePinyin = loadProduction(path.join(root, 'entry/src/main/ets/inputmethod/NativePinyin.ts'), {});
const ctrl = loadProduction(ctrlPath, {
  '../inputmethod/FrontendPolicy': policy,
  '../inputmethod/NativePinyin': nativePinyin,
});
const { ImeLiveController } = ctrl;
assert.equal(typeof ImeLiveController, 'function', 'production ImeLiveController must load');

/* Mock native actor: records every dispatched command; answers the wire
 * events the controller consumes. plan_pro -> pro_planned{queries:[input]},
 * publish_pro -> state snapshot carrying the snippet template when the
 * input exactly equals the configured trigger (mirrors actor behaviour:
 * the actor holds proConfig.snippets via configure_pro). */
function makeEnv(proConfig) {
  const commands = [];
  const renders = [];
  let revision = 0;
  const snapshotFor = (rawText, candidates) => ({
    revision: String(revision),
    raw: { text: rawText },
    candidates: candidates || [],
    preferred: '0',
  });
  const native = async (op, handle, payload) => {
    if (op === 'create') return JSON.stringify({ ok: true, handle: 'h1' });
    if (op === 'dispatch' || op === 'dispatch_revoked') {
      const body = JSON.parse(payload);
      const cmd = body.command || {};
      commands.push(cmd);
      const events = [];
      if (cmd.command === 'plan_pro') {
        events.push({ event: 'pro_planned', ticket: 't' + (++revision), queries: [cmd.input], syllables: [] });
      } else if (cmd.command === 'publish_pro') {
        const rawText = env.currentRaw;
        const hit = (proConfig.snippets || []).find(s => s.trigger === rawText);
        const events2 = [];
        events2.push({
          event: 'state',
          snapshot: snapshotFor(rawText, hit ? [{ id: '1', text: hit.template }] : []),
        });
        return JSON.stringify({ ok: true, response: JSON.stringify({ events: events2 }) });
      } else if (cmd.command === 'edit_composition') {
        revision++;
        env.currentRaw = env.currentRaw + (cmd.text || '');
        events.push({ event: 'state', snapshot: snapshotFor(env.currentRaw, []) });
      } else if (cmd.command === 'calculate') {
        revision++;
        events.push({ event: 'state', snapshot: snapshotFor(env.currentRaw, [{ id: '1', text: '42' }]) });
      } else if (cmd.command === 'refresh_context') {
        events.push({ event: 'state', snapshot: snapshotFor(env.currentRaw, []) });
      } else if (cmd.command === 'configure_pro') {
        events.push({ event: 'state', snapshot: snapshotFor(env.currentRaw, []) });
      } else {
        events.push({ event: 'state', snapshot: snapshotFor(env.currentRaw, []) });
      }
      return JSON.stringify({ ok: true, response: JSON.stringify({ events }) });
    }
    if (op === 'state') return JSON.stringify({ ok: true });
    if (op === 'take') return JSON.stringify({ ok: true });
    if (op === 'revoke' || op === 'destroy') return JSON.stringify({ ok: true });
    return JSON.stringify({ ok: true, response: '{}' });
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
  const decoder = async (q) => {
    const hit = (proConfig.snippets || []).find(s => s.trigger === q);
    return hit ? [hit.template] : [];
  };
  const env = { commands, renders, currentRaw: '' };
  env.controller = new ImeLiveController(
    native, port, decoder,
    (raw, rows, hint) => { renders.push({ raw, rows: rows.map(r => ({ id: r.id, text: r.text })), hint }); },
    () => {}, false, false, false, proConfig, () => {}, undefined, async () => [],
  );
  env.controller.start('{}');
  return env;
}

const tick = () => new Promise(res => setImmediate(res));
async function flush(env, n = 80) {
  for (let i = 0; i < n; i++) await tick();
}
const cmds = (env, name) => env.commands.filter(c => c.command === name);
const lastRows = (env) => env.renders.length ? env.renders[env.renders.length - 1].rows : [];

async function typeDigits(env, digits) {
  for (const ch of digits) { env.controller.input(ch); await flush(env, 12); }
  await flush(env, 60);
}

let passed = 0, failed = 0;
function check(name, fn) {
  return Promise.resolve().then(fn).then(
    () => { passed++; console.log('PASS ' + name); },
    (e) => { failed++; console.log('FAIL ' + name + ': ' + (e && e.message || e)); });
}

async function main() {
  // 1) Configured pure-digit phrase: must reach plan_pro/publish_pro and
  //    the snippet template must appear as a candidate row.
  await check('configured-digit-snippet-recalled', async () => {
    const cfg = { snippets: [{ trigger: DIGIT_TRIGGER, template: '联系电话已更新' }] };
    const env = makeEnv(cfg);
    await flush(env);
    await typeDigits(env, DIGIT_TRIGGER);
    assert.ok(cmds(env, 'plan_pro').some(c => c.input === DIGIT_TRIGGER),
      'plan_pro must run for configured digit trigger, commands=' + JSON.stringify(env.commands.map(c => c.command)));
    assert.ok(cmds(env, 'publish_pro').length >= 1, 'publish_pro must run');
    assert.equal(cmds(env, 'calculate').length, 0, 'configured digits must not hit calculate');
    const texts = lastRows(env).map(r => r.text);
    assert.ok(texts.includes('联系电话已更新'),
      'snippet template must be a candidate row, rows=' + JSON.stringify(lastRows(env)));
    // Downstream: choosing the snippet row goes through lock_and_commit.
    const row = lastRows(env).find(r => r.text === '联系电话已更新');
    env.controller.choose({ id: row.id, text: row.text, revision: env.controller.revision });
    await flush(env);
    assert.ok(cmds(env, 'lock_and_commit').some(c => c.candidate === row.id),
      'choosing snippet row must lock_and_commit with its candidate id');
  });

  // 2) Unconfigured pure digits: formula early-return preserved — no
  //    plan_pro, no calculate (no '='), raw candidate only via state.
  await check('unconfigured-digits-no-recall', async () => {
    const cfg = { snippets: [{ trigger: DIGIT_TRIGGER, template: '联系电话已更新' }] };
    const env = makeEnv(cfg);
    await flush(env);
    await typeDigits(env, '12345');
    assert.equal(cmds(env, 'plan_pro').filter(c => c.input === '12345').length, 0,
      'unconfigured digits must not reach plan_pro');
    assert.equal(cmds(env, 'publish_pro').length, 0, 'unconfigured digits must not publish');
    assert.equal(cmds(env, 'calculate').length, 0, 'digits without = must not calculate');
    assert.ok(!lastRows(env).some(r => r.text === '联系电话已更新'), 'no snippet row for unconfigured digits');
  });

  // 3) Formula: digits with operators / trailing '=' still calculate and
  //    never reach plan_pro, even when a digit substring is configured.
  await check('formula-unaffected', async () => {
    const cfg = { snippets: [{ trigger: '12', template: '不应召回' }] };
    const env = makeEnv(cfg);
    await flush(env);
    await typeDigits(env, '1');
    env.controller.input('+');
    await flush(env, 40);
    env.controller.input('2');
    await flush(env, 40);
    env.controller.input('=');
    await flush(env, 60);
    assert.ok(cmds(env, 'calculate').length >= 1, 'formula ending = must calculate');
    assert.equal(cmds(env, 'plan_pro').filter(c => c.input && /[^0-9]/.test(c.input)).length, 0,
      'formula draft must not reach plan_pro');
    assert.ok(!lastRows(env).some(r => r.text === '不应召回'),
      'configured prefix 12 must not recall inside a formula draft');
  });

  // 4) T9: pure digits already skipped the formula return before this fix;
  //    behaviour must be unchanged (plan_pro runs, no calculate).
  await check('t9-unaffected', async () => {
    const cfg = { t9: true, snippets: [{ trigger: DIGIT_TRIGGER, template: '联系电话已更新' }] };
    const env = makeEnv(cfg);
    await flush(env);
    await typeDigits(env, DIGIT_TRIGGER);
    assert.ok(cmds(env, 'plan_pro').some(c => c.input === DIGIT_TRIGGER),
      'T9 pure digits must still reach plan_pro');
    assert.equal(cmds(env, 'calculate').length, 0, 'T9 pure digits must not calculate');
    assert.ok(lastRows(env).some(r => r.text === '联系电话已更新'), 'T9 snippet row must appear');
  });

  console.log('\nproduction: ' + ctrlPath.replace(root + path.sep, ''));
  console.log(failed === 0 ? `ALL PASS (${passed}/${passed})` : `FAIL (${passed} passed, ${failed} failed)`);
  process.exit(failed ? 1 : 0);
}

main().catch(e => { console.log('FAIL harness: ' + (e && e.stack || e)); process.exit(1); });

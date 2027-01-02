// Regression: the no-live translation fallback used to call ime_translate with
// handle='' and ticket='' — the native host rejects both (handle('') is None and
// claim_translation needs a plan_translation ticket), so 'configured model'
// translation could never reach the preview. This test extracts the REAL
// translateViaTicket method and drives it against a strict in-memory model of
// the native ticket protocol: no plan => no claim, no claim => no text, and the
// one-shot handle must always be destroyed. It also asserts the permission
// gates (translation + translation_cloud) are honoured before any native call.
// Run: node tests/ime-translation-ticket.cjs
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { stripTypeScriptTypes } = require('node:module');

const root = path.resolve(__dirname, '..');
const src = fs.readFileSync(path.join(root, 'entry/src/main/ets/inputmethod/InputSession.ets'), 'utf8');

function between(text, start, end) {
  const from = text.indexOf(start);
  assert.ok(from >= 0, 'marker not found: ' + start);
  const to = text.indexOf(end, from + start.length);
  assert.ok(to > from, 'end marker not found after: ' + start);
  return text.slice(from, to);
}

// Every object literal in this chain must be typed (arkts-no-untyped-obj-literals).
const decls = between(src, 'class AssistantFrameCommand', 'class InputPanelState');
const method = between(src, '  /** One-shot ticketed translation', '  actorTranslationCancel(');
assert.ok(!/JSON\.stringify\(\s*\{/.test(method.replace(/JSON\.stringify\(\{ handle, frame,/g, '')),
  'translateViaTicket must not stringify an untyped object literal');
assert.ok(method.includes('handle, frame,'), 'ime_translate must pass the created handle');

const harnessJs = stripTypeScriptTypes(`${decls}
class Harness {
  observedText = ''; selectionBegin = -1; selectionEnd = -1; generation = 3;
  context = { filesDir: '/tmp/files', cacheDir: '/tmp/cache' };
  pro = { translation: true, translation_cloud: true };
  actorProConfig() { return this.pro; }
${method}
}
`).replace(/^export /gm, '') + '\nreturn Harness;';

function makeNative() {
  const state = { created: 0, destroyed: 0, closed: false, claims: [], publishes: [], planAt: 0, claimAt: 0, scope: null };
  let pendingTicket = '';
  let claimed = false;
  const rev = () => (state.scope ? String(Number(state.scope.revision) + 1) : '1');
  const ev = (extra) => Object.assign([{ event: 'state', scope: state.scope }], extra || []);
  const ok = (value) => JSON.stringify(Object.assign({ ok: true }, value));
  const fail = (code) => JSON.stringify({ ok: false, error: code });
  const api = {
    async imeActorLiveCall(op, handle, payload) {
      if (state.closed && op !== 'destroy') throw Error('native_closed');
      if (op === 'create') { state.created++; state.scope = { session: '1', generation: '1', revision: '1' }; return ok({ handle: '7' }); }
      if (handle !== '7') return fail('handle');
      if (op === 'destroy') { state.destroyed++; state.closed = true; return ok({}); }
      if (op === 'state') {
        const body = JSON.parse(payload);
        assert.equal(body.field, 'normal');
        assert.equal(body.verified, true);
        assert.equal(body.composing_region, false);
        assert.ok(body.selection.start <= body.selection.end);
        return ok({});
      }
      assert.equal(op, 'dispatch');
      const frame = JSON.parse(payload);
      assert.equal(frame.version, 1);
      assert.ok(/^[1-9][0-9]*$/.test(String(frame.request)), 'request must be a non-zero Id string');
      const body = frame.command;
      const events = [];
      if (body.command === 'enter_editor') {
        assert.match(String(body.editor), /^[1-9][0-9]*$/);
        assert.equal(body.field, 'normal');
        assert.equal(body.target, 'verified');
      } else if (body.command === 'refresh_context') {
        if (!state.configured) assert.equal(body.composition, '', 'configure_pro rejects active composition');
        state.composition = body.composition;
        state.scope = { session: '1', generation: '1', revision: rev() };
        events.push({ event: 'state', scope: state.scope });
        assert.ok(body.before.length <= 128 && body.after.length <= 128);
      } else if (body.command === 'configure_pro') {
        assert.equal(state.composition, '');
        state.configured = true;
        assert.equal(body.config.translation, true);
        assert.equal(body.config.translation_cloud, true);
        state.scope = { session: '1', generation: '1', revision: rev() };
      } else if (body.command === 'plan_translation') {
        assert.ok(state.configured && state.composition.length > 0);
        assert.deepEqual(body.scope, state.scope, 'plan must use the current scope');
        assert.ok(body.source && body.target && body.source !== body.target);
        state.scope = { session: '1', generation: '1', revision: rev() };
        pendingTicket = '42';
        events.push({ event: 'translation_queued', ticket: pendingTicket });
        state.planAt = Date.now();
      } else if (body.command === 'publish_translation') {
        assert.equal(body.ticket, pendingTicket);
        assert.ok(body.text && body.text.length > 0);
        state.publishes.push(body.text);
      } else {
        return fail('unknown_command');
      }
      return ok({ response: JSON.stringify({ version: 1, request: String(frame.request), events: ev(events) }) });
    },
    async invokeAsync(op, payload) {
      assert.equal(op, 'ime_translate');
      const args = JSON.parse(payload);
      assert.equal(args.handle, '7', 'translation must use the created handle');
      const frame = JSON.parse(args.frame);
      assert.equal(frame.command.command, 'claim_translation');
      state.claims.push(frame.command.ticket);
      state.claimAt = Date.now();
      if (!pendingTicket || frame.command.ticket !== pendingTicket) return fail('translation_denied');
      if (claimed) return fail('stale_handle');
      claimed = true;
      if (state.claimAt - state.planAt < 350) return fail('busy');
      return ok({ value: 'hello' });
    }
  };
  return { api, state };
}

function buildHarness(native) {
  native.initBackend = () => JSON.stringify({ ok: true });
  const Harness = new Function('nativeHost', 'restoreVoiceConfiguration', 'restoreHarmonyCredentials', harnessJs)(
    native, async () => {}, async () => 1);
  const h = new Harness();
  h.observedText = '你好世界';
  h.selectionBegin = 0;
  h.selectionEnd = 2;
  return h;
}

let passed = 0, failed = 0;
async function check(name, fn) {
  try { await fn(); passed++; console.log('PASS ' + name); }
  catch (e) { failed++; console.log('FAIL ' + name + ': ' + e.message); }
}

(async () => {
  await check('cloud-off-never-calls-native', async () => {
    const { api, state } = makeNative();
    const h = buildHarness(api);
    h.pro = { translation: true, translation_cloud: false };
    assert.equal(await h.translateViaTicket('你好', 'zh', 'en', () => true), '');
    assert.equal(state.created, 0);
  });

  await check('translation-off-never-calls-native', async () => {
    const { api, state } = makeNative();
    const h = buildHarness(api);
    h.pro = { translation: false, translation_cloud: true };
    assert.equal(await h.translateViaTicket('你好', 'zh', 'en', () => true), '');
    assert.equal(state.created, 0);
  });

  await check('ticketed-claim-returns-translation-and-destroys-handle', async () => {
    const { api, state } = makeNative();
    const h = buildHarness(api);
    const text = await h.translateViaTicket('你好', 'zh', 'en', () => true);
    assert.equal(text, 'hello');
    assert.deepEqual(state.claims, ['42'], 'claim must carry the planned ticket');
    assert.deepEqual(state.publishes, ['hello'], 'preview must be published to the ticket');
    assert.equal(state.created, 1);
    assert.equal(state.destroyed, 1, 'one-shot handle must always be destroyed');
    assert.ok(state.claimAt - state.planAt >= 350, 'claim must wait out the native debounce');
  });

  await check('denied-claim-returns-empty-and-still-destroys', async () => {
    const { api, state } = makeNative();
    const denied = Object.assign({}, api, {
      async invokeAsync() { return JSON.stringify({ ok: false, error: 'translation_denied' }); }
    });
    const h = buildHarness(denied);
    assert.equal(await h.translateViaTicket('你好', 'zh', 'en', () => true), '');
    assert.equal(state.created, 1);
    assert.equal(state.destroyed, 1);
  });

  await check('editor-switch-mid-flight-never-publishes-and-destroys', async () => {
    const { api, state } = makeNative();
    let alive = true;
    const original = api.invokeAsync;
    // The model answers, but the editor switched while it was thinking.
    api.invokeAsync = async (op, payload) => { const reply = await original(op, payload); alive = false; return reply; };
    const h = buildHarness(api);
    assert.equal(await h.translateViaTicket('你好', 'zh', 'en', () => alive), '', 'discard the stale response even for the original caller');
    assert.deepEqual(state.publishes, [], 'a switched editor must never receive a published preview');
    assert.equal(state.destroyed, 1);
  });

  await check('abort-before-plan-leaves-no-claim', async () => {
    const { api, state } = makeNative();
    const h = buildHarness(api);
    let alive = true;
    const original = api.imeActorLiveCall;
    api.imeActorLiveCall = async (op, handle, payload) => {
      const reply = await original(op, handle, payload);
      if (op === 'dispatch' && JSON.parse(payload).command.command === 'configure_pro') alive = false;
      return reply;
    };
    assert.equal(await h.translateViaTicket('你好', 'zh', 'en', () => alive), '');
    assert.deepEqual(state.claims, [], 'no claim may be issued after the editor changed');
    assert.equal(state.destroyed, 1);
  });

  console.log('');
  console.log(passed + ' passed, ' + failed + ' failed');
  if (failed) process.exit(1);
})();

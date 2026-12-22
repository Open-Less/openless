// node --test scripts/test-ime-voice.mjs (Node >= 22.13); no device, audio or network.
import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';
import { test } from 'node:test';
import assert from 'node:assert/strict';

function methods(file, from, until, env) {
  const source = readFileSync(new URL(`../entry/src/main/ets/${file}.ets`, import.meta.url), 'utf8');
  const begin = source.indexOf(from), end = source.indexOf(until, begin);
  assert.ok(begin >= 0 && end > begin);
  const js = stripTypeScriptTypes(`class Subject {\n${source.slice(begin, end)}\n}`);
  return Function(...Object.keys(env), `${js}\nreturn new Subject()`)(...Object.values(env));
}
const flush = () => new Promise(resolve => setImmediate(resolve));
const result = { rawText: '原文', polishedText: '润色结果' };
function setup() {
  const state = { voicePhase: 'idle' }, writes = [], stops = [];
  const imeStorage = { get: k => state[k], setOrCreate: (k, v) => { state[k] = v; } };
  const session = methods('inputmethod/InputSession', '  private voiceError(', '  /**\n   * Photo input', { imeStorage });
  const client = { insertText: async t => { writes.push(t); return true; }, insertTextSync: () => writes.push('duplicate') };
  Object.assign(session, {
    context: {}, client, generation: 1, voiceGeneration: 0, queue: Promise.resolve(), pendingEdits: 0,
    voiceAllowed: () => true, requireFullAccess: () => true, fullAccess: () => true,
    restrictedGrant: () => ({ client, generation: 1 }), reserveEdit: () => true, canInsertVoice: () => true,
    voice: { start: async () => {}, cancel: async () => {}, revokeDraft() {}, stop: async intent => { stops.push(intent); return result; } },
  });
  return { session, state, writes, stops };
}

test('successive holds, jitter, slide back, repeated Up and confirm: one dispatch per take', async () => {
  const { session, state, writes, stops } = setup();
  for (let i = 0; i < 2; i++) {
    await session.startVoice(true);
    session.moveVoiceHold(-48); session.moveVoiceHold(-36);
    assert.equal(state.voiceCancelArmed, true);
    session.moveVoiceHold(-10);
    session.releaseVoiceHold(); session.releaseVoiceHold();
    await Promise.resolve(); session.confirmVoice(); await flush();
    assert.equal(state.voicePhase, 'idle');
  }
  assert.deepEqual(stops, ['default', 'default']);
  assert.deepEqual(writes, [result.polishedText, result.polishedText]);
});
test('cancel gesture and system Cancel cannot submit', async () => {
  const { session, stops, writes, state } = setup();
  await session.startVoice(true); session.moveVoiceHold(-60); session.releaseVoiceHold();
  await session.startVoice(true); session.cancelVoiceHold(); session.releaseVoiceHold(); await flush();
  assert.equal(state.voicePhase, 'idle'); assert.deepEqual([stops, writes], [[], []]);
});
test('release during startup stops once; before startup gives visible feedback', async () => {
  const { session, state, stops } = setup();
  const early = session.startVoice(true); session.releaseVoiceHold(); await early;
  assert.equal(state.voicePhase, 'error'); assert.equal(stops.length, 0);
  session.cancelVoice();
  const pending = Promise.withResolvers(); session.voice.start = () => pending.promise;
  const starting = session.startVoice(true); await flush(); session.releaseVoiceHold(); session.releaseVoiceHold();
  pending.resolve(); await starting; await flush(); assert.deepEqual(stops, ['default']);
});
test('permission denied and empty ASR remain visible; never write', async () => {
  const { session, state, writes } = setup();
  session.requireFullAccess = () => false; await session.startVoice(true);
  assert.equal(state.voicePhase, 'error'); assert.match(state.status, /权限/);
  session.cancelVoice(); session.requireFullAccess = () => true;
  session.voice.stop = async () => ({ polishedText: '', rawText: '  ' });
  await session.startVoice(true); session.releaseVoiceHold(); await flush();
  assert.equal(state.voicePhase, 'error'); assert.match(state.status, /未识别/); assert.deepEqual(writes, []);
});
test('enter writes raw spelling once before ack, never the first candidate or a stale target', async () => {
  const calls = [], writes = [];
  const session = methods('inputmethod/InputSession', '  enter(): void {', '  retryCommit(): void {', {
    imeStorage: { get: () => 'ni hao' }, inputMethodEngine: { ENTER_KEY_TYPE_UNSPECIFIED: 0 },
    rimeRequest: async (op, id, arg) => {
      calls.push([op, arg]);
      return { commit: op === 'external' ? arg.split('@')[1] : '' };
    }
  });
  Object.assign(session, { action: 0, encoding: 'nihao', rimeSession: 'native:1', compositionDigits: '2',
    client: {}, playKeySound() {}, perform(kind, op) { this.run = op; }, preeditActionRevision: () => 7,
    publish() {}, writeText: async (_, text) => { writes.push(text); return true; } });
  session.enter();
  assert.equal(await session.run(session.client), true);
  assert.deepEqual(calls, [['external', '7@nihao2'], ['ack', undefined]]);
  assert.deepEqual(writes, ['nihao2']);
  session.enter();
  const pending = session.run(session.client);
  session.client = {};
  assert.equal(await pending, false);
  assert.equal(calls.length, 3);
  session.encoding = '';
  session.enter();
  assert.equal(await session.run(session.client), true);
  assert.deepEqual(writes, ['nihao2', '\n']);
  let raw = 0;
  session.live = { canHandoff: () => false, hasDraft: () => true, commitRawForLanguageSwitch: async () => { raw++; } };
  session.enter();
  assert.equal(raw, 1);
});

test('explicit translation requires review; uncertain dispatch never retries', async () => {
  const { session, state, writes } = setup();
  session.client.insertText = async t => { writes.push(t); throw Error('unknown'); };
  await session.startVoice(); await session.stopVoice('translate'); assert.equal(state.voicePhase, 'review');
  session.confirmVoice(); session.confirmVoice(); await flush();
  assert.equal(state.voicePhase, 'outcome_unknown'); assert.deepEqual(writes, [result.polishedText]);
});
test('system route retains Core result; ordinary streaming requests non-raw Core polish', async () => {
  const calls = [];
  const nativeHost = { invokeAsync: async (op, json) => {
    calls.push([op, JSON.parse(json)]); return JSON.stringify({ ok: true, value: result });
  } };
  const client = methods('inputmethod/VoiceClient', '  async stop(', '  async cancel(', { nativeHost });
  client.check = () => {}; client.dispose = async () => {};
  client.run = { systemSpeech: { finish() {}, dispose() {} }, systemResult: Promise.resolve(result) };
  assert.deepEqual(await client.stop('default'), result); assert.deepEqual(calls, []);
  client.run = { session: 'fake', speech: { close() {} } };
  assert.deepEqual(await client.stop('default'), result);
  assert.deepEqual(calls, [['stop_dictation', { session: 'fake', streaming: true, translate: false }]]);
});

const TouchType = { Down: 0, Move: 1, Up: 2, Cancel: 3 };
function event(type, y = 100, id = 1) {
  const changedTouches = [{ id, windowY: y, windowX: 50 }];
  return { type, changedTouches, touches: type === TouchType.Up ? [] : changedTouches, stopPropagation() {} };
}
for (const mic of [false, true]) {
  test(`${mic ? 'mic' : 'space'} owns its pointer across repeated holds, Cancel and fast upward release`, async () => {
    const { session, state, writes } = setup();
    session.bindingVersion = () => 1;
    let timer;
    const env = { session, TouchType, setTimeout(fn) { timer = fn; return 1; }, clearTimeout() { timer = null; } };
    const control = mic ? methods('components/ime/ImeVoicePanel', '  private tap()', '  build()', env) :
      methods('components/ime/ImeKey', '  private finish(cancel:', '  @Builder face()', env);
    Object.assign(control, { hold: 'voice', pointer: -1, deleteSteps: -1, modeGuardUntil: 0, phase: 'idle' });
    for (const end of ['ok', 'ok', 'cancel', 'swipe']) {
      control.touch(event(TouchType.Down)); timer(); await flush();
      control.touch(event(TouchType.Up, 100, 2));
      assert.equal(state.voicePhase, 'recording');
      control.touch(event(end === 'cancel' ? TouchType.Cancel : TouchType.Up, end === 'swipe' ? 40 : 100));
      if (mic) control.tap();
      await flush(); assert.equal(state.voicePhase, 'idle');
    }
    assert.deepEqual(writes, [result.polishedText, result.polishedText]);
  });
}

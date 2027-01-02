// node >= 22.13 --test tests/voice668-capture.cjs; no hardware or network.
const { test } = require("node:test");
const assert = require("node:assert/strict");
const { stripTypeScriptTypes } = require("node:module");
const { readFileSync } = require("node:fs");
const vm = require("node:vm");
const turn = () => new Promise(resolve => setImmediate(resolve));
function source(path) {
  return stripTypeScriptTypes(readFileSync(`${__dirname}/../entry/src/main/ets/${path}`, "utf8")
    .replace(/^import .*$/gm, "").replace(/^export /gm, ""));
}
const script = new vm.Script(source("common/SpeechPcm.ts") + "\n" + source("inputmethod/VoiceClient.ets") + "\nVoiceClient");
function fixture(system, permission = true, full = true) {
  const calls = [], frames = [], errors = [];
  const gate = Promise.withResolvers();
  let notify, read, allowed = true;
  const mic = {
    on(_, fn) { read = fn; }, off() {}, state: 1,
    async start() { calls.push("mic"); }, async stop() { calls.push("stop"); },
    async release() { calls.push("release"); }
  };
  const ok = value => JSON.stringify({ok: true, value});
  const Voice = script.runInNewContext({
    setTimeout, clearTimeout, console: {info() {}, warn() {}},
    inputMethodEngine: { SecurityMode: {FULL: true}, getInputMethodAbility: () => ({getSecurityMode: () => full}) },
    abilityAccessCtrl: { GrantStatus: {PERMISSION_GRANTED: true}, createAtManager: () => ({checkAccessTokenSync: () => permission}) },
    audio: { AudioSamplingRate: {}, AudioChannel: {}, AudioSampleFormat: {}, AudioEncodingType: {},
      SourceType: {}, AudioState: {STATE_RUNNING: 1}, createAudioCapturer: async () => { calls.push("create"); return mic; } },
    restoreVoiceConfiguration: () => gate.promise, restoreHarmonyCredentials: async () => true,
    usesSystemDictation: () => system,
    ImeSpeechDraft: class { async start() {} async bind() {} close() {} async finalText(text) { return {target: text}; } },
    SystemSpeech: class {
      constructor(fn) { notify = phase => fn({phase, text: "你好"}); }
      async start() { calls.push("asr"); } dispose() {}
      pcmWriter() { return data => { frames.push(data[0]); return true; }; }
      finish() { notify("done"); } takeCompletion() { return "你好"; }
    },
    nativeHost: {
      initBackend() { calls.push("init"); return ok(true); },
      async feedPcm(id, bytes) { assert.equal(id, "session"); frames.push(new Uint8Array(bytes)[0]); return ok(true); },
      async invokeAsync(op, json) { calls.push(op); calls[op] = JSON.parse(json);
        return ok(op === "start_dictation" ? "session" : {rawText: "你好", polishedText: "你好"}); }
    }
  });
  const client = new Voice(true);
  return { client, calls, frames, errors, gate, revoke() { allowed = false; },
    start: (stream = false) => client.start({applicationInfo: {accessTokenId: 5}}, () => {}, e => errors.push(e), stream ? () => {} : undefined, 1, () => allowed),
    listen: () => notify("listening"),
    emit(n, len = 640) { const bytes = new Uint8Array(len).fill(n); read(bytes.buffer); bytes.fill(0); } };
}
for (const system of [true, false]) {
  test(`system=${system}: no audio after startup cancels without finishing or selecting a style`, async () => {
    for (const intent of ["default", "polish", ""]) {
      const f = fixture(system); f.gate.resolve(); const start = f.start(!intent); await turn();
      if (system) f.listen(); await start;
      f.emit(0, 0); f.client.endInput(); f.emit(5);
      await assert.rejects(f.client.stop(intent, intent === "polish" ? "formal" : ""), /尚未收到音频/);
      assert.deepEqual(f.frames, []);
      assert.equal(f.calls.filter(x => x === "release").length, 1);
      assert.equal(f.calls.filter(x => x === "cancel_dictation").length, system ? 0 : 1);
      assert.ok(!f.calls.stop_dictation && !f.calls.ime_recording_choice && !f.calls.complete_external_transcription);
    }
  });
  test(`system=${system}: a silent PCM frame is still audio`, async () => {
    const f = fixture(system); f.gate.resolve(); const start = f.start(); await turn();
    if (system) f.listen(); await start; f.emit(0); f.client.endInput();
    await f.client.stop("default"); assert.deepEqual(f.frames, [0]);
  });
  test(`system=${system}: empty release during setup never opens recognition`, async () => {
    const f = fixture(system); const start = f.start(); await turn();
    f.emit(0, 0); f.client.endInput(); f.emit(33);
    const rejected = assert.rejects(start, /尚未收到音频/);
    f.gate.resolve(); await turn();
    if (f.calls.includes("asr")) f.listen();
    await rejected;
    assert.deepEqual(f.frames, []);
    assert.equal(f.calls.filter(x => x === "release").length, 1);
    assert.ok(!f.calls.includes("asr") && !f.calls.includes("start_dictation"));
  });
  test(`system=${system}: release with only a partial frame preserves it`, async () => {
    const f = fixture(system); const start = f.start(); await turn();
    f.emit(17, 320); f.client.endInput(); f.gate.resolve(); await turn();
    if (system) f.listen();
    await start; await f.client.stop("default");
    assert.deepEqual(f.frames, [17]);
  });
  test(`system=${system}: delayed backend, release during startup, prefix retained exactly once`, async () => {
    const f = fixture(system); const started = f.start(); await turn();
    assert.deepEqual(f.calls, ["create", "mic", "init"]);
    f.emit(11); f.emit(22, 320); f.client.endInput(); f.client.endInput(); f.emit(33);
    await turn(); assert.equal(f.calls.at(-1), "release"); assert.deepEqual(f.frames, []);
    f.gate.resolve(); await turn();
    if (system) { assert.deepEqual(f.frames, []); f.listen(); }
    await started; await f.client.stop("default");
    assert.deepEqual(f.frames, [11,22]); assert.equal(f.calls.filter(x => x === "release").length, 1);
    if (system) { assert.equal(f.calls.complete_external_transcription.translationRequested, false); assert.ok(!f.calls.start_dictation); }
    else assert.equal(f.calls.stop_dictation.translate, false);
  });
  test(`system=${system}: explicit target only and live continuation`, async () => {
    const f = fixture(system); const started = f.start(); await turn(); f.emit(1); f.gate.resolve(); await turn();
    if (system) f.listen(); await started; f.emit(2);
    const result = await f.client.stop("translate", "fr", async (text, lang) => `${lang}:${text}`);
    assert.deepEqual(f.frames, [1,2]);
    if (system) assert.equal(result.polishedText, "fr:你好");
    else { assert.equal(f.calls.ime_recording_choice.language, "fr"); assert.equal(f.calls.stop_dictation.translate, true); }
  });
}
test("permission, security and field gates precede mic", async () => {
  const denied = fixture(true); denied.revoke();
  for (const f of [fixture(true,false), fixture(true,true,false), denied]) {
    await assert.rejects(f.start()); assert.deepEqual(f.calls, []);
  }
});
test("cancel while waiting for onStart releases without forwarding", async () => {
  const f = fixture(true); const start = assert.rejects(f.start()); await turn(); f.emit(1); f.gate.resolve(); await turn();
  await f.client.cancel(); await start; assert.deepEqual(f.frames, []); assert.ok(f.calls.includes("release"));
});
test("revocation and overflow abort rather than truncate", async () => {
  for (const overflow of [true,false]) {
    const f = fixture(false); const start = assert.rejects(f.start()); await turn();
    if (!overflow) f.revoke(); f.emit(1, overflow ? 65538 : 640); f.gate.resolve(); await start;
    assert.equal(f.errors.length, 1); assert.deepEqual(f.frames, []); assert.ok(f.calls.includes("release"));
  }
});
test("streaming draft without intent requests raw, not translation", async () => {
  const f = fixture(false); f.gate.resolve(); await f.start(true); f.emit(1); await f.client.stop();
  assert.equal(f.calls.stop_dictation.rawRequested, true); assert.equal(f.calls.stop_dictation.translate, false);
});
test("translate without a target never uses stored English", async () => {
  const f = fixture(false); f.gate.resolve(); await f.start(); f.emit(1);
  await assert.rejects(f.client.stop("translate", ""), /目标语言/);
  assert.ok(!f.calls.stop_dictation); assert.ok(f.calls.cancel_dictation);
});

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';

const source = readFileSync(
  new URL('../../harmony/entry/src/main/ets/HarmonyApi.ets', import.meta.url),
  'utf8',
)
  .replace(/\r\n/g, '\n')
  .replace(/^import .*;\n/gm, '');
const compiled = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText;
const routeExports = {};
vm.runInNewContext(ts.transpileModule(readFileSync(new URL('../../harmony/entry/src/main/ets/common/DictationRoute.ts', import.meta.url), 'utf8'), {
  compilerOptions: { module: ts.ModuleKind.CommonJS },
}).outputText, { exports: routeExports });
function host(granted = true, systemSpeech = false, pipelineMode = 'traditional') {
  // The native UI has no DOM: the capability layer publishes dictation state into
  // AppStorage, and pages observe it with @StorageLink.
  const store = new Map();
  const AppStorage = {
    setOrCreate: (key, value) => store.set(key, value),
    get: (key) => store.get(key),
  };
  let starts = 0,
    cancels = 0,
    level,
    failed;
  let stopped = Promise.resolve({ rawText: '模拟识别', polishedText: '模拟润色' });
  let startup = Promise.resolve();
  class VoiceClient {
    async start(_context, onLevel, onFailure) {
      starts++;
      level = onLevel;
      failed = onFailure;
      await startup;
    }
    async stop() {
      return stopped;
    }
    async cancel() {
      cancels++;
    }
  }
  let system;
  const exports = {};
  vm.runInNewContext(compiled, {
    exports,
    console,
    AppStorage,
    VoiceClient,
    usesSystemDictation: routeExports.usesSystemDictation,
    SystemSpeech: class {
      constructor(change) { this.change = change; system = this; }
      takeCompletion() { const text = this.result; this.result = undefined; return text; }
      async start() { this.change({ phase: 'listening', text: '', error: '' }); }
      finish() { if (this.finished) return; this.finished = true; this.result = '本机识别'; this.change({ phase: 'done', text: '本机识别', error: '' }); }
      dispose() {}
    },
    abilityAccessCtrl: {
      GrantStatus: { PERMISSION_GRANTED: 0 },
      createAtManager: () => ({
        checkAccessTokenSync: () => (granted ? 0 : -1),
        requestPermissionsFromUser: async () => ({ authResults: [-1] }),
      }),
    },
  });
  const api = new exports.HarmonyApi();
  api.configure({ applicationInfo: { accessTokenId: 1 } });
  api.native = async (command) => {
    if (command === 'get_credentials') return JSON.stringify({ ok: true, value: { pipelineMode } });
    if (command === 'complete_external_transcription') return JSON.stringify({ ok: true, value: { rawText: '本机识别', polishedText: 'Core 后处理' } });
    assert.equal(command, 'get_settings_snapshot');
    return JSON.stringify({ ok: true, value: { preferences: { harmonySystemSpeechEnabled: systemSpeech }, revision: 1 } });
  };
  return {
    api,
    naturalEnd: () => system.finish(),
    realtime: () => ({
      phase: store.get('dictPhase'),
      level: store.get('dictLevel'),
      error: store.get('dictError'),
    }),
    backendChanges: () => store.get('backendRevision') ?? 0,
    starts: () => starts,
    cancels: () => cancels,
    level: (value) => level(value),
    fail: (message) => failed(message),
    stopWith: (reply) => {
      stopped = reply;
    },
    startWith: (reply) => {
      startup = reply;
    },
    invoke: async (command) => JSON.parse(await api.invokeAsync(command, '{}')),
    last: () => ({
      phase: store.get('dictPhase'),
      level: store.get('dictLevel'),
      error: store.get('dictError'),
    }),
  };
}
const local = host(true, true);
assert.equal((await local.invoke('start_dictation')).ok, true);
assert.equal(local.last().phase, 'recording');
assert.equal(local.starts(), 0, 'system speech must never call the cloud VoiceClient');
const localResult = await local.invoke('stop_dictation');
assert.deepEqual(localResult.value, { rawText: '本机识别', polishedText: 'Core 后处理' });
assert.equal(local.last().phase, 'idle');

for (const mode of ['traditional', 'multimodal', 'deepseek']) {
  const routed = host(true, true, mode);
  assert.equal((await routed.invoke('start_dictation')).ok, true);
  assert.equal(routed.starts(), mode === 'traditional' ? 0 : 1, 'UI and microphone agree on effective route');
  await routed.invoke('cancel_dictation');
}
for (const natural of [true, false]) {
  const h = host(true, true);
  await h.invoke('start_dictation');
  const completion = h.invoke('take_dictation_completion');
  assert.equal((await h.invoke('take_dictation_completion')).ok, false, 'only one consumer may claim completion');
  if (natural) h.naturalEnd();
  await h.invoke('stop_dictation'); // including natural/manual race
  assert.deepEqual((await completion).value, { rawText: '本机识别', polishedText: 'Core 后处理' });
  assert.equal(h.backendChanges(), 1);
}
const abandoned = host(true, true);
await abandoned.invoke('start_dictation');
const abandonedResult = abandoned.invoke('take_dictation_completion');
await abandoned.invoke('cancel_dictation');
assert.equal((await abandonedResult).ok, false, 'cancellation rejects the waiting owner');

const normal = host();
assert.equal((await normal.invoke('start_dictation')).ok, true);
assert.equal(normal.last().phase, 'recording');
assert.equal((await normal.invoke('start_dictation')).ok, false, 'duplicate start is rejected');
assert.equal(normal.starts(), 1);
normal.level(0.5);
assert.equal(normal.last().level, 0.5);
assert.equal(
  (await normal.invoke('start_microphone_level_monitor')).ok,
  false,
  'monitor cannot take over the recording microphone',
);
const completed = await normal.invoke('stop_dictation');
assert.deepEqual(completed.value, { rawText: '模拟识别', polishedText: '模拟润色' });
assert.equal(normal.last().phase, 'idle');
assert.equal(normal.backendChanges(), 1, 'a finished recording bumps the backend revision so the lists reload');
normal.fail('迟到的回调');
assert.equal(normal.last().error, '', 'finished sessions ignore late callbacks');

const cancelled = host();
await cancelled.invoke('start_dictation');
let finishStop;
cancelled.stopWith(
  new Promise((resolve) => {
    finishStop = resolve;
  }),
);
const pendingStop = cancelled.invoke('stop_dictation');
assert.equal(cancelled.last().phase, 'processing');
cancelled.level(0.8);
assert.equal(
  cancelled.last().phase,
  'processing',
  'late audio must not revive recording while ASR is processing',
);
await cancelled.invoke('cancel_dictation');
finishStop({ rawText: '过期结果', polishedText: '' });
assert.equal(
  (await pendingStop).ok,
  false,
  'cancelled processing cannot return a result to the UI',
);
assert.equal(cancelled.last().phase, 'idle');
assert.equal(cancelled.cancels(), 1);

const successor = host();
await successor.invoke('start_dictation');
let retireOld;
successor.stopWith(new Promise(resolve => { retireOld = resolve; }));
const oldStop = successor.invoke('stop_dictation');
await successor.invoke('cancel_dictation');
successor.stopWith(Promise.resolve({ rawText: 'new', polishedText: 'new result' }));
await successor.invoke('start_dictation');
const newCompletion = successor.invoke('take_dictation_completion');
retireOld({ rawText: 'stale', polishedText: 'stale' });
assert.equal((await oldStop).ok, false);
assert.equal(successor.last().phase, 'recording', 'late retirement cannot reset its successor');
await successor.invoke('stop_dictation');
assert.equal((await newCompletion).value.polishedText, 'new result', 'old stop cannot reject the new completion owner');

const startup = host();
let finishStart;
startup.startWith(
  new Promise((resolve) => {
    finishStart = resolve;
  }),
);
const pendingStart = startup.invoke('start_dictation');
for (let i = 0; i < 10; i++) await Promise.resolve();
await startup.api.release();
finishStart();
assert.equal((await pendingStart).ok, false, 'leaving the page cancels an unfinished startup');
assert.equal(startup.last().phase, 'idle');

const denied = host(false);
assert.equal((await denied.invoke('start_dictation')).ok, false);
assert.equal(denied.starts(), 0, 'denied microphone permission never starts audio capture');
assert.equal(denied.last().phase, 'idle');

const failed = host();
await failed.invoke('start_dictation');
failed.fail('音频传输失败');
assert.equal(failed.last().error, '音频传输失败');
assert.equal(failed.last().phase, 'idle');
console.log(
  'Harmony app dictation: start/stop/results, level feedback, duplicate start, cancellation races, page cleanup and permission denial passed',
);

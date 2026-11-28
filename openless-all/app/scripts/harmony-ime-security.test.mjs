/**
 * Harmony IME security-mode contract tests.
 *
 * Loads the real `ImeSecurityPolicy.ets`, `InputSession.ets` and
 * `OpenLessInputMethod.ets` through the TypeScript transpiler and drives them
 * with fake editors, pasteboard, voice, sound and dictionary/cloud providers.
 * No Hvigor build, no device, no network: every capability call is a stub that
 * records whether it was attempted.
 *
 * Covered behaviour:
 * - policy normalization fails closed (unknown / NaN / 2 -> UNKNOWN);
 * - BASIC and UNKNOWN perform no dictionary HTTP, cloud HTTP, microphone,
 *   pasteboard read/watch/copy, key-sound playback, or ability start;
 * - FULL keeps the user's existing preferences (cloud stays off by default);
 * - a FULL -> BASIC switch invalidates timers and in-flight callbacks and never
 *   starts capture;
 * - Ability registers reads before prewarm and pairs on/off with one callback.
 */
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';

const ets = (name) =>
  readFileSync(
    new URL(`../../harmony/entry/src/main/ets/inputmethod/${name}`, import.meta.url),
    'utf8',
  )
    .replace(/\r\n/g, '\n')
    .replace(/^import .*;\n/gm, '');

function loadModule(source, stubs) {
  const exports = {};
  vm.runInNewContext(
    ts.transpileModule(source, {
      compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
    }).outputText,
    { exports, console, ...stubs },
  );
  return exports;
}

/* ------------------------------------------------------------------ policy */

const policyExports = loadModule(ets('ImeSecurityPolicy.ets'), {});
const P = policyExports.ImeSecurityPolicy;
assert.equal(policyExports.IME_SECURITY_UNKNOWN, -1);
assert.equal(policyExports.IME_SECURITY_BASIC, 0);
assert.equal(policyExports.IME_SECURITY_FULL, 1);

for (const raw of [-1, 0, 1, 2, NaN, undefined, null]) {
  const mode = P.normalize(raw);
  if (raw === 0 || raw === 1) assert.equal(mode, raw);
  else assert.equal(mode, -1, `unknown value ${String(raw)} must fail closed`);
}
assert.equal(P.isFullAccess(1), true);
for (const mode of [-1, 0, 2]) assert.equal(P.isFullAccess(mode), false);
assert.equal(P.blocksRestricted(-1), true, 'unconfirmed mode stays restricted');
assert.equal(P.blocksRestricted(0), true);
assert.equal(P.blocksRestricted(1), false);
assert.equal(P.status(-1), '安全模式确认中');
assert.equal(P.status(0), '基础模式：增强功能不可用');
assert.equal(P.status(1), '完整体验模式');
for (const mode of [-1, 0]) {
  for (const allowed of [
    P.allowsPublicDictionary(mode),
    P.allowsCloudCandidates(mode),
    P.allowsMicrophone(mode),
    P.allowsClipboard(mode),
    P.allowsKeySound(mode),
  ])
    assert.equal(allowed, false, `restricted capability leaked in mode ${mode}`);
}
assert.equal(P.allowsPublicDictionary(1), true);
assert.equal(P.allowsCloudCandidates(1), true);
assert.equal(P.allowsMicrophone(1), true);
assert.equal(P.allowsClipboard(1), true);
assert.equal(P.allowsKeySound(1), true);

/* ------------------------------------------------------------ session stub */

class LocalStorage {
  constructor(initial) {
    this.values = new Map(Object.entries(initial || {}));
  }
  setOrCreate(key, value) {
    this.values.set(key, value);
  }
  get(key) {
    return this.values.get(key);
  }
}

function createSessionHarness() {
  const calls = {
    dictionary: 0,
    cloud: 0,
    voiceStart: 0,
    voiceStop: 0,
    voiceCancel: 0,
    soundPlay: 0,
    soundCreate: 0,
    boardOn: 0,
    boardOff: 0,
    boardGet: 0,
    boardSet: 0,
    startAbility: 0,
  };
  const settingsStore = new Map([
    ['enabled', false],
    ['public_updates', true],
    ['toolbar_actions', 'layout,emoji,voice,settings'],
    ['key_font_size', 22],
    ['swipe_symbols', true],
    ['key_sound', false],
    ['clipboard_history', '[]'],
  ]);
  const settings = {
    get: async (key, fallback) => (settingsStore.has(key) ? settingsStore.get(key) : fallback),
    put: async (key, value) => {
      settingsStore.set(key, value);
    },
    flush: async () => {},
  };
  const board = {
    on: () => {
      calls.boardOn++;
    },
    off: () => {
      calls.boardOff++;
    },
    getData: async () => {
      calls.boardGet++;
      return { getPrimaryText: () => 'clipboard text' };
    },
    setData: async () => {
      calls.boardSet++;
      return true;
    },
  };
  const cloudQueue = [];
  let cloudReply = Promise.resolve(['云候选']);
  class Voice {
    async start() {
      calls.voiceStart++;
    }
    async stop() {
      calls.voiceStop++;
      return voiceStopReply;
    }
    async cancel() {
      calls.voiceCancel++;
    }
    async setPolishMode() {}
  }
  let voiceStopReply = { rawText: 'raw', polishedText: 'polished' };
  class KeySound {
    constructor() {
      calls.soundCreate++;
    }
    play() {
      calls.soundPlay++;
    }
  }
  class ClipboardHistory {
    load() {}
    add() {}
    list() {
      return [];
    }
    get() {
      return 'item';
    }
    serialize() {
      return '[]';
    }
    pin() {}
    remove() {}
    clear() {}
  }
  const timers = new Map();
  let timerId = 0;
  const fakeSetTimeout = (callback, delay) => {
    if (delay === 180 || delay === 60) {
      timerId++;
      timers.set(timerId, { callback, cleared: false });
      return timerId;
    }
    return setTimeout(callback, Math.min(delay, 5));
  };
  const fakeClearTimeout = (handle) => {
    const entry = timers.get(handle);
    if (entry) entry.cleared = true;
    else clearTimeout(handle);
  };
  const exports = loadModule(ets('InputSession.ets'), {
    LocalStorage,
    ImeSecurityPolicy: P,
    IME_SECURITY_UNKNOWN: policyExports.IME_SECURITY_UNKNOWN,
    VoiceClient: Voice,
    KeySound,
    ClipboardHistory,
    pasteboard: {
      getSystemPasteboard: () => board,
      createData: (_type, text) => text,
      MIMETYPE_TEXT_PLAIN: 'text/plain',
    },
    preferences: { getPreferences: async () => settings },
    cloudCandidates: async () => {
      calls.cloud++;
      return cloudReply;
    },
    refreshPublicDictionary: async () => {
      calls.dictionary++;
      return { pending: false, revision: 'test', checked: 1 };
    },
    setTimeout: fakeSetTimeout,
    clearTimeout: fakeClearTimeout,
    initializeRime: async () => {},
    testRime: async () => true,
    inputMethodEngine: {
      ENTER_KEY_TYPE_UNSPECIFIED: 0,
      ENTER_KEY_TYPE_SEND: 1,
      ENTER_KEY_TYPE_SEARCH: 2,
      ENTER_KEY_TYPE_DONE: 3,
      ENTER_KEY_TYPE_NEXT: 4,
      ENTER_KEY_TYPE_GO: 5,
      ENTER_KEY_TYPE_NEWLINE: 6,
      PATTERN_PASSWORD: 10,
      PATTERN_PASSWORD_NUMBER: 11,
      PATTERN_PASSWORD_SCREEN_LOCK: 12,
      PATTERN_NEW_PASSWORD: 13,
    },
    rimeRequest: async () => ({
      session: 'test',
      revision: 1,
      input: '',
      preedit: '',
      candidates: [],
      commit: '',
      page: 0,
      hasNext: false,
    }),
  });
  const session = exports.inputSession;
  const state = exports.imeStorage;
  let abilityStarts = 0;
  const client = {
    getEditorAttribute: async () => ({ inputPattern: 0, bundleName: 'test.app', enterKeyType: 1 }),
    insertText: async () => true,
  };
  session.attach(
    {
      filesDir: '/test',
      cacheDir: '/cache',
      resourceManager: { getBooleanByName: () => true },
      startAbility: () => {
        calls.startAbility++;
        return Promise.resolve();
      },
    },
    {},
    client,
  );
  const pump = async () => {
    for (let i = 0; i < 30; i++) await Promise.resolve();
  };
  return {
    session,
    state,
    calls,
    settingsStore,
    timers,
    pump,
    cloudReply: (promise) => {
      cloudReply = promise;
    },
    voiceStopReply: (value) => {
      voiceStopReply = value;
    },
    setupFull() {
      session.setSecurityMode(1);
      state.setOrCreate('editorVerified', true);
      state.setOrCreate('chinese', true);
      state.setOrCreate('password', false);
      state.setOrCreate('pendingCommit', false);
      state.setOrCreate('cloudEnabled', true);
      state.setOrCreate('clipboardAutoRead', true);
      state.setOrCreate('keySound', false);
    },
  };
}

/* ------------------------------------------------- BASIC blocks everything */

{
  const h = createSessionHarness();
  await h.pump();
  h.session.setSecurityMode(0);
  assert.equal(h.state.get('securityMode'), 0);
  assert.equal(h.state.get('fullAccess'), false);
  assert.equal(h.state.get('securityStatus'), '基础模式：增强功能不可用');

  h.session.checkPublicDictionary(false);
  assert.equal(h.calls.dictionary, 0, 'BASIC must not trigger the public-dictionary HTTP update');
  assert.match(String(h.state.get('dictionaryStatus')), /基础模式/);

  h.session.toggleCloudCandidates();
  assert.equal(h.state.get('cloudEnabled'), false, 'BASIC cannot enable cloud candidates');
  assert.match(String(h.state.get('status')), /基础模式/);

  h.state.setOrCreate('clipboardAutoRead', true);
  h.session.watchClipboard();
  h.session.refreshClipboard();
  h.session.pasteClipboard();
  h.session.pasteClipboardItem('id');
  h.session.copyClipboardItem('id');
  await h.pump();
  assert.equal(h.calls.boardOn, 0, 'BASIC must not watch the system pasteboard');
  assert.equal(h.calls.boardGet, 0, 'BASIC must not read the system pasteboard');
  assert.equal(h.calls.boardSet, 0, 'BASIC must not write the system pasteboard');

  await h.session.startVoice(true);
  await h.pump();
  assert.equal(h.calls.voiceStart, 0, 'BASIC must never start microphone capture');

  h.session.toggleKeyOption('keySound');
  assert.equal(h.state.get('keySound'), false, 'BASIC cannot enable key sound');
  assert.equal(h.calls.soundPlay, 0, 'BASIC must not play the speaker');
  assert.equal(h.calls.soundCreate, 0);

  h.session.settings();
  h.session.authorizeClipboard();
  assert.equal(h.calls.startAbility, 0, 'BASIC cannot start another UIAbility');

  // prepareRime's automatic dictionary check is gated too.
  const generation = h.session.generation;
  h.session.prepareRime(
    { filesDir: '/test', cacheDir: '/cache', resourceManager: { getBooleanByName: () => true } },
    generation,
    true,
  );
  await h.pump();
  assert.equal(h.calls.dictionary, 0, 'BASIC prepareRime must not auto-check the dictionary');
  h.session.detach();
}

/* ------------------------------------ UNKNOWN (query failed) also restricted */

{
  const h = createSessionHarness();
  await h.pump();
  h.session.setSecurityMode(-1);
  assert.equal(h.state.get('securityStatus'), '安全模式确认中');
  h.session.checkPublicDictionary(true);
  h.session.toggleCloudCandidates();
  await h.session.startVoice(true);
  h.session.pasteClipboard();
  await h.pump();
  assert.equal(h.calls.dictionary, 0);
  assert.equal(h.calls.cloud, 0);
  assert.equal(h.calls.voiceStart, 0);
  assert.equal(h.calls.boardGet, 0);
  h.session.detach();
}

/* --------------------------------------- FULL keeps user prefs and defaults */

{
  const h = createSessionHarness();
  await h.pump();
  h.setupFull();
  assert.equal(h.state.get('cloudEnabled'), true);
  h.state.setOrCreate('cloudEnabled', false); // user default: cloud stays off
  h.session.toggleCloudCandidates();
  assert.equal(h.state.get('cloudEnabled'), true, 'FULL respects the user toggle');
  assert.equal(h.settingsStore.get('enabled'), true, 'FULL persists the user setting');
  assert.equal(h.state.get('dictionaryAuto'), true, 'FULL keeps the dictionary preference');
  h.session.detach();
}

/* ---------------------------- FULL -> BASIC invalidates timers / callbacks */

{
  const h = createSessionHarness();
  await h.pump();
  h.setupFull();
  h.session.encoding = 'nihao';
  h.session.candidateBase = 0;
  h.session.scheduleCloud();
  assert.equal(h.timers.size, 1, 'FULL schedules the cloud debounce');
  const timer = [...h.timers.values()][0];
  h.session.setSecurityMode(0);
  assert.equal(timer.cleared, true, 'FULL -> BASIC clears the cloud timer');
  timer.callback(); // even if it still fires, it must do nothing
  await h.pump();
  assert.equal(h.calls.cloud, 0, 'a stale cloud timer cannot query after BASIC');

  // In-flight reply completing after the switch must not update the candidates.
  h.setupFull();
  let resolveCloud;
  h.cloudReply(new Promise((resolve) => (resolveCloud = resolve)));
  h.session.encoding = 'nihao';
  h.session.candidateBase = 0;
  h.session.scheduleCloud();
  const pending = [...h.timers.values()].filter((entry) => !entry.cleared).pop();
  pending.callback();
  await h.pump();
  assert.equal(h.calls.cloud, 1);
  h.session.setSecurityMode(0);
  h.state.setOrCreate('candidates', ['本地']);
  resolveCloud(['云候选']);
  await h.pump();
  assert.deepEqual(h.state.get('candidates'), ['本地'], 'late cloud reply is ignored after BASIC');

  // A recognition result that resolves after the switch must not be inserted.
  h.setupFull();
  h.state.setOrCreate('voicePhase', 'recording');
  let resolveStop;
  h.voiceStopReply(new Promise((resolve) => (resolveStop = resolve)));
  const stopping = h.session.stopVoice();
  h.session.setSecurityMode(0);
  resolveStop({ rawText: '过期语音', polishedText: '过期语音' });
  await stopping;
  await h.pump();
  assert.equal(
    h.state.get('voicePhase'),
    'idle',
    'stale voice result does not enter review/insert',
  );
  assert.equal(h.state.get('voiceText'), '', 'stale voice text is discarded');
  h.session.detach();
}

/* --------------------------------------------- Ability registration pairing */

function createAbilityHarness() {
  const log = [];
  const engine = {
    securityMode: 0,
    throwOnQuery: false,
    throwOnSecurityWatch: false,
    onCalls: [],
    offCalls: [],
    on(type, callback) {
      if (type === 'securityModeChange' && this.throwOnSecurityWatch)
        throw new Error('watch unavailable');
      this.onCalls.push({ type, callback });
    },
    off(type, callback) {
      this.offCalls.push({ type, callback });
    },
    getSecurityMode() {
      log.push('getSecurityMode');
      if (this.throwOnQuery) throw new Error('not an input method application');
      return this.securityMode;
    },
    createPanel: async () => ({
      show: async () => {},
      hide: async () => {},
      setUiContent: async () => {},
    }),
    destroyPanel: async () => {},
  };
  const delegate = { on() {}, off() {} };
  class Ability {
    context = {
      filesDir: '/test',
      cacheDir: '/cache',
      resourceManager: { getBooleanByName: () => false },
    };
  }
  const setSecurityMode = [];
  const exports = loadModule(ets('OpenLessInputMethod.ets'), {
    InputMethodExtensionAbility: Ability,
    inputMethodEngine: {
      getInputMethodAbility: () => engine,
      getKeyboardDelegate: () => delegate,
      PanelType: { SOFT_KEYBOARD: 0 },
      PanelFlag: { FLG_FIXED: 0 },
    },
    display: { on() {}, off() {} },
    panelLayout: { attach: async () => {}, detach() {}, refresh: async () => {} },
    imeStorage: { setOrCreate() {}, get() {} },
    IME_SECURITY_UNKNOWN: policyExports.IME_SECURITY_UNKNOWN,
    inputSession: {
      setSecurityMode: (mode) => setSecurityMode.push(mode),
      detach() {},
      cancelVoice() {},
    },
    initializeRime: async () => {
      log.push('initializeRime');
    },
  });
  const ability = new exports.default();
  return { ability, engine, log, setSecurityMode };
}

{
  const h = createAbilityHarness();
  h.ability.onCreate();
  assert.deepEqual(h.setSecurityMode, [0], 'onCreate applies the queried BASIC mode');
  assert.equal(h.log[0], 'getSecurityMode', 'security mode is read before dictionary prewarm');
  assert.equal(h.log.includes('initializeRime'), true);
  assert.equal(h.engine.onCalls.filter((call) => call.type === 'securityModeChange').length, 1);
  const registered = h.engine.onCalls.find((call) => call.type === 'securityModeChange').callback;
  registered(1);
  assert.deepEqual(h.setSecurityMode, [0, 1], 'runtime mode change is forwarded');
  h.ability.onDestroy();
  assert.equal(h.engine.offCalls.filter((call) => call.type === 'securityModeChange').length, 1);
  assert.equal(
    h.engine.offCalls.find((call) => call.type === 'securityModeChange').callback,
    registered,
    'off pairs with the exact registered callback',
  );
  registered(0);
  assert.deepEqual(h.setSecurityMode, [0, 1], 'stale callback after destroy is ignored');
}

{
  const h = createAbilityHarness();
  h.engine.throwOnQuery = true;
  h.ability.onCreate();
  assert.deepEqual(h.setSecurityMode, [-1], 'a failed query stays UNKNOWN (fail closed)');
  h.ability.onDestroy();
}

{
  const h = createAbilityHarness();
  h.engine.securityMode = 1;
  h.engine.throwOnSecurityWatch = true;
  assert.doesNotThrow(
    () => h.ability.onCreate(),
    'watch failure must not disable the local keyboard',
  );
  assert.deepEqual(
    h.setSecurityMode,
    [-1],
    'unobserved revocation cannot leave FULL capabilities enabled',
  );
  assert.equal(
    h.log.includes('initializeRime'),
    true,
    'local dictionary prewarm remains available',
  );
  h.ability.onDestroy();
  assert.equal(
    h.engine.offCalls.some((call) => call.type === 'securityModeChange'),
    false,
  );
}

console.log(
  'Harmony IME security mode: policy, BASIC/UNKNOWN gating, FULL prefs, stale callbacks and Ability pairing passed',
);

/**
 * Harmony IME clipboard ownership (restricted-edit grant) contract tests.
 *
 * Executes the real `InputSession.ets` against a fixture that mirrors the
 * shared Rime engine (`app/mobile-ime/rime_engine.cpp`):
 * - `confirm` ignores its argument and only commits the *typed composition*;
 * - a commit stays pending until the host acknowledges (`ack`) or clears it;
 * - while pending, other operations throw (no silent ack/clear allowed);
 * - Chinese clipboard paste must keep the normal order: confirm typed
 *   composition -> write that commit -> ack -> write clipboard payload literal;
 * - `grant` only blocks not-yet-dispatched writes; an already dispatched host
 *   write settles its ack even if authorization was revoked meanwhile.
 *
 * Ordinary local typing carries no grant and keeps working in BASIC. Nothing is
 * retried or deleted when a grant is lost; the original typed text is offered
 * for explicit recovery through `retryCommit()`.
 */
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';
import { frontendPolicy } from './harmony-frontend-fixture.mjs';
import { ImeWriterOwner } from './harmony-ime-writer-fixture.mjs';

const ets = (name) =>
  readFileSync(
    new URL(`../../harmony/entry/src/main/ets/inputmethod/${name}`, import.meta.url),
    'utf8',
  )
    .replace(/\r\n/g, '\n')
    .replace(/^import .*;[ \t]*(?:\/\/.*)?\n/gm, '');

function loadModule(source, stubs) {
  const exports = {};
  vm.runInNewContext(
    ts.transpileModule(source, {
      compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
    }).outputText,
    { exports, console, ...frontendPolicy, ...stubs },
  );
  return exports;
}

const policyExports = loadModule(ets('ImeSecurityPolicy.ets'), {});
const P = policyExports.ImeSecurityPolicy;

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

/** Mirrors the shared C++ engine: typed composition, pending commit, ack/clear. */
function createRimeFixture(session) {
  const state = { input: '', preedit: '', pending: '', revision: 1 };
  const calls = [];
  const states = [];
  let confirmDeferred = null;
  const snap = () => {
    states.push({ input: state.input, preedit: state.preedit, pending: state.pending });
    return {
      session,
      revision: state.revision,
      input: state.input,
      preedit: state.preedit,
      candidates: state.preedit ? ['你'] : [],
      commit: state.pending,
      page: 0,
      hasNext: false,
    };
  };
  const request = async (operation, _session, argument) => {
    calls.push([operation, argument]);
    if (state.pending.length > 0 && !['ack', 'clear', 'state', 'candidates', 'destroy'].includes(operation)) {
      throw new Error('Rime commit requires acknowledgement');
    }
    switch (operation) {
      case 'key': {
        state.input += String.fromCharCode(Number(argument));
        state.preedit = '你';
        state.revision++;
        return snap();
      }
      case 'confirm': {
        if (confirmDeferred) {
          const deferred = confirmDeferred;
          confirmDeferred = null;
          await deferred.promise;
        }
        if (state.preedit) state.pending += state.preedit;
        state.input = '';
        state.preedit = '';
        state.revision++;
        return snap();
      }
      case 'ack':
        state.pending = '';
        state.revision++;
        return snap();
      case 'clear':
      case 'destroy':
        state.input = '';
        state.preedit = '';
        state.pending = '';
        state.revision++;
        return snap();
      default:
        return snap();
    }
  };
  return {
    request,
    calls,
    states,
    deferConfirm: () => {
      let resolve;
      const promise = new Promise((yes) => (resolve = yes));
      confirmDeferred = { promise, resolve };
      return resolve;
    },
    pending: () => state.pending,
    input: () => state.input,
    preedit: () => state.preedit,
    reset: () => {
      state.input = '';
      state.preedit = '';
      state.pending = '';
      state.revision++;
    },
    mark: () => calls.length,
    since: (mark) => calls.slice(mark),
  };
}

function createHarness() {
  const rime = createRimeFixture('test-1');
  const sessions = new Map();
  let created = 0;
  const calls = {
    deletes: [],
    reads: 0,
    writes: 0,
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
    has: async key => settingsStore.has(key),
    get: async (key, fallback) => (settingsStore.has(key) ? settingsStore.get(key) : fallback),
    put: async (key, value) => {
      settingsStore.set(key, value);
    },
    flush: async () => {},
  };
  const reads = [];
  const board = {
    on: () => {},
    off: () => {},
    getData: () => {
      calls.reads++;
      return new Promise((resolve, reject) => reads.push({ resolve, reject }));
    },
    setData: async () => {
      calls.writes++;
      return true;
    },
  };
  class Voice {
    async start() {}
    async stop() {
      return { rawText: '', polishedText: '' };
    }
    async cancel() {}
    async setPolishMode() {}
  }
  class KeySound {
    play() {}
    async dispose() {}
  }
  const exports = loadModule(ets('InputSession.ets'), {
    ...loadModule(ets('ImeTools.ets')),
    medicalFirstWordSync: () => '', medicalShardCachedForQuery: () => true, idiomWordsSync: () => [], idiomShardCachedForQuery: () => true,
    initIdiomCache() {}, initMedicalCache() {}, imeVocabularyDir: async () => '',
    maybeSyncContactsVocabulary: async () => {}, IME_CLIPBOARD_HISTORY_KEY: 'clipboard_history', IME_CLIPBOARD_EPOCH_KEY: 'clipboard_history_epoch',
    ImeVocabulary: class { matches() { return []; } clearChain() {} },
    ...loadModule(ets('ImeFuzzyPinyin.ts')),
    openImePreferences: async () => settings,
    idiomFocusChanged() {}, medicalFocusChanged() {},
    setTimeout,
    clearTimeout,
    LocalStorage,
    ImeSecurityPolicy: P,
    IME_SECURITY_UNKNOWN: policyExports.IME_SECURITY_UNKNOWN,
    VoiceClient: Voice,
    ImeWriterOwner,
    KeySound,
    ClipboardHistory: class {
      load() {}
      add() {}
      list() {
        return [];
      }
      get(id) {
        return id === 'row1' ? '历史剪贴板文本' : '';
      }
      serialize() {
        return '[]';
      }
      pin() {}
      remove() {}
      clear() {}
    },
    pasteboard: {
      getSystemPasteboard: () => board,
      createData: (_type, text) => text,
      MIMETYPE_TEXT_PLAIN: 'text/plain',
    },
    preferences: { removePreferencesFromCache: async () => {}, getPreferences: async () => settings },
    cloudCandidates: async () => [],
    refreshPublicDictionary: async () => ({ pending: false, revision: 'test', checked: 1 }),
    prepareNativeLexicon: async dir => dir,
    createNativePinyin: async () => {
      const id = `test-${++created}`;
      const engine = created === 1 ? rime : createRimeFixture(id);
      sessions.set(id, engine);
      return engine.request('state');
    },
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
    rimeRequest: async (operation, id, argument) => {
      const engine = sessions.get(id);
      assert.ok(engine, `unknown session ${id}`);
      if (operation === 'destroy') sessions.delete(id);
      return engine.request(operation, id, argument);
    },
  });
  const session = exports.inputSession;
  const state = exports.imeStorage;
  const inserted = [];
  let pendingInsert = null;
  const client = {
    getEditorAttribute: async () => ({ inputPattern: 0, bundleName: 'test.app', enterKeyType: 1 }),
    insertText: (text) => {
      inserted.push(text);
      if (pendingInsert) {
        const deferred = pendingInsert;
        pendingInsert = null;
        return deferred.promise;
      }
      return Promise.resolve(true);
    },
    deleteForward: async (count) => {
      calls.deletes.push(count);
      return true;
    },
  };
  session.attach(
    {
      filesDir: '/test',
      cacheDir: '/cache',
      resourceManager: { getBooleanByName: () => false },
      startAbility: () => Promise.resolve(),
    },
    {},
    client,
  );
  const pump = async () => {
    await new Promise(resolve => setImmediate(resolve));
  };
  const drain = async () => {
    await pump();
    await session.queue;
    await pump();
  };
  return {
    session,
    state,
    rime,
    inserted,
    calls,
    client,
    pump,
    drain,
    resolveRead: (index, text) => reads[index].resolve({ getPrimaryText: () => text }),
    rejectRead: (index, error) => reads[index].reject(error),
    deferInsert: () => {
      let resolve;
      const promise = new Promise((yes) => (resolve = yes));
      pendingInsert = { promise, resolve };
      return resolve;
    },
    attachNewHost: () => {
      const insertedNew = [];
      session.attach(
        {
          filesDir: '/new',
          cacheDir: '/cache-new',
          resourceManager: { getBooleanByName: () => false },
          startAbility: () => Promise.resolve(),
        },
        {},
        {
          getEditorAttribute: async () => ({
            inputPattern: 0,
            bundleName: 'new.app',
            enterKeyType: 1,
          }),
          insertText: (text) => {
            insertedNew.push(text);
            return Promise.resolve(true);
          },
          deleteForward: async () => true,
        },
      );
      return insertedNew;
    },
    full() {
      session.setSecurityMode(1);
      state.setOrCreate('editorVerified', true);
      state.setOrCreate('password', false);
      state.setOrCreate('pendingCommit', false);
      state.setOrCreate('chinese', true);
      state.setOrCreate('preedit', '');
    },
  };
}

const rimeStateOf = (h) => h.rime;

// Reuse the authorized read, never fetch a second time for a shortcut.
{
  const h = createHarness();
  await h.drain();
  h.full();
  h.session.clipboardPanelVisible = true;
  const reads = h.calls.reads;
  const data = { getPrimaryText: () => '快递单号：TEST1234567890' };
  h.session.applyClipboardText(data, 42, false);
  const row = h.state.get('clipboardSuggestions').find(item => item.kind === 'parcel');
  assert.ok(row);
  h.session.applyClipboardText(data, 42, false);
  assert.equal(h.state.get('clipboardSuggestions')[0].id, row.id);
  assert.equal(h.calls.reads, reads);
  h.session.setClipboardPanelVisible(false);
  assert.equal(h.state.get('clipboardSuggestions').length, 0);
  h.session.useClipboardSuggestion(row.id);
  await h.drain();
  assert.deepEqual(h.inserted, []);
  h.session.detach();
}

// Preview is read-only. A row is single-use and cannot cross an editor switch.
for (const replace of [false, true]) {
  const h = createHarness();
  await h.drain();
  h.full();
  h.session.pasteClipboard(true);
  h.resolveRead(0, '快递单号：TEST1234567890');
  await h.drain();
  assert.deepEqual(h.inserted, []);
  const row = h.state.get('clipboardSuggestions').find(item => item.kind === 'parcel');
  assert.ok(row);
  let replacement = [];
  if (replace) {
    h.session.detach();
    replacement = h.attachNewHost();
    await h.drain();
    h.full();
  }
  h.session.useClipboardSuggestion(row.id);
  h.session.useClipboardSuggestion(row.id);
  await h.drain();
  assert.deepEqual(h.inserted, replace ? [] : ['TEST1234567890']);
  assert.deepEqual(replacement, []);
  h.session.detach();
}

/* ------------------------------- FULL keeps the normal Chinese order */

{
  const h = createHarness();
  await h.drain();
  h.full();
  h.rime.reset();
  const keyMark = h.rime.mark();
  h.session.insert('n'); // typed pinyin composition
  await h.drain();
  assert.deepEqual(
    h.rime.since(keyMark).map((c) => c[0]),
    ['key'],
    'typed composition feeds Rime key only',
  );
  assert.equal(h.rime.preedit(), '你');

  const mark = h.rime.mark();
  h.session.pasteClipboard();
  h.resolveRead(0, 'clipboard payload');
  await h.drain();

  assert.deepEqual(
    h.rime.since(mark).map((c) => c[0]),
    ['confirm', 'ack'],
    'clipboard paste confirms the typed composition, acks it, then writes the payload',
  );
  assert.deepEqual(
    h.inserted,
    ['你', 'clipboard payload'],
    'typed composition is written first, clipboard payload second',
  );
  assert.equal(h.rime.pending(), '', 'ack settles the issued typed commit');
  assert.equal(
    h.rime.states.some(
      (snapshot) =>
        snapshot.pending.includes('clipboard payload') ||
        snapshot.preedit.includes('clipboard payload') ||
        snapshot.input.includes('clipboard payload'),
    ),
    false,
    'clipboard payload never enters the Rime engine',
  );
  assert.deepEqual(h.calls.deletes, []);
}

{
  // Without a typed composition the confirm is a no-op; only the literal payload is written.
  const h = createHarness();
  await h.drain();
  h.full();
  h.rime.reset();
  const mark = h.rime.mark();
  h.session.pasteClipboard();
  h.resolveRead(0, 'hello world');
  await h.drain();
  assert.deepEqual(
    h.rime.since(mark).map((c) => c[0]),
    ['confirm'],
    'no-commit confirm is not acked',
  );
  assert.deepEqual(h.inserted, ['hello world']);
  assert.equal(h.rime.pending(), '');
}

{
  // A single ASCII clipboard letter in Chinese mode must stay literal, not a pinyin key.
  const h = createHarness();
  await h.drain();
  h.full();
  h.rime.reset();
  h.state.setOrCreate('preedit', '');
  const mark = h.rime.mark();
  h.session.pasteClipboard();
  h.resolveRead(0, 'a');
  await h.drain();
  assert.deepEqual(
    h.rime.since(mark).map((c) => c[0]),
    ['confirm'],
    'letter clipboard is literal, no key op',
  );
  assert.deepEqual(h.inserted, ['a']);
  assert.equal(h.rime.preedit(), '', 'clipboard letter does not pollute the preedit');
}

{
  // Clipboard apostrophes are literal too, not the keyboard's pinyin delimiter.
  const h = createHarness();
  await h.drain();
  h.full();
  h.rime.reset();
  h.session.insert('n');
  await h.drain();
  const mark = h.rime.mark();
  h.session.pasteClipboard();
  h.resolveRead(0, "'");
  await h.drain();
  assert.deepEqual(
    h.rime.since(mark).map((c) => c[0]),
    ['confirm', 'ack'],
  );
  assert.deepEqual(h.inserted, ['你', "'"], 'clipboard delimiter remains opaque text');
  assert.equal(h.rime.pending(), '');
  assert.equal(h.rime.preedit(), '');
}

/* ------------------------- revocation after confirm keeps typed pending */

{
  const h = createHarness();
  await h.drain();
  h.full();
  h.rime.reset();
  h.session.insert('n');
  await h.drain();
  const confirm = h.rime.deferConfirm();
  const mark = h.rime.mark();
  h.session.pasteClipboard();
  h.resolveRead(0, 'clipboard payload');
  await h.pump();
  assert.ok(
    h.rime.since(mark).some((c) => c[0] === 'confirm'),
    'real confirm boundary reached',
  );

  h.session.setSecurityMode(0);
  confirm();
  await h.drain();

  assert.deepEqual(h.inserted, [], 'revoked before host write: nothing is inserted');
  assert.equal(h.rime.pending(), '你', 'the original typed commit stays pending in the engine');
  assert.equal(h.state.get('pendingCommit'), true);
  assert.equal(
    h.state.get('commitNeedsConfirmation'),
    true,
    'panel pending bar can offer recovery',
  );
  assert.match(String(h.state.get('status')), /原输入待确认/);
  assert.deepEqual(
    h.rime.since(mark).map((c) => c[0]),
    ['confirm'],
    'no automatic ack/clear and no payload write after revocation',
  );
  assert.deepEqual(h.calls.deletes, []);

  // Explicit user recovery: retry writes only the original typed composition.
  h.session.retryCommit();
  await h.drain();
  assert.deepEqual(h.inserted, ['你'], 'retry writes the original typed commit exactly once');
  assert.equal(h.rime.pending(), '', 'retry settles the pending commit');
  assert.deepEqual(h.calls.deletes, []);
  const afterRetry = h.inserted.length;

  // Ordinary typing continues in BASIC; the clipboard payload never appears.
  h.session.insert('b');
  await h.drain();
  assert.ok(
    h.rime.calls.some((call) => call[0] === 'key' && call[1] === '98'),
    'ordinary key works after recovery',
  );
  assert.equal(h.inserted.length, afterRetry, 'clipboard payload is never replayed');
  assert.equal(h.inserted.includes('clipboard payload'), false);
}

/* --------------- already dispatched host write settles ack (late success) */

{
  const h = createHarness();
  await h.drain();
  h.full();
  h.rime.reset();
  h.session.insert('n');
  await h.drain();
  h.session.pasteClipboard();
  h.resolveRead(0, 'clipboard payload');
  const finishTypedWrite = h.deferInsert();
  await h.pump();
  assert.deepEqual(h.inserted, ['你'], 'typed commit host write is dispatched while still FULL');

  h.session.setSecurityMode(0);
  finishTypedWrite(true);
  await h.drain();

  assert.deepEqual(
    h.inserted,
    ['你'],
    'a late true is not reclassified as unsent; payload is dropped',
  );
  assert.equal(h.inserted.includes('clipboard payload'), false);
  assert.equal(h.rime.pending(), '', 'ack settled the issued typed commit once');
  assert.deepEqual(h.calls.deletes, []);

  // The settled word cannot be revived by a later ordinary operation.
  h.session.insert('b');
  await h.drain();
  assert.deepEqual(h.inserted, ['你'], 'no duplicate typed commit after settlement');
}

/* -------------- already dispatched host write fails: pending stays, no retry */

{
  const h = createHarness();
  await h.drain();
  h.full();
  h.rime.reset();
  h.session.insert('n');
  await h.drain();
  h.session.pasteClipboard();
  h.resolveRead(0, 'clipboard payload');
  const failTypedWrite = h.deferInsert();
  await h.pump();
  h.session.setSecurityMode(0);
  failTypedWrite(false);
  await h.drain();

  assert.deepEqual(h.inserted, ['你'], 'the failed host write is not retried automatically');
  assert.equal(h.rime.pending(), '你', 'the original typed commit remains pending');
  assert.equal(h.state.get('commitNeedsConfirmation'), true);
  assert.equal(h.inserted.includes('clipboard payload'), false);
  assert.equal(
    h.rime.calls.filter((c) => c[0] === 'ack').length,
    0,
    'a failed write is not settled with ack',
  );

  h.session.retryCommit();
  await h.drain();
  assert.deepEqual(
    h.inserted,
    ['你', '你'],
    'explicit retry writes the original typed commit once',
  );
  assert.equal(h.rime.pending(), '');
  assert.equal(h.inserted.includes('clipboard payload'), false);
}

/* ------------------------------------------------ clipboard revocation basics */

{
  // Read in flight, then BASIC: no host write.
  const h = createHarness();
  await h.drain();
  h.full();
  h.session.pasteClipboard();
  h.session.setSecurityMode(0);
  h.resolveRead(0, 'secret');
  await h.drain();
  assert.deepEqual(h.inserted, []);
  assert.deepEqual(h.calls.deletes, []);
}

{
  // FULL -> BASIC -> FULL: an old read must not revive.
  const h = createHarness();
  await h.drain();
  h.full();
  h.session.pasteClipboard();
  h.session.setSecurityMode(0);
  h.session.setSecurityMode(1);
  h.resolveRead(0, 'stale');
  await h.drain();
  assert.deepEqual(h.inserted, []);
}

{
  // Late rejection after revocation must not rewrite the clipboard status.
  const h = createHarness();
  await h.drain();
  h.full();
  h.session.pasteClipboard();
  h.session.setSecurityMode(0);
  const status = h.state.get('clipboardStatus');
  h.rejectRead(0, new Error('denied'));
  await h.drain();
  assert.equal(h.state.get('clipboardStatus'), status);
}

{
  // History paste queued behind the edit queue, then revoked before it runs.
  const h = createHarness();
  await h.drain();
  h.full();
  h.session.pasteClipboardItem('row1');
  h.session.setSecurityMode(0);
  await h.drain();
  assert.deepEqual(h.inserted, []);
  assert.deepEqual(h.calls.deletes, []);
}

{
  // Target replacement: the grant is bound to the original connection.
  const h = createHarness();
  await h.drain();
  h.full();
  h.session.pasteClipboard();
  h.session.detach();
  h.resolveRead(0, 'other field');
  await h.drain();
  assert.deepEqual(h.inserted, []);
}

/* ------------------------------------ EN path and ordinary BASIC typing */

{
  // English clipboard is a direct literal write; it never touches Rime.
  const h = createHarness();
  await h.drain();
  h.full();
  h.state.setOrCreate('chinese', false);
  const mark = h.rime.mark();
  h.session.pasteClipboard();
  h.resolveRead(0, 'english payload');
  await h.drain();
  assert.deepEqual(h.inserted, ['english payload']);
  assert.deepEqual(h.rime.since(mark), []);
}

{
  // Ordinary typing keeps working in BASIC (no grant path).
  const h = createHarness();
  await h.drain();
  h.session.setSecurityMode(0);
  h.state.setOrCreate('chinese', true);
  h.session.insert('n');
  await h.drain();
  assert.ok(h.rime.calls.some((call) => call[0] === 'key' && call[1] === '110'));
  h.state.setOrCreate('chinese', false);
  h.session.insert('b');
  await h.drain();
  assert.deepEqual(h.inserted, ['b']);
}

/* ------- detached restricted typed write must not touch the replacement host */

{
  const h = createHarness();
  await h.drain();
  h.full();
  h.rime.reset();
  h.session.insert('n'); // typed composition under the old host
  await h.drain();
  h.session.pasteClipboard();
  h.resolveRead(0, 'clipboard payload');
  const finishOldWrite = h.deferInsert();
  await h.pump();
  assert.deepEqual(h.inserted, ['你'], 'old host typed write was dispatched');

  // The target flips while that typed write is still in flight.
  h.session.detach();
  const newInserted = h.attachNewHost();
  await h.pump();
  await h.session.queue;
  await h.pump();
  const attachedStatus = String(h.state.get('status') ?? '');
  const attachedPreedit = String(h.state.get('preedit') ?? '');
  assert.equal(h.state.get('rimeReady'), true, 'replacement engine started');
  assert.equal(h.state.get('pendingCommit'), false, 'fresh host starts without a pending commit');
  assert.equal(h.state.get('commitNeedsConfirmation'), false);

  // The old write reports failure after the switch: the old pending must not be
  // published into the new target (no pending/preedit/status overwrite).
  finishOldWrite(false);
  await h.pump();
  await new Promise((resolve) => setTimeout(resolve, 20));
  await h.pump();

  assert.deepEqual(newInserted, [], 'replacement host receives neither typed commit nor payload');
  assert.deepEqual(h.inserted, ['你'], 'old host was only written before the switch');
  assert.equal(h.state.get('pendingCommit'), false, 'old pending cannot reappear on the new host');
  assert.equal(h.state.get('commitNeedsConfirmation'), false);
  assert.equal(
    String(h.state.get('preedit') ?? ''),
    attachedPreedit,
    'old preedit cannot overwrite the new host',
  );
  assert.equal(
    String(h.state.get('status') ?? ''),
    attachedStatus,
    'old revocation status cannot overwrite the new host',
  );
  assert.equal(String(h.state.get('status')).includes('原输入待确认'), false);
  assert.deepEqual(h.calls.deletes, []);
}

/* --- detached ordinary literal typed write: no late ack and no payload write */

{
  const h = createHarness();
  await h.drain();
  h.full();
  h.rime.reset();
  h.session.insert('n'); // typed composition
  await h.drain();
  const mark = h.rime.mark();
  h.session.insert('。'); // ordinary (non-grant) Chinese literal
  const finishOldWrite = h.deferInsert();
  await h.pump();
  assert.deepEqual(h.inserted, ['你'], 'ordinary literal path dispatched the typed commit');

  // Detach while the typed write is in flight; the host may be replaced.
  h.session.detach();
  const newInserted = h.attachNewHost();
  await h.pump();
  await h.session.queue;
  await h.pump();
  const ackBefore = h.rime.since(mark).filter((call) => call[0] === 'ack').length;

  finishOldWrite(true);
  await h.pump();
  await new Promise((resolve) => setTimeout(resolve, 20));
  await h.pump();

  assert.deepEqual(
    h.inserted,
    ['你'],
    'a late true after detach writes nothing more to the old host',
  );
  assert.deepEqual(newInserted, [], 'the literal payload is not written to the new host either');
  assert.equal(
    h.rime.since(mark).filter((call) => call[0] === 'ack').length,
    ackBefore,
    'no ack is issued after the owner changed',
  );
  assert.equal(h.inserted.includes('。'), false);
  assert.deepEqual(h.calls.deletes, []);
}

console.log(
  'Harmony IME clipboard ownership: Rime order, typed-pending recovery, settle-ack, detached-target guards and BASIC typing passed',
);

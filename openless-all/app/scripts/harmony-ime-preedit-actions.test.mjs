import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';
import { frontendPolicy } from './harmony-frontend-fixture.mjs';
import { ImeWriterOwner } from './harmony-ime-writer-fixture.mjs';

// Execute production InputSession. The Rime fixture mirrors existing C++
// external/clear/ack semantics, not schema-dependent Return-key behavior.
const source = (name) =>
  readFileSync(
    new URL(`../../harmony/entry/src/main/ets/inputmethod/${name}`, import.meta.url),
    'utf8',
  )
    .replace(/\r\n/g, '\n')
    .replace(/^import .*;[ \t]*(?:\/\/.*)?\n/gm, '');
const load = (text, stubs = {}) => {
  const exports = {};
  vm.runInNewContext(
    ts.transpileModule(text, {
      compilerOptions: {
        target: ts.ScriptTarget.ES2022,
        module: ts.ModuleKind.CommonJS,
      },
    }).outputText,
    { exports, console, ...frontendPolicy, ...stubs },
  );
  return exports;
};
const policy = load(source('ImeSecurityPolicy.ets'));
const deferred = () => {
  let resolve;
  const promise = new Promise((yes) => {
    resolve = yes;
  });
  return { promise, resolve };
};
class Storage {
  constructor(initial) {
    this.values = new Map(Object.entries(initial));
  }
  get(key) {
    return this.values.get(key);
  }
  setOrCreate(key, value) {
    this.values.set(key, value);
  }
}
const pumpUntil = async (predicate) => {
  for (let i = 0; i < 100; i++) {
    if (predicate()) return;
    await Promise.resolve();
  }
  assert.fail('expected deferred operation did not start');
};

function host() {
  const native = { input: "ni'hao", preedit: 'ni hao', pending: '', revision: 7 };
  const calls = [],
    writes = [],
    newWrites = [];
  let beforeRequest = async () => {};
  let insert = async () => true;
  const snapshot = () => ({
    session: 'test',
    revision: native.revision,
    input: native.input,
    preedit: native.preedit,
    commit: native.pending,
    candidates: native.input ? ['你好'] : [],
    page: 0,
    hasNext: false,
  });
  const request = async (op, _session, argument) => {
    calls.push([op, argument]);
    await beforeRequest(op);
    if (native.pending && !['state', 'clear', 'ack'].includes(op)) throw Error('pending commit');
    if (op === 'external') {
      const separator = argument.indexOf('@');
      const revision = Number(argument.slice(0, separator));
      const text = argument.slice(separator + 1);
      if (
        revision !== native.revision ||
        !text ||
        Buffer.byteLength(text) > 512 ||
        /[\r\n\t]/.test(text)
      ) {
        throw Error('External candidate is stale or invalid');
      }
      native.input = '';
      native.preedit = '';
      native.pending = text;
    } else if (op === 'clear') {
      native.input = '';
      native.preedit = '';
      native.pending = '';
    } else if (op === 'ack') native.pending = '';
    else if (op !== 'state') throw Error(`unexpected operation ${op}`);
    if (op !== 'state') native.revision++;
    return snapshot();
  };
  const exports = load(source('InputSession.ets'), {
    ...policy,
    ...load(source('ImeTools.ets')),
    ...load(source('ImeFuzzyPinyin.ts')),
    ImeVocabulary: class { clearChain() {} },
    idiomFocusChanged() {},
    medicalFocusChanged() {},
    medicalFirstWordSync: () => '',
    medicalShardCachedForQuery: () => true,
    LocalStorage: Storage,
    VoiceClient: class {},
    ImeWriterOwner,
    inputMethodEngine: { ENTER_KEY_TYPE_UNSPECIFIED: 0 },
    rimeRequest: request,
    setTimeout: (callback) => setTimeout(callback, 1),
    clearTimeout,
  });
  const session = exports.inputSession,
    state = exports.imeStorage;
  const client = {
    insertText: async (text) => {
      writes.push(text);
      return insert(text);
    },
  };
  session.client = client;
  session.rimeSession = 'test';
  session.generation = 3;
  session.queueEpoch = 4;
  state.setOrCreate('connected', true);
  state.setOrCreate('editorVerified', true);
  state.setOrCreate('rimeReady', true);
  session.setSecurityMode(policy.IME_SECURITY_BASIC);
  session.publish(snapshot());
  const replaceOwner = () => {
    session.client = {
      insertText: async (text) => {
        newWrites.push(text);
        return true;
      },
    };
    session.generation++;
    session.queueEpoch++;
  };
  return {
    session,
    state,
    native,
    calls,
    writes,
    newWrites,
    replaceOwner,
    before: (callback) => {
      beforeRequest = callback;
    },
    insertWith: (callback) => {
      insert = callback;
    },
    seed: (input) => {
      native.input = input;
      native.preedit = input;
      native.revision++;
      session.publish(snapshot());
    },
    drain: async () => {
      await session.queue;
    },
  };
}

{
  const h = host();
  h.session.clearPreedit('ni hao');
  await h.drain();
  assert.deepEqual(
    h.calls.map(([op]) => op),
    ['clear'],
  );
  assert.deepEqual(h.writes, [], 'clear encoding must never edit host text');
  assert.equal(h.state.get('preedit'), '');
  assert.equal(h.state.get('pendingCommit'), false);
}
{
  const h = host();
  h.session.commitRawPreedit('ni hao');
  await h.drain();
  assert.deepEqual(h.calls, [
    ['external', "7@ni'hao"],
    ['ack', undefined],
  ]);
  assert.deepEqual(h.writes, ["ni'hao"], 'raw encoding retains apostrophe, not translated preedit');
  assert.equal(h.state.get('pendingCommit'), false);
  assert.equal(h.state.get('preedit'), '');
  assert.equal(h.state.get('fullAccess'), false, 'local actions work in BASIC');
}
for (const action of ['clearPreedit', 'commitRawPreedit']) {
  for (const [key, value] of [
    ['pendingCommit', true],
    ['commitNeedsConfirmation', true],
    ['writeInFlight', true],
    ['password', true],
    ['chinese', false],
    ['rimeReady', false],
    ['voicePhase', 'recording'],
  ]) {
    const h = host();
    h.state.setOrCreate(key, value);
    h.session[action]('ni hao');
    await h.drain();
    assert.deepEqual(h.calls, [], `${action} must reject ${key}`);
    assert.deepEqual(h.writes, []);
  }
  {
    const h = host();
    h.session[action]('stale displayed input');
    await h.drain();
    assert.deepEqual(h.calls, []);
  }
  {
    const h = host(),
      gate = deferred();
    h.session.queue = gate.promise;
    h.session[action]('ni hao');
    h.seed('new');
    gate.resolve();
    await h.drain();
    assert.deepEqual(h.calls, [], 'queued stale action must not clear/commit a newer revision');
    assert.equal(h.state.get('preedit'), 'new');
  }
  {
    const h = host(),
      gate = deferred();
    h.session.queue = gate.promise;
    h.session[action]('ni hao');
    h.replaceOwner();
    gate.resolve();
    await h.drain();
    assert.deepEqual(h.calls, [], 'old queued action must not target replacement owner');
  }
  {
    const h = host(),
      gate = deferred();
    h.session.queue = gate.promise;
    h.session[action]('ni hao');
    h.session.queueEpoch++;
    gate.resolve();
    await h.drain();
    assert.deepEqual(h.calls, [], 'explicit recovery epoch revokes queued action');
  }
  {
    const h = host(),
      gate = deferred();
    h.session.queue = gate.promise;
    h.session[action]('ni hao');
    h.state.setOrCreate('pendingCommit', true);
    gate.resolve();
    await h.drain();
    assert.deepEqual(h.calls, [], 'pending introduced while queued must not be cleared');
  }
  {
    const h = host();
    h.session[action]('ni hao');
    h.session[action]('ni hao');
    await h.drain();
    assert.equal(
      h.calls.filter(([op]) => op === (action === 'clearPreedit' ? 'clear' : 'external')).length,
      1,
    );
    assert.ok(h.writes.length <= 1, 'double click cannot duplicate commit');
  }
}
for (const [action, operation] of [
  ['commitRawPreedit', 'external'],
  ['clearPreedit', 'clear'],
]) {
  const h = host(),
    gate = deferred();
  h.before(async (op) => {
    if (op === operation) await gate.promise;
  });
  h.session[action]('ni hao');
  await pumpUntil(() => h.calls.length > 0);
  h.replaceOwner();
  h.state.setOrCreate('preedit', 'replacement editor');
  gate.resolve();
  await h.drain();
  assert.deepEqual(h.writes, []);
  assert.deepEqual(h.newWrites, []);
  assert.equal(
    h.state.get('preedit'),
    'replacement editor',
    'old native reply cannot publish into new owner',
  );
}
{
  const h = host(),
    gate = deferred();
  h.insertWith(() => gate.promise);
  h.session.commitRawPreedit('ni hao');
  await pumpUntil(() => h.writes.length > 0);
  h.replaceOwner();
  h.state.setOrCreate('preedit', 'replacement editor');
  gate.resolve(true);
  await h.drain();
  assert.deepEqual(h.writes, ["ni'hao"]);
  assert.deepEqual(h.newWrites, []);
  assert.equal(
    h.calls.filter(([op]) => op === 'ack').length,
    0,
    'old dispatched reply cannot ack newer session',
  );
  assert.equal(h.state.get('preedit'), 'replacement editor');
}
{
  const h = host();
  h.insertWith(async () => false);
  h.session.commitRawPreedit('ni hao');
  await h.drain();
  assert.equal(h.state.get('pendingCommit'), true);
  assert.equal(h.state.get('commitNeedsConfirmation'), true);
  assert.equal(
    h.native.pending,
    "ni'hao",
    'uncertain raw commit is retained for explicit recovery',
  );
  h.session.clearPreedit('ni hao');
  h.session.commitRawPreedit('ni hao');
  await h.drain();
  assert.deepEqual(h.writes, ["ni'hao"], 'uncertain write must never be auto-replayed');
  assert.deepEqual(
    h.calls.map(([op]) => op),
    ['external'],
  );
}
{
  const h = host();
  h.native.revision++;
  h.session.commitRawPreedit('ni hao');
  await h.drain();
  assert.deepEqual(h.writes, [], 'native revision check rejects stale external before host write');
  assert.equal(h.native.input, "ni'hao", 'stale native revision cannot clear original input');
}
{
  const h = host();
  h.seed('a'.repeat(513));
  h.session.commitRawPreedit(h.state.get('preedit'));
  await h.drain();
  assert.deepEqual(h.calls, []);
  assert.equal(h.state.get('status'), '编码过长，请分段输入');
}
console.log(
  'Harmony preedit actions: exact raw input, local clear, BASIC, stale revisions, owner and pending safety passed',
);

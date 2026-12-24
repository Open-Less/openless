// Replay actual InputSession rail methods with a delayed native reply, no device.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const ts = require('typescript');
const path = require('node:path');
const source = fs.readFileSync(path.join(__dirname, '../entry/src/main/ets/inputmethod/InputSession.ets'), 'utf8');
const methods = source.slice(source.indexOf('  nativeRail():'), source.indexOf('  expandedToggleMode():'));
const js = ts.transpileModule(`class Rail { ${methods} }`, { compilerOptions: { target: ts.ScriptTarget.ES2020 } }).outputText;

async function check(fail) {
  const storage = new Map([['preedit', 'nihao'], ['expandedFilterCandidates', ['旧']]]);
  storage.setOrCreate = storage.set.bind(storage);
  const calls = [], paints = [];
  let resolve;
  const pending = new Promise(done => { resolve = done; });
  const request = async (_, id, argument) => {
    calls.push(argument);
    if (calls.length === 1) return pending;
    if (fail) throw new Error('synthetic failure');
    return { revision: 12, candidates: ['你好'] };
  };
  const Rail = new Function('imeStorage', 'rimeRequest', 'pinyinRemainder', js + '\nreturn Rail;')(storage, request, () => '');
  const session = Object.assign(new Rail(), { queue: Promise.resolve(), encoding: 'nihao', rimeSession: 'native:test', candidateRevision: 10,
    finishPublish(state) { this.candidateRevision = state.revision; paints.push(state.candidates); } });
  session.expandedFilter('nihao', 'ni');
  await Promise.resolve();
  session.expandedFilter('nihao', "ni'hao");
  resolve({ revision: 11, candidates: ['你'] });
  await session.queue;
  assert.deepEqual(calls, ['10@ni', "11@ni'hao"]);
  assert.deepEqual(paints, fail ? [] : [['你好']]);
  assert.deepEqual(storage.get('expandedFilterCandidates'), fail ? [] : ['你好']);
  if (fail) {
    assert.notEqual(session.nativeRailRevision, session.candidateRevision);
    assert.match(storage.get('status'), /失败/);
  }
}

function makePendingSession({ pendingCommit = false, deferred = false } = {}) {
  const storage = new Map([
    ['preedit', 'nihao'],
    ['expandedFilterPrefix', ''],
    ['expandedFilterCandidates', ['原候选A', '原候选B']],
    ['pendingCommit', pendingCommit],
    ['status', 'OpenLess 原生拼音'],
  ]);
  storage.setOrCreate = storage.set.bind(storage);
  const calls = [], paints = [];
  let resolveReq;
  const pending = new Promise(done => { resolveReq = done; });
  const request = async (_, id, argument) => {
    calls.push(argument);
    if (deferred) return pending;
    return { revision: 11, candidates: ['你好', '你'] };
  };
  const Rail = new Function('imeStorage', 'rimeRequest', 'pinyinRemainder', js + '\nreturn Rail;')(storage, request, () => '');
  const session = Object.assign(new Rail(), {
    queue: Promise.resolve(), encoding: 'nihao', rimeSession: 'native:test',
    candidateRevision: 10, generation: 0, queueEpoch: 0, candidateLease: 0,
    exposedCandidates: ['原候选A', '原候选B'],
    live: undefined, liveQuarantined: false,
    finishPublish(state) { this.candidateRevision = state.revision; paints.push(state.candidates); },
  });
  return { storage, calls, paints, session, resolveReq: value => resolveReq(value) };
}

async function checkPendingCommitAtTap() {
  const { storage, calls, paints, session } = makePendingSession({ pendingCommit: true });
  session.expandedFilter('nihao', 'ni');
  await session.queue;
  assert.deepEqual(calls, [], 'pendingCommit at tap: no request');
  assert.deepEqual(paints, [], 'pendingCommit at tap: nothing painted');
  assert.equal(storage.get('expandedFilterPrefix'), '', 'pendingCommit at tap: prefix unchanged');
  assert.deepEqual(storage.get('expandedFilterCandidates'), ['原候选A', '原候选B']);
  assert.equal(session.candidateRevision, 10);
  assert.equal(session.nativeRailRevision, -1);
}

async function checkPendingCommitMidFlight() {
  const { storage, calls, paints, session, resolveReq } = makePendingSession({ deferred: true });
  session.expandedFilter('nihao', 'ni');
  await Promise.resolve(); await Promise.resolve();
  storage.set('pendingCommit', true);
  resolveReq({ revision: 11, candidates: ['你好'] });
  await session.queue;
  assert.deepEqual(calls, ['10@ni']);
  assert.deepEqual(paints, [], 'mid-flight pendingCommit: no paint');
  assert.equal(session.candidateRevision, 11, 'mid-flight pendingCommit: revision adopted');
  assert.equal(storage.get('expandedFilterPrefix'), 'ni');
  assert.deepEqual(storage.get('expandedFilterCandidates'), [], 'mid-flight pendingCommit: rows not repopulated');
}

// Stale-context negatives: each also sets pendingCommit=true, so any
// ignored reply exercises the shared else-ignore plus pendingCommit guard.
async function checkIgnored(label, mutate, expectedRevision = 10) {
  const { storage, calls, paints, session, resolveReq } = makePendingSession({ deferred: true });
  session.expandedFilter('nihao', 'ni');
  await Promise.resolve(); await Promise.resolve();
  storage.set('pendingCommit', true);
  mutate(session);
  resolveReq({ revision: 11, candidates: ['你好'] });
  await session.queue;
  assert.deepEqual(calls, ['10@ni'], `${label}: call`);
  assert.deepEqual(paints, [], `${label}: no paint`);
  assert.equal(session.candidateRevision, expectedRevision, `${label}: revision`);
}

async function checkNullAndNonNativePending() {
  // null is never blocked by pendingCommit (native path).
  {
    const { storage, session } = makePendingSession({ pendingCommit: true });
    storage.set('expandedFilterPrefix', 'ni');
    session.expandedFilter('nihao', null);
    await session.queue;
    assert.equal(storage.get('expandedFilterPrefix'), '', 'null: prefix cleared despite pendingCommit');
    assert.deepEqual(storage.get('expandedFilterCandidates'), [], 'null: rows cleared despite pendingCommit');
  }
  // Non-native path is not blocked by pendingCommit.
  {
    const { storage, session } = makePendingSession({ pendingCommit: true });
    session.rimeSession = 'local:test';
    session.encoding = "ni'hao";
    session.preeditCursor = () => -1;
    session.expandedFilter("ni'hao", 'ni');
    await session.queue;
    assert.equal(storage.get('expandedFilterPrefix'), "ni'hao", 'non-native: pendingCommit does not block');
  }
}

const staleCases = [
  ['stale session', s => { s.rimeSession = 'native:other'; }],
  ['generation changed', s => { s.generation++; }],
  ['epoch changed', s => { s.queueEpoch++; }],
  ['encoding changed', s => { s.encoding = 'wohao'; }],
  ['revision already advanced', s => { s.candidateRevision = 20; }, 20],
];

check(false).then(() => check(true))
  .then(() => checkPendingCommitAtTap())
  .then(() => checkPendingCommitMidFlight())
  .then(async () => { for (const [label, mutate, expected] of staleCases) await checkIgnored(label, mutate, expected); })
  .then(() => checkNullAndNonNativePending())
  .then(() => console.log('native rail latest-only, failure isolation and pendingCommit guards passed'));

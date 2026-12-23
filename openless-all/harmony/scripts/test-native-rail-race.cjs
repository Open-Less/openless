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
check(false).then(() => check(true)).then(() => console.log('native rail latest-only and failure isolation passed'));

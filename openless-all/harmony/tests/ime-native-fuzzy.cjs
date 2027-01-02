'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const ts = require('typescript');
function load(name) {
  const source = fs.readFileSync(path.join(__dirname, '../entry/src/main/ets/inputmethod', name), 'utf8');
  const exports = {};
  const options = { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 };
  new Function('exports', ts.transpileModule(source, { compilerOptions: options }).outputText)(exports);
  return exports;
}
const { nativeFuzzySyllables: variants, FUZZY_GROUP_IDS: ids } = load('ImeFuzzyPinyin.ts');
const { pinyinComplete: complete, pinyinSyllables } = load('PinyinSyllables.ets');
for (const [id, a, b] of [
  ['zcs', 'zi', 'zhi'], ['zcs', 'ci', 'chi'], ['zcs', 'si', 'shi'],
  ['nl', 'na', 'la'], ['fh', 'fa', 'ha'], ['rl', 'ran', 'lan'],
  ['ang', 'xian', 'xiang'], ['ang', 'guan', 'guang'], ['eng', 'fen', 'feng'], ['ing', 'jin', 'jing']
]) {
  assert.deepEqual(variants(a, [id], complete), [b]);
  assert.deepEqual(variants(b, [id], complete), [a]);
  assert(!variants(a, ids.filter(g => g !== id), complete).includes(b));
}
for (const raw of ['', 'n', 'nihao', "xi'an", 'Liu', 'li2', 'tian\n', 'tiang']) {
  assert.deepEqual(variants(raw, ids, complete), []);
}
let checks = 0;
for (const raw of pinyinSyllables()) {
  const singles = ids.map(id => variants(raw, [id], complete));
  for (let mask = 0; mask < 1 << ids.length; mask++) {
    const enabled = (_, i) => mask & (1 << i);
    const groups = ids.filter(enabled);
    const rows = variants(raw, groups, complete);
    assert.deepEqual(rows, singles.filter(enabled).flat());
    assert(rows.length <= 3 && rows.length === new Set(rows).size);
    for (const row of rows) {
      assert(row !== raw && complete(row));
      assert(variants(row, groups, complete).includes(raw));
    }
    checks++;
  }
}
console.log('PASS syllable/group combinations:', checks);
const { NativePinyin, selectionRows, spellingRows } = load('NativePinyin.ts');
{
  const raw = 'wozhuzaixian';
  const lead = { text: '握住在线', consume_end: raw.length };
  const split = { text: '我住在西安', consume_end: raw.length };
  const prefix = { text: '我住', consume_end: 5 };
  const partial = { text: '我住在西岸', consume_end: raw.length - 1 };
  const mixed = { text: '我住在西A', consume_end: raw.length };
  const rows = selectionRows(raw, [lead, partial, mixed, split, prefix], complete);
  assert.deepEqual(rows, [lead, split, prefix, partial, mixed]);
  assert.equal(rows[1], split);
  assert.equal(rows[2], prefix);
  assert.deepEqual(spellingRows(raw, [split, prefix], r => r.text, complete), [prefix, split]);
  const explicit = [partial, split, prefix];
  assert.deepEqual(selectionRows("wozhuzai'xi'an", explicit, complete), explicit);
}
{
  const raw = 'mingtianwoquxianchifan';
  const sentence = { text: '明天我去西安吃饭', consume_end: raw.length };
  const prefix = { text: '明天我去', consume_end: 12 };
  const partial = { text: '明天我去西岸吃饭', consume_end: raw.length - 1 };
  assert.deepEqual(selectionRows(raw, [sentence, partial, prefix], complete), [sentence, prefix, partial]);
}
async function exercise() {
  let groups = [];
  const calls = [];
  const waiting = [];
  let fault = '';
  let release, notify;
  const started = new Promise(resolve => { notify = resolve; });
  const dispatch = async frame => {
    const { request, command } = JSON.parse(frame);
    const raw = command.request.raw;
    calls.push([raw, request]);
    if (fault === 'hold') await new Promise(resolve => waiting.push(resolve));
    if (fault === 'primary-error') throw Error('primary unavailable');
    const fuzzy = raw === 'zhang';
    if (fuzzy && fault === 'delay') await new Promise(resolve => { release = resolve; notify(); });
    if (fuzzy && fault === 'throw') throw Error('unavailable');
    if (fuzzy && fault === 'off') groups = [];
    const candidates = (fuzzy ? ['脏', '张三', '章', '张'] : ['脏']).map((text, i) =>
      ({ id: String(i + 1), text, consume_end: text === '章' ? 2 : raw.length }));
    if (!fuzzy && fault === 'empty') candidates.length = 0;
    if (fuzzy && fault === 'empty') candidates.shift();
    const reply = { status: null, generation: '1', revision: fuzzy && fault === 'scope' ? '2' : '1', candidates };
    return JSON.stringify({ ok: true, response: JSON.stringify({ request, events: [{ event: 'text_candidates', reply }] }) });
  };
  const ime = new NativePinyin('native:1', dispatch, true, complete, raw => variants(raw, groups, complete));
  const key = c => ime.request('key', String(c.charCodeAt(0)));
  for (const c of 'zang') await key(c);
  assert.equal(calls.length, 4);
  for (fault of ['throw', 'scope', 'off', '']) {
    groups = ['zcs'];
    const state = await ime.request('filter_spelling', (await ime.request('state')).revision + '@');
    assert.equal(state.input, 'zang');
    assert.deepEqual(state.candidates, fault ? ['脏'] : ['脏', '张']);
  }
  const current = await ime.request('state');
  const before = calls.length;
  const locked = await ime.request('filter_spelling', current.revision + '@zang');
  assert.equal(calls.length, before + 1);
  assert.deepEqual(locked.candidates, ['脏']);
  const open = await ime.request('filter_spelling', locked.revision + '@');
  const token = '1@' + open.revision;
  groups = ['ang'];
  await assert.rejects(ime.request('select_absolute', token), /更新/);
  assert.equal((await ime.request('state')).commit, '');
  await assert.rejects(ime.request('ack'), /待写入/);
  groups = ['zcs'];
  const picked = await ime.request('select_absolute', token);
  assert.equal(picked.input, 'zang');
  assert.equal(picked.commit, '张');
  await assert.rejects(ime.request('select_absolute', token));
  assert.equal((await ime.request('ack')).input, '');
  await assert.rejects(ime.request('ack'));
  groups = [];
  for (const c of 'zan') await key(c);
  groups = ['zcs'];
  fault = 'delay';
  const old = key('g');
  await started;
  const stale = await ime.request('state');
  await assert.rejects(ime.request('confirm'), /更新/);
  await assert.rejects(ime.request('select_absolute', '0@' + stale.revision), /更新/);
  await assert.rejects(ime.request('external', stale.revision + '@旧'), /更新/);
  await assert.rejects(ime.request('key', '32'), /更新/);
  assert.equal((await ime.request('state')).commit, '');
  const cleared = await ime.request('clear');
  release();
  await assert.rejects(old, /过期/);
  assert.deepEqual(await ime.request('state'), cleared);
  groups = [];
  fault = '';
  await key('z');
  fault = 'hold';
  const older = key('a');
  const latest = key('i');
  assert.equal(waiting.length, 2);
  waiting.shift()();
  await assert.rejects(older, /过期/);
  await assert.rejects(ime.request('confirm'), /更新/);
  waiting.shift()();
  const ready = await latest;
  assert.equal(ready.input, 'zi');
  fault = 'primary-error';
  await assert.rejects(key('n'), /primary unavailable/);
  assert.deepEqual(await ime.request('state'), ready);
  assert.equal((await ime.request('confirm')).commit, ready.candidates[0]);
  assert.equal((await ime.request('ack')).input, '');
  groups = ['zcs'];
  fault = 'empty';
  for (const c of 'zang') await key(c);
  const fallback = await ime.request('state');
  assert.equal(fallback.candidates[0], 'zang');
  assert(fallback.candidates.includes('张'));
  assert.equal((await ime.request('confirm')).commit, 'zang');
  assert.equal((await ime.request('ack')).input, '');
  assert.equal(new Set(calls.map(c => c[1])).size, calls.length);
  console.log('PASS native selection and ACK');
}
const timer = setTimeout(() => { throw Error('probe did not complete'); }, 5000);
exercise().catch(error => { console.error(error); process.exitCode = 1; }).finally(() => clearTimeout(timer));

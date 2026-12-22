import assert from 'node:assert/strict';
import { NativePinyin, loadPinyinPriors, selectionRows, spellingRows } from '../entry/src/main/ets/inputmethod/NativePinyin.ts';

import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';
const source = readFileSync(new URL('../entry/src/main/ets/inputmethod/PinyinSyllables.ets', import.meta.url), 'utf8');
const { pinyinComplete } = await import('data:text/javascript,' + encodeURIComponent(stripTypeScriptTypes(source)));

for (const learning of [true, false]) {
  const queries = [];
  const ime = new NativePinyin('native:1', async frame => {
    const { request, command } = JSON.parse(frame);
    assert.equal(command.command, 'text_candidates');
    const { raw } = command.request;
    queries.push(command.request);
    const candidates = raw === 'nihao' ? [
      { id: '77', text: '你好', consume_end: 5 },
      { id: '88', text: '你', consume_end: 2 }
    ] : [{ id: '90', text: '好', consume_end: raw.length }];
    const reply = { generation: '1', revision: '1', status: null, candidates };
    return JSON.stringify({ok:true, response: JSON.stringify({request,events:[{event:'text_candidates',reply}]})});
  }, learning, pinyinComplete);
  let state;
  for (const c of 'nihao') state = await ime.request('key', String(c.charCodeAt(0)));
  assert.equal(state.input, 'nihao');
  assert.equal(state.preedit, 'ni hao');
  assert.equal(queries.at(-1).raw, 'nihao');
  assert.deepEqual(state.candidates, ['你好', '你']);
  await assert.rejects(ime.request('select_absolute', `1@${state.revision - 1}`));
  state = await ime.request('select_absolute', `1@${state.revision}`);
  assert.equal(state.commit, '你');
  assert.equal((await ime.request('state')).commit, '你');
  await assert.rejects(ime.request('key', '32'));
  assert.equal(queries.length, 5);
  state = await ime.request('ack');
  assert.equal(state.input, 'hao');
  assert.equal(queries.at(-1).context, learning ? '你' : '');
  assert.equal((await ime.request('key', '32')).commit, '好');
  assert.equal((await ime.request('ack')).input, '');
  await assert.rejects(ime.request('ack'));
  for (const [raw, preedit] of [["xi'an", "xi'an"], ["nihao'", "ni hao'"], ['nih', 'ni h'],
    ['zh', 'zh'], ['zhongguoren', 'zhong guo ren'], ['fangan', 'fang an'], ['xian', 'xian']]) {
    await ime.request('clear');
    for (const c of raw) state = await ime.request('key', String(c.charCodeAt(0)));
    assert.equal(state.input, raw);
    assert.equal(state.preedit, preedit);
    assert.equal(queries.at(-1).raw, raw);
  }
}
const broken = new NativePinyin('native:2', async () => '{"ok":false}', false, pinyinComplete);
await assert.rejects(broken.request('key', '110'));
assert.equal((await broken.request('state')).input, '');
// Regression: default simplified/common candidates lead, rare rows stay
// selectable, encoding/partial consumption and abbreviation order unchanged.
// Priors are the same group shape the shipped index loads (see stage script).
const rows = words => words.map((text, i) => ({ text, consume_end: 1, id: String(i) }));
loadPinyinPriors([
  ['l', '了', '来', '里', '两'],
  ['li', '里', '力', '理', '李', '丽'],
  ['ling', '令', '灵', '领'],
  [':nh', '你好']
]);
// Single initial previously returned ranked untouched: rare native leader
// kept the default away from space; the staged prior now leads instead.
assert.deepEqual(selectionRows('l', rows(['啦', '老', '两', '里', '来', '了']), pinyinComplete).map(r => r.text),
  ['两', '里', '来', '了', '啦', '老']);
// A native leader already inside the prior block keeps first place.
assert.deepEqual(selectionRows('l', rows(['两', '啦', '里', '了']), pinyinComplete).map(r => r.text),
  ['两', '里', '了', '来', '啦']);
// Missing prior singles are injected with full consumption, not dropped.
assert.deepEqual(selectionRows('l', rows(['啦']), pinyinComplete).map(r => r.text),
  ['了', '来', '里', '两', '啦']);
assert.ok(selectionRows('l', rows(['啦']), pinyinComplete).every(r => r.consume_end === 1));
// Exact syllable: common block leads, rare native rows remain selectable.
assert.deepEqual(selectionRows('li', rows(['丽', '䁖', '㑩', '俐']), pinyinComplete).map(r => r.text),
  ['里', '力', '理', '李', '丽', '䁖', '㑩', '俐']);
// Partial-consumption rows are never promoted over the full boundary:
// injected full-consumption priors lead, partial 里/冷 stay selectable.
const partial = [
  { text: '里', consume_end: 1 }, { text: '冷', consume_end: 1 }, { text: '丽', consume_end: 2 }
];
assert.deepEqual(selectionRows('li', partial, pinyinComplete).map(r => r.text),
  ['力', '理', '李', '丽', '里', '冷']);
// Abbreviation rescue keeps its first-page guard: pos < 6 is untouched.
assert.deepEqual(spellingRows('nh', rows(['你会', '内涵', '你好']), r => r.text, pinyinComplete).map(r => r.text),
  ['你会', '内涵', '你好']);
loadPinyinPriors([]);
// The release index does not include consonant-only keys.
const singles = selectionRows('l', rows(['裡', '䁖', '来']), pinyinComplete).map(r => r.text);
assert.equal(singles[0], '来');
assert.ok(singles.indexOf('里') < singles.indexOf('裡'));
assert.deepEqual(singles.slice(-2), ['裡', '䁖']);
console.log('Native pinyin selection, pending write, context and partial consumption PASS');
console.log('Default simplified/common pinyin candidate regression PASS');

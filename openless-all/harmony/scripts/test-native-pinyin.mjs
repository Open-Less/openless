import assert from 'node:assert/strict';
import { NativePinyin } from '../entry/src/main/ets/inputmethod/NativePinyin.ts';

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
console.log('Native pinyin selection, pending write, context and partial consumption PASS');

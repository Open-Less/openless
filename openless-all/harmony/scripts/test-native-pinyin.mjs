import assert from 'node:assert/strict';
import { NativePinyin, confirmedPinyinPrefix, loadPinyinPriors, selectionRows, spellingRows } from '../entry/src/main/ets/inputmethod/NativePinyin.ts';

import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';
const source = readFileSync(new URL('../entry/src/main/ets/inputmethod/PinyinSyllables.ets', import.meta.url), 'utf8');
const { pinyinComplete } = await import('data:text/javascript,' + encodeURIComponent(stripTypeScriptTypes(source)));

assert.equal(confirmedPinyinPrefix('nihaon', 'n'), 'nihao');
assert.equal(confirmedPinyinPrefix("ni'hao'n", 'n'), "ni'hao");
assert.equal(confirmedPinyinPrefix('nidehao', "d'e'hao"), 'ni');
assert.equal(confirmedPinyinPrefix('nihao', 'xiao'), '');
assert.equal(confirmedPinyinPrefix('nihao', "ni'hao"), '');
assert.equal(confirmedPinyinPrefix('nihao', ''), 'nihao');
for (const spelling of ['dehao', "d'e'hao"]) {
  const queries = [];
  const ime = new NativePinyin('native:fallback', async frame => {
    const { request, command } = JSON.parse(frame);
    const raw = command.request.raw;
    queries.push(raw);
    const candidates = raw === 'd' ? [{ id: '1', text: '大', consume_end: 1 }] :
      raw === "e'hao" ? [{ id: '2', text: '额', consume_end: 1 }] :
      [{ id: '3', text: '的', consume_end: raw.length }];
    const reply = { generation: '1', revision: '1', status: null, candidates };
    return JSON.stringify({ ok: true, response: JSON.stringify({ request, events: [{ event: 'text_candidates', reply }] }) });
  }, false, pinyinComplete);
  let state;
  for (const ch of spelling) state = await ime.request('key', String(ch.charCodeAt(0)));
  state = await ime.request('filter_spelling', `${state.revision}@d'e`);
  assert.deepEqual(queries.slice(-2), ["d'e", 'd']);
  assert.equal(state.candidates[0], '大');
  assert.ok(state.candidates.every(word => word.length === 1));
  const pending = await ime.request('select_absolute', `0@${state.revision}`);
  assert.equal(pending.input, spelling);
  assert.equal(pending.commit, '大');
  const acknowledged = await ime.request('ack');
  assert.equal(acknowledged.input, "e'hao");
  assert.equal(confirmedPinyinPrefix(pending.input, acknowledged.input), 'd');
  assert.equal((await ime.request('confirm')).commit, '额');
  assert.equal((await ime.request('ack')).input, 'hao');
}

for (const spelling of ['dehao', "d'e'hao"]) {
  const ime = new NativePinyin('native:rail', async frame => {
    const { request, command } = JSON.parse(frame);
    const raw = command.request.raw;
    const candidates = raw === "d'e" ? [
      { id: '1', text: '的', consume_end: 3 }, { id: '2', text: '大额', consume_end: 3 },
      { id: '3', text: '大鹅', consume_end: 1 }] : [{ id: '4', text: '好', consume_end: raw.length }];
    const reply = { generation: '1', revision: '1', status: null, candidates };
    return JSON.stringify({ ok: true, response: JSON.stringify({ request, events: [{ event: 'text_candidates', reply }] }) });
  }, false, pinyinComplete);
  let state;
  for (const ch of spelling) state = await ime.request('key', String(ch.charCodeAt(0)));
  const rev = state.revision;
  await assert.rejects(ime.request('filter_spelling', `${rev}@hao`));
  state = await ime.request('filter_spelling', `${rev}@d'e`);
  assert.equal(state.input, spelling);
  assert.deepEqual(state.candidates, ['大额']);
  await assert.rejects(ime.request('select_absolute', `0@${rev}`));
  assert.equal((await ime.request('confirm')).commit, '大额');
  assert.equal((await ime.request('ack')).input, 'hao');
}

for (const reversed of [false, true]) {
  const partial = [{ id: '19', text: '你好', consume_end: 3 }, { id: '14', text: '你好', consume_end: 5 }];
  if (reversed) partial.reverse();
  const native = [{ id: '1', text: '你好唔', consume_end: 6 }, { id: '5', text: '你哈on', consume_end: 6 },
    ...partial, { id: '21', text: '中文App', consume_end: 6 }];
  assert.deepEqual(selectionRows('nihaon', native, pinyinComplete).map(r => r.id), ['14', '1', '21']);
  const ime = new NativePinyin('native:1', async frame => {
    const { request, command } = JSON.parse(frame);
    const candidates = command.request.raw === 'nihaon' ? native : [];
    const reply = { generation: '1', revision: '1', status: null, candidates };
    return JSON.stringify({ ok: true, response: JSON.stringify({ request, events: [{ event: 'text_candidates', reply }] }) });
  }, false, pinyinComplete);
  for (const c of 'nihaon') await ime.request('key', String(c.charCodeAt(0)));
  assert.equal((await ime.request('key', '32')).commit, '你好');
  assert.equal((await ime.request('ack')).input, 'n');
}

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
// Same label at partial and full boundaries is displayed once with the full
// boundary, regardless of native order. A lone partial row stays partial.
for (const ordered of [
  [{ text: '里', consume_end: 1 }, { text: '里', consume_end: 2 }],
  [{ text: '里', consume_end: 2 }, { text: '里', consume_end: 1 }]
]) {
  const deduped = selectionRows('li', ordered, pinyinComplete).filter(r => r.text === '里');
  assert.deepEqual(deduped, [{ text: '里', consume_end: 2 }]);
}
assert.deepEqual(selectionRows('li', [{ text: '里', consume_end: 1 }], pinyinComplete)
  .filter(r => r.text === '里'), [{ text: '里', consume_end: 1 }]);
// An incomplete extra tail is never promoted to a full prior spelling.
assert.deepEqual(selectionRows('liq', [{ text: '里', consume_end: 2 }], pinyinComplete)
  .filter(r => r.text === '里'), [{ text: '里', consume_end: 2 }]);
// Abbreviation rescue keeps its first-page guard: pos < 6 is untouched.
assert.deepEqual(spellingRows('nh', rows(['你会', '内涵', '你好']), r => r.text, pinyinComplete).map(r => r.text),
  ['你会', '内涵', '你好']);
loadPinyinPriors([]);
// The release index does not include consonant-only keys.
const singles = selectionRows('l', rows(['裡', '䁖', '来']), pinyinComplete).map(r => r.text);
assert.equal(singles[0], '来');
assert.ok(singles.indexOf('里') < singles.indexOf('裡'));
assert.deepEqual(singles.slice(-2), ['裡', '䁖']);
// Whole-word homophones have no single-syllable prior, so exact-syllable
// correction never reordered them: common words sank behind rare native
// rows. Compositional per-syllable priors now rank the whole-spelling
// rows behind the native leader; partial rows keep their exact slots.
loadPinyinPriors([
  ['shi', '时', '是', '世', '事', '实', '什', '石', '市'],
  ['jian', '见', '间', '件', '建', '简', '检', '健', '肩'],
  ['ni', '你', '您', '泥', '逆', '尼', '拟', '昵', '溺'],
  ['hao', '好', '号', '耗', '毫', '嚎', '貉', '壕', '灏']
]);
{
  const native = ['时间', '试讲', '石匠', '事件', '实践', '世间'].map((text, i) => ({ text, id: String(i) }));
  const ranked = spellingRows('shijian', native, r => r.text, pinyinComplete).map(r => r.text);
  assert.equal(ranked[0], '时间', 'native leader stays first');
  for (const common of ['事件', '实践', '世间']) {
    for (const rare of ['试讲', '石匠']) assert.ok(ranked.indexOf(common) < ranked.indexOf(rare), common + ' must precede ' + rare + ': ' + ranked.join(','));
  }
}
{
  const native = ['你好', '拟好', '泥好', '逆好'].map((text, i) => ({ text, consume_end: 5, id: String(i) }));
  assert.deepEqual(selectionRows('nihao', native, pinyinComplete).map(r => r.text),
    ['你好', '泥好', '逆好', '拟好']);
}
// A partial-consumption row is never displaced by the whole-word ranking.
{
  const native = [
    { text: '时间', consume_end: 7 }, { text: '实', consume_end: 3 },
    { text: '试讲', consume_end: 7 }, { text: '事件', consume_end: 7 }
  ];
  assert.deepEqual(spellingRows('shijian', native, r => r.text, pinyinComplete, r => r.consume_end).map(r => r.text),
    ['时间', '实', '事件', '试讲']);
}
// A staged whole-spelling prior outranks the compositional fallback and
// never leaks into the single-syllable injection path.
loadPinyinPriors([
  ['shi', '时', '是', '世', '事', '实', '什', '石', '市'],
  ['jian', '见', '间', '件', '建', '简', '检', '健', '肩'],
  ['shijian', '时间', '世间']
]);
{
  const native = ['时间', '事件', '试讲', '世间'].map((text, i) => ({ text, id: String(i) }));
  assert.deepEqual(spellingRows('shijian', native, r => r.text, pinyinComplete).map(r => r.text),
    ['时间', '世间', '事件', '试讲']);
  assert.ok(!selectionRows('shi', rows(['是']), pinyinComplete).some(r => r.text === '时间'));
}
loadPinyinPriors([]);
// Real frontend path (key -> selectionRows -> select by displayed index ->
// ack) against a simulated native backend. Intermediates use a harmless
// single-char fallback; complete raws/remainders come from the table.
// Invariants are generic, not per-case branches in production logic:
// native rows that fit the spelling keep their order and boundaries,
// oversized rows for an exact syllable sink but stay selectable, and
// selecting a displayed index commits exactly that row's text, leaving
// raw minus its consume_end (never the display split) as the remainder.
function frontend(candidatesByRaw) {
  const queries = [];
  const ime = new NativePinyin('native:frontend', async frame => {
    const { request, command } = JSON.parse(frame);
    assert.equal(command.command, 'text_candidates');
    const { raw } = command.request;
    queries.push(raw);
    const source = candidatesByRaw[raw] || [['一', raw.length]];
    const candidates = source.map(([text, consume_end], i) => ({ id: String(i + 1), text, consume_end }));
    const reply = { generation: '1', revision: '1', status: null, candidates };
    return JSON.stringify({ ok: true, response: JSON.stringify({ request, events: [{ event: 'text_candidates', reply }] }) });
  }, false, pinyinComplete);
  return { ime, queries };
}
async function typeRaw(ime, raw) {
  let state;
  for (const c of raw) state = await ime.request('key', String(c.charCodeAt(0)));
  assert.equal(state.input, raw);
  return state;
}
async function selectText(ime, state, text, remainder) {
  const index = state.candidates.indexOf(text);
  assert.ok(index >= 0, text + ' missing from displayed: ' + state.candidates.join(','));
  const picked = await ime.request('select_absolute', `${index}@${state.revision}`);
  assert.equal(picked.commit, text);
  assert.deepEqual(picked.candidates, []);
  const next = await ime.request('ack');
  assert.equal(next.commit, '');
  assert.equal(next.input, remainder);
  return next;
}
// Abbreviation cross-word: tm+lg, jt+hj, sy+wm. Full phrases keep every
// partial row; the partial pick re-queries exactly the unconsumed tail.
for (const c of [
  { raw: 'tmlg', full: '他们两个', head: '他', part: '他们', rest: 'lg', restFull: '两个', restHead: '两' },
  { raw: 'jthj', full: '今天回家', head: '今', part: '今天', rest: 'hj', restFull: '回家', restHead: '回' },
  { raw: 'sywm', full: '所以我们', head: '所', part: '所以', rest: 'wm', restFull: '我们', restHead: '我' }
]) {
  const table = {
    [c.raw]: [[c.full, c.raw.length], [c.head, 1], [c.part, 2]],
    [c.rest]: [[c.restFull, c.rest.length], [c.restHead, 1]]
  };
  let f = frontend(table);
  let s = await typeRaw(f.ime, c.raw);
  assert.equal(f.queries.at(-1), c.raw);
  assert.deepEqual(s.candidates, [c.full, c.head, c.part]);
  s = await selectText(f.ime, s, c.part, c.rest);
  assert.equal(f.queries.at(-1), c.rest);
  assert.deepEqual(s.candidates, [c.restFull, c.restHead]);
  s = await selectText(f.ime, s, c.restFull, '');
  f = frontend(table);
  s = await typeRaw(f.ime, c.raw);
  s = await selectText(f.ime, s, c.full, '');
}
// Multi-syllable: a mid boundary (中国, consume 8 of 11) leaves 'ren'.
{
  const table = {
    zhongguoren: [['中', 5], ['中国', 8], ['中国人', 11]],
    ren: [['人', 3], ['仁', 3]]
  };
  let f = frontend(table);
  let s = await typeRaw(f.ime, 'zhongguoren');
  assert.deepEqual(s.candidates, ['中', '中国', '中国人']);
  s = await selectText(f.ime, s, '中国', 'ren');
  assert.deepEqual(s.candidates, ['人', '仁']);
  s = await selectText(f.ime, s, '人', '');
  f = frontend(table);
  s = await typeRaw(f.ime, 'zhongguoren');
  s = await selectText(f.ime, s, '中国人', '');
}
// Ambiguous split: display is fang an, but 饭 consumes fan (3). The
// remainder must follow consume_end, not the display split ('gan').
{
  const table = {
    fangan: [['方案', 6], ['饭', 3], ['方', 4]],
    gan: [['干', 3], ['感', 3]]
  };
  let f = frontend(table);
  let s = await typeRaw(f.ime, 'fangan');
  assert.equal(s.preedit, 'fang an');
  assert.deepEqual(s.candidates, ['方案', '饭', '方']);
  s = await selectText(f.ime, s, '饭', 'gan');
  assert.deepEqual(s.candidates, ['干', '感']);
  s = await selectText(f.ime, s, '干', '');
  f = frontend(table);
  s = await typeRaw(f.ime, 'fangan');
  s = await selectText(f.ime, s, '方案', '');
}
// Exact-syllable ambiguity (xian vs xi+an): the two-char 西安 row sinks
// behind single-char rows but is still committed by its displayed index,
// while 西 keeps its partial boundary and leaves 'an'.
{
  const table = {
    xian: [['西安', 4], ['先', 4], ['西', 2]],
    an: [['安', 2], ['按', 2]]
  };
  let f = frontend(table);
  let s = await typeRaw(f.ime, 'xian');
  assert.deepEqual(s.candidates, ['先', '西', '西安']);
  s = await selectText(f.ime, s, '西安', '');
  f = frontend(table);
  s = await typeRaw(f.ime, 'xian');
  s = await selectText(f.ime, s, '西', 'an');
  assert.deepEqual(s.candidates, ['安', '按']);
  s = await selectText(f.ime, s, '安', '');
}
// Exact syllable with a multi-char native row: 上海 sinks behind the
// single-char shai rows yet commits fully from its displayed slot.
{
  const f = frontend({ shai: [['上海', 4], ['晒', 4], ['筛', 4]] });
  let s = await typeRaw(f.ime, 'shai');
  assert.deepEqual(s.candidates, ['晒', '筛', '上海']);
  s = await selectText(f.ime, s, '上海', '');
}
console.log('Native pinyin selection, pending write, context and partial consumption PASS');
console.log('Default simplified/common pinyin candidate regression PASS');
console.log('Cross-word and ambiguous-syllable frontend boundary PASS');

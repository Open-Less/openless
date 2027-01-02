import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';
import { pinyinDisplayMap } from '../entry/src/main/ets/inputmethod/PanelPresentation.ts';
import { NativePinyin, loadPinyinPriors, selectionRows } from '../entry/src/main/ets/inputmethod/NativePinyin.ts';

const groups = JSON.parse(readFileSync(process.argv[2] || 'entry/src/main/resources/rawfile/native-ime/pinyin-priors.json', 'utf8'));
loadPinyinPriors(groups);
const source = readFileSync(new URL('../entry/src/main/ets/inputmethod/PinyinSyllables.ets', import.meta.url), 'utf8');
const { pinyinComplete } = await import('data:text/javascript,' + encodeURIComponent(stripTypeScriptTypes(source)));
for (const [raw, leader, rare, common, prefix] of [
  ['shanghai', '伤害', '上还', '上海', '上'], ['shijian', '时间', '试讲', '事件', '时']
]) {
  const rows = [leader, prefix, rare, common].map((text, i) => ({ text, id: String(i + 1),
    consume_end: i === 1 ? raw.indexOf(raw === 'shanghai' ? 'hai' : 'jian') : raw.length }));
  const end = rows[1].consume_end;
  const key = raw.slice(0, end);
  const exact = [key, `+${key}`].flatMap(k => groups.filter(g => g[0] === k).flatMap(g => g.slice(1)));
  assert.ok(exact.includes(prefix), `missing prefix prior: ${prefix}`);
  for (const expected of [[rows[0], rows[1], rows[3], rows[2]], rows.slice(0, 3)]) {
    const input = rows.slice(0, expected.length);
    const ordered = selectionRows(raw, input, pinyinComplete);
    expected.forEach((row, i) => assert.equal(ordered[i], row));
    // A confirmed first syllable adds up to 32 unique partial rows, never actor IDs.
    const tail = [...new Set(exact)].filter(text => !input.some(row => row.text === text)).slice(0, 32);
    assert.deepEqual(ordered.slice(expected.length), tail.map(text => ({ text, consume_end: end })));
  }
}
const syllables = groups.filter(([raw]) => /^[a-z]+$/.test(raw));
assert.deepEqual(syllables.filter(([raw]) => !pinyinComplete(raw)).map(([raw]) => raw), []);
for (const [key, ...tail] of groups.filter(([key]) => key.startsWith('+'))) {
  const raw = key.slice(1);
  const existing = syllables.find(group => group[0] === raw);
  if (existing) existing.push(...tail); else syllables.push([raw, ...tail]);
}
for (const raw of ['yi','ji','shi','ni']) assert.ok(syllables.find(([key]) => key === raw).length - 1 > (raw === 'ni' ? 20 : 64));
for (const [raw, ...words] of syllables) {
  const map = pinyinDisplayMap(raw);
  assert.equal(map.display, raw);
  const positions = Array.from({ length: raw.length + 1 }, (_, i) => i);
  assert.deepEqual(map.rawToDisplay, positions);
  assert.deepEqual(map.displayToRaw, positions);
  const ime = new NativePinyin('native:test', async frame => {
    const { request, command } = JSON.parse(frame);
    const candidates = command.request.raw === raw && words.length > 1 ? [{ id: '1', text: words[0], consume_end: raw.length }] : [];
    const reply = { generation: '1', revision: '1', status: null, candidates };
    return JSON.stringify({ ok: true, response: JSON.stringify({ request, events: [{ event: 'text_candidates', reply }] }) });
  }, false, pinyinComplete);
  let page;
  for (const ch of raw) page = await ime.request('key', String(ch.charCodeAt(0)));
  const revision = page.revision;
  const rows = [...page.candidates];
  while (page.hasNext) {
    const offset = rows.length;
    page = await ime.request('candidates', `${offset}@${revision}`);
    assert.equal(page.candidateOffset, offset);
    assert.equal(page.revision, revision);
    assert.ok(page.candidates.length > 0 && page.candidates.length <= 32);
    rows.push(...page.candidates);
    assert.ok(rows.length <= words.length);
  }
  if (['m', 'n', 'r'].includes(raw)) {
    assert.deepEqual(rows.slice(-words.length), words);
    assert.equal(new Set(rows).size, rows.length);
  } else {
    assert.deepEqual(new Set(rows), new Set(words));
    assert.equal(rows.length, words.length);
  }
  const pick = await ime.request('select_absolute', `${rows.length - 1}@${revision}`);
  assert.equal(pick.commit, rows.at(-1));
  assert.equal(pick.input, raw);
  assert.equal((await ime.request('ack')).input, '');
  await assert.rejects(ime.request('candidates', `0@${revision}`));
  for (const ch of raw + "'hao") page = await ime.request('key', String(ch.charCodeAt(0)));
  const before = page.revision;
  page = await ime.request('filter_spelling', `${before}@${raw}`);
  await assert.rejects(ime.request('candidates', `0@${before}`));
  const filtered = [...page.candidates];
  while (page.hasNext) {
    page = await ime.request('candidates', `${filtered.length}@${page.revision}`);
    assert.ok(page.candidates.length > 0);
    filtered.push(...page.candidates);
    assert.ok(filtered.length <= rows.length);
  }
  assert.deepEqual(filtered, rows);
  const partial = await ime.request('select_absolute', `${filtered.length - 1}@${page.revision}`);
  assert.equal(partial.input, raw + "'hao");
  assert.equal(partial.commit, filtered.at(-1));
  assert.equal((await ime.request('ack')).input, 'hao');
}
console.log(syllables.length, 'syllables;', syllables.filter(group => group.length > 33).length, 'multi-page; last pick + ack + stale rejection + filtered tail passed');
// A joined spelling can be ambiguous. Test lossless caret positions, not a forced reading.
let combinations = 0;
for (const [a] of syllables) for (const [b] of syllables) {
  for (const spelling of [a + b, a + "'" + b]) {
    const map = pinyinDisplayMap(spelling);
    assert.equal(map.display.replaceAll("'", ''), a+b, spelling);
    if (spelling.includes("'")) assert.equal(map.display, spelling, spelling);
    assert.equal(map.rawToDisplay.length, spelling.length + 1);
    assert.equal(map.displayToRaw.length, map.display.length + 1);
    for (let i=0; i<=spelling.length; i++) assert.equal(map.displayToRaw[map.rawToDisplay[i]], i, spelling);
    for (let i=1; i<=map.display.length; i++) {
      const delta = map.displayToRaw[i] - map.displayToRaw[i-1];
      assert.ok(delta === 0 || delta === 1, spelling);
    }
    combinations++;
  }
}
console.log(combinations, 'two-syllable caret maps passed');

async function phraseMenu(first, extras) {
  const ime = new NativePinyin('native:test', async frame => {
    const { request, command } = JSON.parse(frame);
    const events = command.request.raw === 'yizhi' ? [first, ...extras] :
      [{ ...first, reply: { ...first.reply, candidates: [] } }];
    return JSON.stringify({ ok: true, response: JSON.stringify({ request, events }) });
  }, false, pinyinComplete);
  let page;
  for (const ch of 'yizhi') page = await ime.request('key', String(ch.charCodeAt(0)));
  const rows = [...page.candidates];
  while (page.hasNext) {
    page = await ime.request('candidates', `${rows.length}@${page.revision}`);
    assert.equal(page.candidateOffset, rows.length);
    assert.ok(page.candidates.length > 0);
    rows.push(...page.candidates);
  }
  return { ime, rows, revision: page.revision };
}
const scope = { generation: '2', revision: '3' };
const first = { event: 'text_candidates', reply: { ...scope, status: null, candidates: [
  { id: '1', text: '意志', consume_end: 5 }, { id: '2', text: '一支', consume_end: 2 }
] } };
const extra = { ...scope, event: 'exact_text_phrases', raw: 'yizhi', words: ['一支', '以致', '以致'] };
// Exact first-syllable characters are independent of full phrase supplements.
const baseRows = (await phraseMenu(first, [])).rows;
assert.deepEqual(baseRows.slice(0, 2), ['意志', '一支']);
assert.ok(baseRows.length > 2 && baseRows.slice(2).every(text => Array.from(text).length === 1));
for (const extras of [[], [extra, extra], ...[{ generation: '4' }, { revision: '5' }, { raw: 'yishi' },
  { words: ['以致', 'abc'] }, { words: null }].map(change => [{ ...extra, ...change }])]) {
  assert.deepEqual((await phraseMenu(first, extras)).rows, baseRows);
}
const selected = await phraseMenu(first, [extra]);
assert.deepEqual(selected.rows.filter(text => text !== '以致'), baseRows);
assert.equal(selected.rows.filter(text => text === '以致').length, 1);
assert.equal((await selected.ime.request('select_absolute', `1@${selected.revision}`)).commit, '一支');
assert.equal((await selected.ime.request('ack')).input, 'zhi');
if (process.argv[3]) {
  // Optional --nocapture output from the shared core's native_bridge_real_pages test.
  const wires = readFileSync(process.argv[3], 'utf8').split('phrase_wire=').slice(1);
  assert.equal(wires.length, 2);
  for (const wire of wires) {
    const [native, supplement] = JSON.parse(wire.split('\n')[0]).events;
    const { ime, rows, revision } = await phraseMenu(native, [supplement]);
    const original = (await phraseMenu(native, [])).rows;
    assert.deepEqual(rows, [...original, ...supplement.words]);
    assert.ok(rows.length > 32 && supplement.words.includes('以致'));
    assert.equal((await ime.request('select_absolute', `${rows.length - 1}@${revision}`)).commit, rows.at(-1));
    assert.equal((await ime.request('ack')).input, '');
    await assert.rejects(ime.request('candidates', `0@${revision}`));
    console.log('yizhi:', original.length, '->', rows.length, 'last pick:', rows.at(-1));
  }
}

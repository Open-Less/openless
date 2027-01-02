// node scripts/test-composed-recall.cjs <external_initial_title --nocapture log> <pinyin-priors.json>
const assert = require('node:assert/strict');
const fs = require('node:fs');
const ts = require('typescript');
const { NativePinyin, confirmedPinyinPrefix, loadPinyinPriors } = require('../entry/src/main/ets/inputmethod/NativePinyin.ts');
const read = file => fs.readFileSync(`${__dirname}/../entry/src/main/ets/${file}`, 'utf8');
const compile = source => ts.transpileModule(source, { compilerOptions: {
  module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020
}}).outputText;
const api = {};
for (const file of ['data/ImeVocabulary.ets', 'inputmethod/PinyinSyllables.ets']) {
  Function('exports', 'require', compile(read(file)))(api, () => ({}));
}
const source = read('inputmethod/InputSession.ets');
const start = source.indexOf('      if (state.commit) {\n        const typedCode');
const end = source.indexOf("      if (operation === 'literal' && !delimiter", start);
assert.ok(start >= 0 && end > start);
const present = source.slice(source.indexOf('  private presentCandidates('), source.indexOf('  selectCandidateHandle('));
const lookup = source.slice(source.indexOf('  private vocabularyDir()'), source.indexOf('\n  }', source.indexOf('  private localWords()')) + 4);
assert.ok(lookup.includes('private localWords()'));
const code = compile(`class Panel { ${lookup} ${present}
  async settle(state, operation, expectedCandidate, grant) {
    const { generation, queueEpoch: epoch, client } = this;
    ${source.slice(start, end)}
  }
}`);
const fixtures = new Map();
const wires = new Map();
for (const line of fs.readFileSync(process.argv[2], 'utf8').split('\n')) {
  const [kind, raw, rows] = line.split('\t');
  if (kind === 'read') fixtures.set(raw, JSON.parse(rows));
  if (kind.endsWith('composition_wire')) wires.set(`${raw}:${rows}`, JSON.parse(line.split('\t')[3]));
}
if (wires.size) for (const key of ['wlsh:', 'wlsh:吴老师', 'ylai:', 'lsh:吴', 'lsh:']) assert.ok(wires.has(key), key);
loadPinyinPriors(JSON.parse(fs.readFileSync(process.argv[3], 'utf8')));
async function replay(privateField, fail, omitPhrase = false, prelearned = false, interrupt = '') {
  const data = new api.LocalVocabulary();
  const vocabulary = new api.ImeVocabulary();
  let reads = 0;
  vocabulary.refresh = () => { reads++; return data; };
  api.ImeVocabulary.update = (_, change) => change(data);
  if (prelearned) vocabulary.remember('fixture', '吴老师', 'wulaoshi');
  const baseline = structuredClone(data.learned);
  let repeating = false;
  const newDecoder = () => new NativePinyin('native:test', async frame => {
    const { request, command } = JSON.parse(frame);
    const raw = command.request.raw;
    if (wires.size && ['wlsh','ylai','lsh'].includes(raw)) {
      const context = command.request.context;
      if (raw === 'lsh') assert.equal(context, privateField ? '' : '吴');
      if (raw === 'wlsh') assert.equal(context, repeating ? '吴老师' : '');
      const wire = structuredClone(wires.get(`${raw}:${context}`));
      wire.request = request;
      const event = wire.events.find(e => e.event === 'text_candidates');
      if (omitPhrase) event.reply.candidates = event.reply.candidates.filter(row => row.text !== '吴老师');
      return JSON.stringify({ok:true, response:JSON.stringify(wire)});
    }
    const candidates = (fixtures.get(raw) || []).filter(([word]) => !omitPhrase || word !== '吴老师')
      .slice(0, 16).map(([text, consume_end], i) => ({ id: String(i+1), text, consume_end }));
    const reply = { generation: '1', revision: '1', status: null, candidates };
    return JSON.stringify({ ok: true, response: JSON.stringify({ request, events: [{event:'text_candidates', reply}] }) });
  }, !privateField, api.pinyinComplete);
  let ime = newDecoder();
  const storage = new Map();
  storage.setOrCreate = storage.set;
  storage.set('editorVerified', true);
  const panel = Function('imeStorage','candidateContentKey','sameStrings','medicalFirstWordSync','medicalWordsSync','confirmedPinyinPrefix','rimeRequest', `
    const optionalPackHit = () => '', idiomWordsSync = () => [],
      idiomShardCachedForQuery = () => true, medicalShardCachedForQuery = () => true;
    ` + code + ';return new Panel()')(
    storage, JSON.stringify, (a,b) => JSON.stringify(a) === JSON.stringify(b), () => '', () => [], confirmedPinyinPrefix, op => ime.request(op));
  let state;
  Object.assign(panel, { vocabulary, client:{}, generation:1, queueEpoch:1, candidateLease:0, candidateBase:0,
    rimeSession:'native:test', compositionDigits:'', privacyRestricted:()=>privateField, context:{}, vocabularyDirCache:'fixture',
    writeText:async (_, text)=> !(fail && text === '老师'), nativeRail:()=>false, presentation:{offer:fn=>fn()},
    publish(next) {
      state = next;
      this.encoding = next.input;
      this.candidateRevision = next.revision;
      this.candidateLease++;
      this.exposedCandidates = [];
      this.localCandidates = next.candidates;
      this.presentCandidates(next.candidates);
    }});
  async function type(raw) {
    for (const ch of raw) panel.publish(await ime.request('key', String(ch.charCodeAt(0))));
  }
  async function pick(word, limit) {
    const handles = storage.get('candidateHandles');
    const index = handles.findIndex(h => h.text === word);
    assert.ok(index >= 0 && index < limit, `${word}: ${handles.slice(0,6).map(h=>h.text)}`);
    const handle = handles[index];
    const external = omitPhrase && word === '吴老师';
    assert.equal(handle.source, external ? 'vocabulary' : 'rime');
    const operation = external ? 'external' : 'select_absolute';
    const pending = await ime.request(operation, external ? `${handle.revision}@${word}` : `${handle.token}@${handle.revision}`);
    assert.equal(pending.commit, word);
    await panel.settle(pending, operation, handle);
    return index + 1;
  }
  for (const [key, value] of [['password', true], ['editorVerified', false]]) {
    storage.set(key, value);
    panel.encoding = 'wulaoshi';
    assert.deepEqual(panel.localWords(), []);
    storage.set(key, !value);
  }
  assert.equal(reads, 0);
  await type('ylai');
  const words = storage.get('candidates');
  assert.ok(words.slice(0,5).includes('原来'));
  assert.ok(!words.includes('原来爱') || words.indexOf('原来') < words.indexOf('原来爱'));
  await ime.request('clear');
  await type('wlsh');
  assert.equal(storage.get('candidates').slice(0,5).includes('吴老师'), !omitPhrase);
  const first = await pick('吴',4);
  assert.equal(state.input, 'lsh');
  assert.deepEqual(data.learned, baseline);
  if (interrupt) {
    if (interrupt === 'editor') { panel.client = {}; panel.generation++; }
    if (interrupt === 'queue') panel.queueEpoch++;
    if (interrupt === 'session') panel.rimeSession = 'native:replacement';
    if (interrupt === 'revision') panel.candidateRevision++;
    await pick('老师', 4);
    assert.equal(state.input, '');
    assert.deepEqual(vocabulary.matches('fixture', 'wlsh'), [], interrupt);
    assert.ok(!data.learned.some(row => row.text === '吴老师'), interrupt);
    console.log('No cross-boundary learning:', interrupt);
    return;
  }
  if (fail) {
    await assert.rejects(pick('老师',4), /文字写入未确认/);
    assert.deepEqual(data.learned, baseline);
    return;
  }
  const second = await pick('老师',4);
  assert.equal(state.input,'');
  if (privateField) {
    assert.equal(reads, 0);
    return assert.deepEqual(data.learned, baseline);
  }
  assert.ok(reads > 0);
  data.learned = JSON.parse(JSON.stringify(data.learned));
  if (prelearned) {
    const rows = data.learned.filter(w => w.text === '吴老师');
    assert.equal(rows.length, 1);
    assert.equal(rows[0].code, 'wulaoshi');
    assert.deepEqual(rows[0].alternateCodes, ['wlsh']);
    for (const raw of ['wlsh','wulaoshi']) assert.deepEqual(vocabulary.matches('fixture',raw), ['吴老师']);
  }
  repeating = true;
  await type('wlsh');
  const learned = await pick('吴老师',2);
  assert.equal(data.learned.find(w=>w.text==='吴老师').selections, prelearned ? 3 : 2);
  ime = newDecoder();
  repeating = false;
  panel.generation++;
  panel.queueEpoch++;
  panel.client = {};
  storage.delete('candidateHandles');
  await type('wlsh');
  const fresh = storage.get('candidateHandles');
  assert.equal(fresh.filter(h => h.text === '吴老师').length, 1);
  const coldRank = await pick('吴老师', 2);
  assert.equal(data.learned.find(w=>w.text==='吴老师').selections, prelearned ? 4 : 3);
  console.log({ omitPhrase, prelearned, first, second, learned, coldRank, yuanlai: words.indexOf('原来') + 1 });
}
(async () => {
  await replay(false,false);
  await replay(false,false,true);
  await replay(true,false);
  await replay(false,true);
  await replay(false,false,true,true);
  await replay(false,true,true,true);
  await replay(true,false,true,true);
  for (const boundary of ['editor', 'queue', 'session', 'revision']) {
    await replay(false, false, true, false, boundary);
  }
})().catch(e=>{ console.error(e); process.exitCode=1; });

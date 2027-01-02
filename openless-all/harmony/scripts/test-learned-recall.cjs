const assert = require('node:assert/strict');
const fs = require('node:fs');
const ts = require('typescript');
const path = require('node:path');
const source = fs.readFileSync(path.join(__dirname, '../entry/src/main/ets/data/ImeVocabulary.ets'), 'utf8');
const js = ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 } }).outputText;
const api = {};
new Function('exports', 'require', js)(api, () => ({}));
const data = new api.LocalVocabulary();
const keyboard = new api.ImeVocabulary();
keyboard.refresh = () => data;
let writes = 0;
api.ImeVocabulary.update = (_, change) => { if (change(data)) writes++; };
for (const text of ['你好', '拟好', '你好呀', '你好啊', '拟好啦', '你好啦']) keyboard.remember('fixture', text, 'nihao');
assert.equal(keyboard.matches('fixture', 'ni').includes('你好'), false);
keyboard.remember('fixture', '你好', "ni'hao");
assert.equal(keyboard.matches('fixture', 'ni')[0], '你好');
assert.equal(data.learned.length, 6);
assert.equal(writes, 7);
keyboard.remember('fixture', '你好', 'nihao');
keyboard.remember('fixture', '拟好', 'nh');
data.learned.at(-1).enabled = false;
keyboard.remember('fixture', '拟好', 'nihao');
assert.equal(data.learned.at(-1).enabled, false);
assert.equal(writes, 8);
assert.equal(data.learned[0].selections, 3);
keyboard.remember('fixture', '你好呀', 'nihao');
assert.equal(keyboard.matches('fixture', 'ni')[0], '你好', 'frequency outranks recency');
keyboard.remember('fixture', '你好呀', 'nihao');
assert.equal(keyboard.matches('fixture', 'ni')[0], '你好呀', 'equal counts prefer latest');
data.learned = JSON.parse(JSON.stringify(data.learned));
data.learned.push({text:'你号', code:'nihao', enabled:true});
keyboard.remember('fixture', '你号', 'nihao');
assert.equal(data.learned[2].selections, 2, 'legacy words start with one selection');
data.learned[0].selections = 65535;
const before = writes;
keyboard.remember('fixture', '你好呀', 'nihao');
assert.equal(writes, before);
assert.equal(data.learned[0].selections, 65535);
console.log('Learned recall: counts, recency, legacy rows, saturation and disabled entries passed');
{
  const saved = data.learned;
  assert.equal(api.ImeVocabulary.learnedLimit, 2000);
  data.learned = Array.from({length: 1999}, (_, i) => ({
    text: '词' + String.fromCodePoint(0x4e00 + i), code: 'wlshang', enabled: i !== 0
  }));
  const start = writes;
  keyboard.remember('fixture', '吴老师', 'wlsh', true);
  assert.equal(writes, start, 'external recall must not create a new word');
  keyboard.remember('fixture', '吴老师', 'w\'lsh');
  assert.equal(data.learned.length, 2000);
  const full = JSON.stringify(data.learned);
  keyboard.remember('fixture', '王老师', 'wlsh');
  keyboard.remember('fixture', '吴老师', 'wulaoshi');
  keyboard.remember('fixture', '吴老师', 'wl', true);
  assert.equal(JSON.stringify(data.learned), full, 'no eviction, recoding or prefix credit');
  keyboard.remember('fixture', '吴老师', 'wlsh', true);
  assert.equal(writes, start + 2);
  assert.equal(data.learned[0].selections, 2);
  assert.equal(keyboard.matches('fixture', 'wlsh')[0], '吴老师');
  data.learned = saved;
  console.log('Vocabulary capacity: 1999 to 2000, no eviction, exact recall credit passed');
}
{
  const saved = data.learned;
  data.learned = [];
  const part = (text, code, before, after) => keyboard.confirmedSegment('fixture', text, code, before, after);
  part('吴', 'w', '1:wlsh', '2:lsh');
  assert.deepEqual(keyboard.matches('fixture', 'wlsh'), []);
  part('老师', 'lsh', '3:lsh', '');
  assert.equal(data.learned.length, 0, 'stale tail cannot form a word');
  part('吴', 'w', '4:wlsh', '5:lsh');
  keyboard.clearChain();
  part('老师', 'lsh', '5:lsh', '');
  assert.equal(data.learned.length, 0, 'failed write or focus reset');
  for (let i = 0; i < 2; i++) {
    part('吴', 'w', '6:wlsh', '7:lsh');
    part('老师', 'lsh', '7:lsh', '');
  }
  assert.equal(data.learned[0].selections, 2);
  keyboard.remember('fixture', '吴老师', 'wlsh', true);
  keyboard.remember('fixture', '吴老师', 'wl', true);
  keyboard.remember('fixture', '王老师', 'wlsh', true);
  assert.equal(data.learned[0].selections, 3);
  assert.equal(data.learned.length, 1);
  part('𠮷', 'j', '8:jlsh', '9:lsh');
  part('老师', 'lsh', '9:lsh', '');
  assert.deepEqual(keyboard.matches('fixture', 'jlsh'), ['𠮷老师']);
  for (const word of ['网络生活','网络社会','网络审核','网络售后','网络商户']) {
    for (let i = 0; i < 3; i++) keyboard.remember('fixture', word, 'wlshenghuo');
  }
  data.learned = JSON.parse(JSON.stringify(data.learned));
  assert.equal(keyboard.matches('fixture', 'wlsh')[0], '吴老师');
  assert.equal(keyboard.matches('fixture', 'wlsh').length, 5);
  data.learned = saved;
}

// Exercise the actual keyboard merge. A learned word already in native rows
// must retain its token while gaining its learned position after the default.
const session = fs.readFileSync(path.join(__dirname, '../entry/src/main/ets/inputmethod/InputSession.ets'), 'utf8');
const body = session.slice(session.indexOf('  private presentCandidates('), session.indexOf('  selectCandidateHandle('));
const compiled = ts.transpileModule(`class Keyboard { ${body} }`, {compilerOptions:{target:ts.ScriptTarget.ES2020}}).outputText;
const storage = new Map();
storage.setOrCreate = storage.set;
// Medical cold path: inject the REAL sync functions (core+wrapper loaded
// from the packaged shards, same loader shape as ime-medical-recall.cjs)
// instead of leaving medicalFirstWordSync undefined. Warm cache = sync hit;
// cold cache = [] from medicalWordsSync and '' from medicalFirstWordSync.
const medCoreSrc = fs.readFileSync(path.join(__dirname, '../entry/src/main/ets/data/ImeMedicalThuoclCore.ts'), 'utf8');
const medCore = {};
new Function('exports', 'require', ts.transpileModule(medCoreSrc, {compilerOptions:{module:ts.ModuleKind.CommonJS, target:ts.ScriptTarget.ES2020}}).outputText)(medCore, () => ({}));
const medWrapSrc = fs.readFileSync(path.join(__dirname, '../entry/src/main/ets/data/ImeMedicalThuocl.ets'), 'utf8');
const medWrap = {};
new Function('exports', 'require', ts.transpileModule(medWrapSrc, {compilerOptions:{module:ts.ModuleKind.CommonJS, target:ts.ScriptTarget.ES2020}}).outputText)(medWrap, (id) => {
  if (id.includes('LocalizationKit')) return {};
  if (id.includes('ArkTS')) return { util: { TextDecoder: { create: () => ({ decodeToString: (b) => new TextDecoder('utf-8').decode(b) }) } } };
  if (id.includes('ImeMedicalThuoclCore')) return medCore;
  throw new Error('unexpected import: ' + id);
});
const medRawfileRoot = path.join(__dirname, '../entry/src/main/resources/rawfile');
medWrap.initMedicalCache({ getRawFileContent: async (p) => new Uint8Array(fs.readFileSync(path.join(medRawfileRoot, p))) });
const panel = new Function('imeStorage', 'candidateContentKey', 'sameStrings', 'medicalFirstWordSync', 'medicalWordsSync', compiled + ';return new Keyboard()')(
  storage, (...args) => JSON.stringify(args), (a,b) => JSON.stringify(a) === JSON.stringify(b), medWrap.medicalFirstWordSync, medWrap.medicalWordsSync);
const rows = ['您好', '你号', '拟稿', '你好', '你好呀'];
Object.assign(panel, {candidateLease: 1, candidateRevision: 3, generation: 1, rimeSession: 'native:test',
  candidateBase: 0, localCandidates: rows, exposedCandidates: [], encoding: 'nihao', nativeRail: () => true,
  localWords: () => keyboard.matches('fixture', 'nihao'), presentation: {offer: fn => fn()}});
panel.presentCandidates(rows);
assert.deepEqual(storage.get('candidates').slice(0,4), ['您好', '你好呀', '你好', '你号']);
assert.deepEqual(storage.get('candidateHandles').slice(0,4).map(h => h.token), ['0', '4', '3', '1']);
const beforeRefresh = storage.get('candidates').slice();
panel.localWords = () => ['你号', '你好'];
panel.presentCandidates(rows);
assert.deepEqual(storage.get('candidates'), beforeRefresh, 'visible positions stay fixed within a lease');
panel.candidateLease++;
panel.exposedCandidates = [];
panel.nativeRailRevision = panel.candidateRevision;
panel.presentCandidates(rows);
assert.deepEqual(storage.get('candidates'), rows, 'explicit syllable filters keep decoder order');
console.log('Keyboard rank, native token identity, stable positions and locked spelling passed');

// --- Cold medical promotion through presentCandidates (real core/wrapper).
// Premise checks via the REAL sync APIs: cold cache misses, warm hits.
(async () => {
  const token = medWrap.captureMedicalToken('amxl');
  const cold = await medWrap.medicalWordsAsyncValidated('amxl', token);
  assert.equal(cold.stale, false, 'premise: amxl cold load validated');
  assert.equal(cold.hits[0].word, '阿莫西林', 'premise: real shard amxl first');
  assert.equal(medWrap.medicalFirstWordSync('amxl'), '阿莫西林', 'premise: warm medicalFirstWordSync');
  const token2 = medWrap.captureMedicalToken('ysejsg');
  await medWrap.medicalWordsAsyncValidated('ysejsg', token2);
  assert.equal(medWrap.medicalFirstWordSync('ysejsg'), '盐酸二甲双胍', 'premise: warm ysejsg first');

  function coldPanel(encoding, rows) {
    const s2 = new Map(); s2.setOrCreate = s2.set;
    s2.set('page', 0); s2.set('candidatesLoading', false); s2.set('pendingCommit', false); s2.set('expandedFilterPrefix', '');
    const p = new Function('imeStorage', 'candidateContentKey', 'sameStrings', 'medicalFirstWordSync', 'medicalWordsSync', compiled + ';return new Keyboard()')(
      s2, (...a) => JSON.stringify(a), (a, b) => JSON.stringify(a) === JSON.stringify(b), medWrap.medicalFirstWordSync, medWrap.medicalWordsSync);
    Object.assign(p, {candidateLease: 1, candidateRevision: 3, generation: 1, rimeSession: 'native:test',
      candidateBase: 0, candidatesAppended: false, nativeRailRevision: -1, localCandidates: rows,
      exposedCandidates: [], exposedHandles: [], encoding, nativeRail: () => false,
      presentation: {offer: fn => fn()}});
    return {p, s2};
  }

  // 1) Cold: ordinary presented first, then callback present appends the
  //    medical word; promotion must move it to first position (amxl + ysejsg).
  for (const [code, word] of [['amxl', '阿莫西林'], ['ysejsg', '盐酸二甲双胍']]) {
    const medWords = medWrap.medicalWordsSync(code);
    assert.ok(medWords.includes(word), 'premise: sync recall includes ' + code);
    const rows = ['普通候选', '备用候选'];
    const {p, s2} = coldPanel(code, rows);
    // First presentation (cold): localWords has no medical word yet — the
    // shard was not cached at keystroke time. Simulate by presenting only
    // ordinary rows, then a second present with the now-warm word.
    p.localWords = () => [];
    p.presentCandidates(rows);
    assert.deepEqual(s2.get('candidates'), rows, code + ': ordinary first on cold presentation');
    p.localWords = () => [word];
    p.presentCandidates(rows);
    assert.equal(s2.get('candidates')[0], word, code + ': cold callback promotes medical word to first');
    // 2) Original token/identity preserved: handle object identity is the
    //    same slot moved, token unchanged from its appended presentation.
    const promoted = s2.get('candidateHandles')[0];
    assert.equal(promoted.text, word);
    assert.equal(promoted.token, word, 'external medical token is the text itself (unchanged on promotion)');
    assert.equal(promoted.source, 'vocabulary');
    // Idempotent: re-present keeps it first and singular.
    p.presentCandidates(rows);
    assert.equal(s2.get('candidates')[0], word, code + ': promotion idempotent');
    assert.equal(s2.get('candidates').filter(t => t === word).length, 1, code + ': no duplicate after promotion');
  }

  // 3) Stable learned order preserved for other candidates under promotion.
  {
    const rows = ['您好', '你好呀', '你好'];
    const {p, s2} = coldPanel('amxl', rows);
    p.localWords = () => ['你好呀', '你好']; // learned order, no medical yet
    p.presentCandidates(rows);
    // Rank by learned words: token0 stays first, then learned order.
    const before = s2.get('candidates').slice();
    p.localWords = () => ['你好呀', '你好', '阿莫西林'];
    p.presentCandidates(rows);
    assert.equal(s2.get('candidates')[0], '阿莫西林');
    assert.deepEqual(s2.get('candidates').slice(1), before, 'learned order preserved after promotion');
  }

  // 4) Forced-syllable lock must NOT promote (nativeRailRevision locked).
  {
    const rows = ['普通候选', '备用候选'];
    const {p, s2} = coldPanel('amxl', rows);
    p.localWords = () => [];
    p.presentCandidates(rows);
    p.nativeRailRevision = p.candidateRevision; // explicit syllable lock active
    p.localWords = () => ['阿莫西林'];
    p.presentCandidates(rows);
    assert.notEqual(s2.get('candidates')[0], '阿莫西林', 'forced-syllable-locked case must not promote');
    assert.equal(s2.get('candidates')[0], '普通候选');
  }

  // 5) Expired/stale callback must not pollute: superseding lease (new
  //    composition/edit generation) clears exposure; the old medical word
  //    must not be re-presented into the new lease.
  {
    const rows = ['普通候选', '备用候选'];
    const {p, s2} = coldPanel('amxl', rows);
    p.localWords = () => [];
    p.presentCandidates(rows);
    p.candidateLease++; // superseding presentCandidates / new generation
    p.exposedCandidates = [];
    p.localWords = () => []; // stale refresh for the OLD encoding finds nothing for the new one
    p.encoding = 'nihao';
    p.presentCandidates(rows);
    assert.deepEqual(s2.get('candidates'), rows, 'stale callback must not pollute current candidates');
    assert.ok(!s2.get('candidates').includes('阿莫西林'), 'stale medical word absent from new lease');
  }
  console.log('Cold medical promotion: first-position, token identity, learned order, forced-syllable lock and stale-callback cases passed');
})().catch((e) => { console.error(e); process.exit(1); });

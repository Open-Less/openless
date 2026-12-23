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

// Exercise the actual keyboard merge. A learned word already in native rows
// must retain its token while gaining its learned position after the default.
const session = fs.readFileSync(path.join(__dirname, '../entry/src/main/ets/inputmethod/InputSession.ets'), 'utf8');
const body = session.slice(session.indexOf('  private presentCandidates('), session.indexOf('  selectCandidateHandle('));
const compiled = ts.transpileModule(`class Keyboard { ${body} }`, {compilerOptions:{target:ts.ScriptTarget.ES2020}}).outputText;
const storage = new Map();
storage.setOrCreate = storage.set;
const panel = new Function('imeStorage', 'candidateContentKey', 'sameStrings', compiled + ';return new Keyboard()')(
  storage, (...args) => JSON.stringify(args), (a,b) => JSON.stringify(a) === JSON.stringify(b));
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

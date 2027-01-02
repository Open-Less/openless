// Run with Node and TypeScript. Only OS/native boundaries are simulated.
const assert = require('node:assert/strict');
const path = require('node:path');
const fs = require('node:fs');
const ts = require('typescript');
const root = path.resolve(__dirname, '../entry/src/main/ets');
function load(file, deps = {}) {
  const src = fs.readFileSync(path.join(root, file), 'utf8');
  const code = ts.transpileModule(src, {compilerOptions: {module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020}}).outputText;
  const exports = {};
  new Function('exports', 'require', code)(exports, name => {
    assert.ok(name in deps, name);
    return deps[name];
  });
  return exports;
}
const syllables = load('inputmethod/PinyinSyllables.ets');
const native = load('inputmethod/NativePinyin.ts');
const crowded = ['健康领取玩儿体育', '健康领取', '健康来玩', '健康旅行', '健康乐园', '健康', '加', '家']
  .map((text, i) => ({text, consume_end: i < 5 ? 32 : i === 5 ? 2 : 1}));
const balanced = native.mixPrefixChoices(crowded, 32);
assert.equal(balanced[0], crowded[0]);
assert.equal(balanced[2], crowded[5]);
assert.equal(balanced[4], crowded[6]);
assert.equal(balanced[6], crowded[7]);
assert.deepEqual(new Set(balanced), new Set(crowded));
const {ImeLiveController} = load('imeactor/ImeLiveController.ts', {
  '../inputmethod/FrontendPolicy': load('inputmethod/FrontendPolicy.ts'), '../inputmethod/NativePinyin': native
});
const keys = [];
let dictionary = [...Array(16).fill('两个'), '李'];
const {HarmonyImeLiveDecoder} = load('imeactor/HarmonyImeLiveDecoder.ets', {
  '../inputmethod/NativePinyin': native, '../inputmethod/PinyinSyllables': syllables,
  '../inputmethod/RimeClient': {
    initializeRime: async () => {},
    rimeRequest: async (op, session, prefix) => {
      assert.deepEqual([op, session, prefix], ['predict', '', '𠀀一二三今天天气']);
      return { candidates: [...Array(16).fill('预报'), ...Array.from({length: 17}, (_, i) => `变化${i}`)] };
    }
  }, './ImeLocalContacts': load('imeactor/ImeLocalContacts.ts'),
  './HarmonyContactNames': {HarmonyContactNames: {names: () => ['李明']}},
  'libopenless_harmony.so': {default: {imeActorLiveCall: async (op, handle, key) => {
    keys.push([op, handle, key]);
    if (keys.length === 1) throw Error('old core');
    return JSON.stringify({ok:true, key:key.replace('氣','气')});
  }, imeCandidateDispatchJson: async (_, frame) =>
    response('2', dictionary, JSON.parse(frame).command.request.raw.length)}}
});
function response(request, words, end = 1) {
  const candidates = words.map((text, i) => ({text, id: String(i + 31), consume_end: end}));
  const reply = {status: null, generation: '1', revision: '7', candidates};
  return JSON.stringify({ok: true, response: JSON.stringify({request, events: [{event: 'text_candidates', reply}]})});
}
async function test() {
  const glide = new ImeLiveController(async () => '', {}, async () => ['🙂', '𰻝', 'A𠮷', '你好', '第四'], () => {}, () => {});
  glide.command = async () => ({ events: [{ event: 'glide_decoded', result: { candidates: [{ word: 'biang' }, { word: 'biang' }] } }] });
  const points = [{ x: 0, y: 0 }, { x: 1, y: 1 }];
  glide.glide(points); await glide.tail;
  assert.deepEqual(glide.rows.map(row => row.text), ['𰻝', 'A𠮷', '你好']);
  glide.english = true;
  glide.glide(points); await glide.tail;
  assert.deepEqual(glide.rows.map(row => row.text), ['biang']);
  const decoder = new HarmonyImeLiveDecoder({}, true, 'full', 'assets');
  const predictor = new ImeLiveController(async () => '', {}, async () => [], () => {}, () => {});
  predictor.capture = async () => ({before: '前文𠀀一二三今天天气'});
  predictor.predictor = before => decoder.predict(before);
  let predictionRows;
  predictor.command = async body => { predictionRows = body.dictionary.map(row => row.next); return {events: []}; };
  await predictor.predict();
  assert.deepEqual(predictionRows, ['预报', ...Array.from({length: 15}, (_, i) => `变化${i}`)]);
  assert.equal((await decoder.predict('前文𠀀一二三今天天氣'))[0], '预报');
  assert.deepEqual(keys, [['prediction_key', '', '𠀀一二三今天天气'], ['prediction_key', '', '𠀀一二三今天天氣']]);
  // A late lookup must not dispatch a new prediction over a newer draft.
  let finishLookup;
  predictor.predictor = () => new Promise(resolve => { finishLookup = resolve; });
  let staleCommands = 0;
  predictor.command = async () => { staleCommands++; return {events: []}; };
  const pending = predictor.predict();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(typeof finishLookup, 'function');
  predictor.sequence++;
  predictor.raw = 'ni';
  predictor.rows = [{id:'draft', text:'你'}];
  predictor.enqueue(async () => {});
  await Promise.race([pending, new Promise((_, reject) => setImmediate(() => reject(Error('lookup did not yield'))))]);
  finishLookup(['預報']);
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(staleCommands, 0);
  assert.equal(predictor.raw, 'ni');
  assert.equal(predictor.rows[0].text, '你');
  decoder.candidateHandle = 'test';
  const fallback = ['了','来','里','两','老','啦'];
  // Common initials supplement the native page without dropping the uncommon 17th row.
  assert.deepEqual(await decoder.decode('l'), [...fallback, '李']);
  dictionary = ['了吧', '冷静', '两个', '了解', '利用'];
  assert.deepEqual(await decoder.decode('l'), fallback);
  for (const raw of ['', 'i', 'u', 'v', "'", 'll']) assert.deepEqual(native.initialWords(raw), []);
  const old = new native.NativePinyin('native:2', async frame => response(JSON.parse(frame).request, dictionary), false, syllables.pinyinComplete);
  assert.deepEqual((await old.request('key', '108')).candidates, fallback);
  assert.equal((await old.request('key', '32')).commit, '了');
  assert.equal((await old.request('ack')).input, '');
  const ime = new native.NativePinyin('native:1', async frame => response(JSON.parse(frame).request, ['两个', '里', '𠮷']), false, syllables.pinyinComplete);
  const state = await ime.request('key', '108');
  assert.deepEqual(state.candidates, ['里', '了', '来', '两', '老', '啦', '𠮷']);
  assert.equal((await ime.request('select_absolute', `6@${state.revision}`)).commit, '𠮷');
  await ime.request('ack');
  await ime.request('key', '108');
  assert.equal((await ime.request('key', '32')).commit, '里');

  const locked = new native.NativePinyin('native:3', async frame => {
    const {request, command} = JSON.parse(frame);
    const raw = command.request.raw;
    return response(request, raw === "ji'hao" ? ['𠮷好', '🙂好', '𠮷', '𠮷好啊'] : ['你'], raw.length);
  }, false, syllables.pinyinComplete);
  let draft;
  for (const key of 'jihaoni') draft = await locked.request('key', String(key.charCodeAt(0)));
  const filtered = await locked.request('filter_spelling', `${draft.revision}@ji'hao`);
  assert.deepEqual(filtered.candidates, ['𠮷好']);
  assert.equal((await locked.request('select_absolute', `0@${filtered.revision}`)).commit, '𠮷好');
  assert.equal((await locked.request('ack')).input, 'ni');
  assert.deepEqual(native.spellingRows('nh', ['𠮷好啊', '𠮷好'], x => x, syllables.pinyinComplete), ['𠮷好']);
  assert.deepEqual(native.spellingRows('bb', ['𰻝𰻝𰻝', '𰻝𰻝'], x => x, syllables.pinyinComplete), ['𰻝𰻝']);
  let fuzzyEnabled = true;
  const fuzzy = new native.NativePinyin('native:4', async frame => {
    const {request, command} = JSON.parse(frame);
    const raw = command.request.raw;
    return response(request, raw === 'li' ? ['🙂', '𠮷好', '𠮷'] : ['你'], raw.length);
  }, false, syllables.pinyinComplete, raw => fuzzyEnabled && raw === 'ni' ? ['li'] : []);
  await fuzzy.request('key', '110');
  const menu = await fuzzy.request('key', '105');
  assert.deepEqual(menu.candidates, ['你', '𠮷']);
  fuzzyEnabled = false;
  await assert.rejects(fuzzy.request('select_absolute', `1@${menu.revision}`), /候选已更新/);
  fuzzyEnabled = true;
  assert.equal((await fuzzy.request('select_absolute', `1@${menu.revision}`)).commit, '𠮷');
  assert.equal((await fuzzy.request('ack')).input, '');
  const mixed = native.selectionRows('jihaon', [
    {text: '𠮷好嗯', consume_end: 6}, {text: '𠮷好', consume_end: 5},
    {text: '𠮷haon', consume_end: 6}, {text: '𠮷xyz', consume_end: 6}
  ], syllables.pinyinComplete);
  assert.deepEqual(mixed[0], {text: '𠮷好', consume_end: 5});
  assert.ok(!mixed.some(row => row.text === '𠮷haon'));
  assert.ok(mixed.some(row => row.text === '𠮷xyz'));
  let snapshot, chosen;
  const host = async (op, handle, payload) => {
    if (op !== 'dispatch') return '{"ok":true}';
    const {command} = JSON.parse(payload);
    if (command.command === 'lock_and_commit') chosen = command;
    const events = command.command === 'publish_pro' ? [{event:'state', snapshot}] : [];
    return JSON.stringify({ok: true, response: JSON.stringify({events})});
  };
  const controller = new ImeLiveController(host, {capture: async () => ({state:{}})}, async () => [], () => {}, () => {});
  controller.pinyinComplete = syllables.pinyinComplete;
  async function publish(raw, words) {
    snapshot = {revision:'42', raw:{id:'0', text:raw}, preferred:'1', candidates:words.map((text,i) => ({id:String(70+i), text}))};
    await controller.command({command:'publish_pro'});
    return controller.rows.filter(row => row.id !== '0' && !row.id.startsWith('page:')).map(row => row.text);
  }
  assert.deepEqual(await publish('l', ['冷静','了解','了']), ['了']);
  assert.deepEqual(await publish('xian', ['西安','仙','先','县','线','现','闲','险']), ['仙','先','县','线','现','闲']);
  controller.space(); await controller.tail;
  assert.equal(chosen.candidate, '71');
  controller.showPage(1); await controller.tail;
  assert.deepEqual(controller.rows.map(r => r.id), ['77','70','0','page:0']);
  controller.space(); await controller.tail;
  assert.equal(chosen.candidate, '77');
  assert.equal(chosen.revision, '42');
  controller.segmentDecoder = async () => new Map();
  const sixteen = Array.from('是时市事十使式试师视世实示识失施');
  assert.deepEqual(await publish('shi', sixteen), sixteen);
  assert.ok(!controller.rows.some(row => row.id.startsWith('page:')));
  const last = controller.rows.find(row => row.text === '施');
  controller.choose(last); await controller.tail;
  assert.equal(chosen.candidate, '85');
  assert.equal(chosen.revision, '42');
  controller.segmentDecoder = undefined;
  assert.deepEqual(await publish("xi'an", ['西安','先']), ['西安','先']);
  assert.deepEqual(await publish('nh', ['你好啊','你好','你']), ['你好','你']);
  assert.deepEqual(await publish('nih', ['你好吗','你好','你']), ['你好','你','你好吗']);
  assert.deepEqual(await publish('xianz', ['现在已经','现在','先']), ['现在','先','现在已经']);
  assert.deepEqual(await publish('nihao', ['你好啊','你好','你']), ['你好','你','你好啊']);
  const priors = process.argv[2] ? JSON.parse(fs.readFileSync(process.argv[2], 'utf8')) : [
    ['li','里','力','理','李'], ['lin','林','临','琳'], ['ling','令','灵','领'], ['shi','是','时'],
    [':nh','你好'], [':zg','这个','中国']
  ];
  native.loadPinyinPriors([['ji', '𠮷', '吉', '𠮷好', '🙂'], [':jh', '𰻝', '𠮷好']]);
  assert.deepEqual(native.selectionRows('ji', [], syllables.pinyinComplete).map(r => r.text), ['𠮷', '吉']);
  const initials = ['计划', '机会', '集合', '江湖', '激活', '结婚', '𰻝', '𠮷好'];
  assert.equal(native.spellingRows('jh', initials, x => x, syllables.pinyinComplete)[0], '𠮷好');
  const singles = [['shang', '上', '商', '伤'], ['hai', '还', '海', '害']];
  const phrases = ['伤害', '上海', '商海', '上还'];
  native.loadPinyinPriors(singles);
  assert.deepEqual(native.spellingRows('shanghai', phrases, x => x, syllables.pinyinComplete), phrases);
  native.loadPinyinPriors([...singles, ['shanghai', '商海', '上海']]);
  assert.deepEqual(native.spellingRows('shanghai', phrases, x => x, syllables.pinyinComplete),
    ['伤害', '商海', '上海', '上还']);
  native.loadPinyinPriors(priors);
  for (const [key, first, ...rest] of priors) {
    if (!syllables.pinyinComplete(key) || key.length === 1) continue;
    const all = native.selectionRows(key, [], syllables.pinyinComplete);
    assert.deepEqual(all.map(r => r.text), [first, ...rest]);
    assert.ok(all.every(r => r.consume_end === key.length));
  }
  for (const [raw, first, words] of [['li','里',['㰀','丽','例','俐']], ['lin','临',['临','亃','僯']], ['lin','林',['亃','临','僯']],
    ['ling','令',['㥄','令','伶','凌']], ['shi','是',['䏡','世','乨']]]) {
    dictionary = words;
    const ordered = await decoder.decode(raw);
    assert.equal(ordered[0], first);
    assert.equal(ordered.filter(word => word === first).length, 1);
  }
  dictionary = ['女孩','你会','你回','男孩','内涵','您好','你还','你好','年后','农户'];
  assert.equal((await decoder.decode('nh'))[0], '你好');
  assert.equal((await publish('nh', dictionary))[0], '你好');
  controller.space(); await controller.tail;
  assert.equal(chosen.candidate, '77');
  assert.deepEqual(await publish('zg', ['中国','主管','整个','最高','职工','这个','资格']), ['中国','主管','整个','最高','职工','这个']);
  assert.deepEqual(await publish('zg', ['中国','主管','整个','最高','职工','资格','这个']), ['这个','中国','主管','整个','最高','职工']);
  assert.deepEqual(await publish("xi'an", ['西安','先']), ['西安','先']);
  assert.deepEqual(await publish('nih', ['你还','你好']), ['你还','你好']);
  dictionary = ['冷']; // partial native row consumes l, not li
  await old.request('key', '108');
  const li = await old.request('key', '105');
  assert.equal(li.candidates[0], '里');
  assert.equal((await old.request('select_absolute', `${li.candidates.indexOf('冷')}@${li.revision}`)).commit, '冷');
  assert.equal((await old.request('ack')).input, 'i');
  await old.request('clear');
  await old.request('key', '108'); await old.request('key', '105');
  assert.equal((await old.request('key','32')).commit, '里');
  assert.equal((await old.request('ack')).input, '');
  controller.proConfig = {scheme:'wubi86'};
  assert.deepEqual(await publish('l', ['两个','里']), ['两个','里']);
  console.log('Harmony short spelling, native selection, actor paging and space PASS');
}
test().catch(error => {console.error(error); process.exitCode = 1;});

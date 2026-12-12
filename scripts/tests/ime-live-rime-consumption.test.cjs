// Execute the production ETS decoder (TypeScript-transpiled), not a rewritten validator.
const assert = require('node:assert/strict');
const test = require('node:test');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const root = path.resolve(__dirname, '../..');
const ts = require(path.join(root, 'openless-all/app/node_modules/typescript/lib/typescript.js'));
const source = fs.readFileSync(path.join(root, 'openless-all/harmony/entry/src/main/ets/imeactor/HarmonyImeLiveDecoder.ets'), 'utf8');
function decoder(response, contacts=[]) {
  const exports = {};
  const code = ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 } }).outputText;
  vm.runInNewContext(code, { exports, require(name) {
    if (name.includes('RimeClient')) return { initializeRime: async()=>{}, rimeRequest: async(op,session,arg)=>op==='create_exact'?{session:'s'}:typeof response==='function'?response(op,session,arg):response };
    if (name.includes('HarmonyContactNames')) return { HarmonyContactNames: { names:()=>[] } };
    if (name.includes('ImeLocalContacts')) return { contactCompletions:(_raw,rows)=>rows.concat(contacts) };
    throw new Error(name);
  }});
  return new exports.HarmonyImeLiveDecoder({filesDir:'test',resourceManager:{},cacheDir:'test'});
}
function row(index,end=5,revision=7) {
  return {text:'你好', index, revision, identity:`s:${revision}:${index}`, source:'phrase', consumeStart:0, consumeEnd:end, fullConsumption:true};
}
function state(rows) { return {session:'s',input:'nihao',commit:'',revision:7,structuredCandidates:rows}; }
async function decode(value) { const d=decoder(value); try{return Array.from(await d.decode('nihao'));} finally { d.close(); } }
test('complete native candidate reaches the production adapter', async()=> {
  assert.deepEqual(await decode(state([row(0)])), ['你好']);
});
test('same text at a partial span or expired revision never borrows full consumption', async()=> {
  assert.deepEqual(await decode(state([row(0,2),row(1,5,6)])), []);
  assert.deepEqual(await decode(state([row(0,2),row(1,5,7)])), ['你好']);
});
test('rank/identity/source mismatches rejected', async()=> {
  for(const patch of [{index:1},{identity:'s:6:0'},{source:null},{consumeStart:1},{fullConsumption:false}]) {
    assert.deepEqual(await decode(state([{...row(0),...patch}])), []);
  }
});
test('wrong session, raw input or pending commit rejected', async()=> {
  for(const patch of [{session:'old'},{input:'ni'},{commit:'你好'}]) {
    assert.deepEqual(await decode({...state([row(0)]),...patch}), []);
  }
});
test('evidence keeps native rank after filtering and external contacts have none', async()=> {
  const d=decoder(state([row(0,2),row(1)]), ['联系人']); const facts=[];
  try {
    assert.deepEqual(Array.from(await d.decode('nihao',true,facts)), ['你好','联系人']);
    assert.deepEqual(JSON.parse(JSON.stringify(facts)), [{rank:1,consume_start:0,consume_end:5},null]);
  } finally { d.close(); }
});
test('optional replay does not invalidate continuous primary append', async()=> {
  const calls=[];
  const d=decoder((op,_session,arg)=>{
    calls.push([op,arg]); const input=arg.split('\n').at(-1);
    return {...state([row(0,input.length)]),input};
  });
  try {
    for(const [input,enabled] of [['ni',true],['nihao',true],['niha',true],['nihaoma',false],['nihaomaa',true]]) await d.decode(input,enabled,[]);
    assert.deepEqual(calls.map(c=>c[0]), ['decode_batch','decode_append','decode_batch','decode_batch','decode_append']);
    assert.equal(calls[4][1], 'niha\nnihaomaa');
    assert.equal(calls[1][1], 'ni\nnihao');
  } finally { d.close(); }
});
test('closed production adapter does not publish', async()=> {
  const d=decoder(state([row(0)])); const pending=d.decode('nihao'); d.close();
  assert.deepEqual(Array.from(await pending), []);
});

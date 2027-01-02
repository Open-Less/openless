// Synthetic picker and storage only. Never access device contacts.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const ts = require('typescript');
function load(file, deps = {}) {
  const source = fs.readFileSync(path.join(__dirname, '../entry/src/main/ets/imeactor', file), 'utf8');
  const code = ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 } }).outputText;
  const api = {};
  new Function('exports', 'require', code)(api, key => { assert.ok(key in deps); return deps[key]; });
  return api;
}
let rows = [], opens = 0;
const storage = { accessSync: () => true, OpenMode: {}, openSync() { opens++; throw Error('unexpected write'); } };
const { HarmonyContactNames: contacts } = load('HarmonyContactNames.ets', {
  './ImeLocalContacts': load('ImeLocalContacts.ts'), '@ohos.file.fs': {default:storage},
  '@ohos.util': {default:{generateRandomUUID:()=> 'synthetic'}},
  '@ohos.contact': {default:{selectContacts:async()=>rows}},
});
const context = {filesDir:'mock'};
async function verify() {
  assert.throws(() => contacts.save(context, [' ', '\u0001']), /contact_names_empty/);
  assert.equal(opens, 0);
  assert.deepEqual(await contacts.queryNames(context), []);
  rows = [{}, {name:{fullName:'  '}}, {name:{fullName:'x'.repeat(65)}}];
  assert.deepEqual(await contacts.queryNames(context), []);
  rows.push({name:{fullName:' 测试甲 '}}, {name:{fullName:'测试甲'}});
  assert.deepEqual(await contacts.queryNames(context), ['测试甲']);
  rows = Array.from({length:300}, (_,i)=>({name:{fullName:`合成${i}`}}));
  assert.equal((await contacts.queryNames(context)).length, 256);
  assert.equal(opens, 0);
  console.log('Empty import protection, deduplication and limit passed');
}
verify();

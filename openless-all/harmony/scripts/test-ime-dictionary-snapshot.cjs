// Exercise the production initializer with in-memory platform and native boundaries.
const assert = require('node:assert/strict');
const ts = require('typescript');
const source = require('node:fs').readFileSync(require('node:path').join(__dirname,'../entry/src/main/ets/inputmethod/RimeClient.ets'),'utf8');
const part = source.slice(source.indexOf('function exists('), source.indexOf('let initialization:')) +
  source.slice(source.indexOf('export function initializeRime(')).split('\n}')[0] + '\n}';
const code = ts.transpileModule(part,{compilerOptions:{target:ts.ScriptTarget.ES2020,module:ts.ModuleKind.CommonJS}}).outputText;
const shared = '/app/rime-shared-1.17.0-ice-da1fbe60-v1';
const current = shared + '/public-updates-v1/current';
async function check(size, bundled, fail, expected, candidate=current) {
  const paths = new Map([[shared,0],[shared+'/predict.db',0]]);
  if (size !== undefined) paths.set(current+'/predict.db',size);
  const calls = [];
  const fs = { accessSync:p=>paths.has(p), statSync:p=>{
    if(!paths.has(p)) throw Error('absent');
    return {size:paths.get(p),isFile:()=>true};
  }, OpenMode:{}, open:async p=>({fd:p}),write:async(p,b)=>{paths.set(p,b.byteLength);return b.byteLength;},
  close:async()=>{},rename:async(a,b)=>paths.set(b,paths.get(a)) };
  const api = {};
  const dictionary = async (a,b,op)=>({data_path:op==='ime_dictionary_select'?candidate:shared+'/public-updates-v1/old'});
  const request = async (op,data)=>{calls.push(data);if(fail&&calls.length===1)throw Error('bad schema');};
  new Function('exports','fs','util','dictionaryOperation','rimeRequest',
    'let initialization,fuzzyApplied,pendingRedeploy;const patchState=()=>null;'+code)(api,fs,{TextDecoder:{create:()=>({decodeToString:()=>JSON.stringify(bundled?['predict.db']:[])})}},dictionary,request);
  await api.initializeRime('/app',{getRawFileContent:async()=>new Uint8Array(12)});
  assert.deepEqual(calls,expected);
  assert.equal(paths.get(shared+'/predict.db'),bundled?12:0);
}
(async()=>{
  await check(undefined,true,false,[shared]);
  await check(0,true,false,[shared]);
  await check(8,true,false,[current]);
  await check(8,true,true,[current,shared]);
  await check(undefined,false,false,[current]);
  await check(undefined,false,false,[shared],current+'/../../other');
  console.log('Harmony dictionary snapshot: 6 cases PASS');
})().catch(e=>{console.error(e);process.exitCode=1;});

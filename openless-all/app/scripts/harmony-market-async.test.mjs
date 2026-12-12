import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';
import { test } from 'node:test';
const read = (path) => readFileSync(new URL('../../harmony/' + path, import.meta.url), 'utf8');
const source = read('entry/src/main/ets/HarmonyApi.ets').replace(/^import .*;\n/gm, '');
const compiled = ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } }).outputText;

test('catalogue reads bypass blocked writes and never depend on credential/AssetStore publication', async () => {
  const calls = [];
  let release;
  const exports = {}, store = new Map();
  vm.runInNewContext(compiled, { exports, console, VoiceClient: class {}, AppStorage:{setOrCreate:(k,v)=>store.set(k,v)},
    nativeHost: { invokeAsync: async (command) => {
      calls.push(command);
      if (command === 'slow_write') return new Promise((resolve) => { release = resolve; });
      if (command === '__credential_writes') return JSON.stringify({ ok: true, value: [] });
      if (command === '__revision_snapshot') return JSON.stringify({ ok: true, value: {} });
      return JSON.stringify({ ok: true, value: [{ id: 'real-core-result' }] });
    } },
    publishVoiceConfiguration: async () => { throw new Error('AssetStore unavailable'); },
  });
  const api = new exports.HarmonyApi();
  const slow = api.invokeAsync('slow_write', '{}');
  await new Promise((resolve) => setImmediate(resolve));
  for (const command of ['marketplace_list', 'marketplace_detail', 'marketplace_auth_status']) {
    const reply = JSON.parse(await api.invokeAsync(command, '{}'));
    assert.equal(reply.ok, true);
    assert.equal(reply.value[0].id, 'real-core-result');
  }
  assert.deepEqual(calls, ['__credential_writes', 'slow_write', 'marketplace_list', 'marketplace_detail', 'marketplace_auth_status']);
  release(JSON.stringify({ ok: true, value: true }));
  assert.equal(JSON.parse(await slow).value, true);
  assert.equal(store.get('voiceMirrorPending'), true);
  assert.equal(JSON.parse(await api.invokeAsync('marketplace_list', '{}')).ok, true);
});

test('startup and committed channel survive failed mirror and revision notification; retry publishes only the mirror', async () => {
  const calls = [], store = new Map(), exports = {};
  let offline = true, failCredentials = false;
  vm.runInNewContext(compiled, { exports, console, VoiceClient: class {},
    AppStorage: {setOrCreate:(k,v)=>store.set(k,v)},
    restoreHarmonyCredentials:async()=>{if(failCredentials) throw Error('credentials');},
    publishVoiceConfiguration:async()=>{calls.push('publish'); if(offline) throw Error('AssetStore');},
    nativeHost:{invokeAsync:async command=>{
      calls.push(command);
      if(command==='__revision_snapshot') throw Error('revision');
      return JSON.stringify({ok:true,value:command==='create_channel'?'id-1':[]});
    }},
  });
  const api = new exports.HarmonyApi();
  await api.restoreCredentials(); await api.retryVoiceMirror();
  assert.equal(store.get('voiceMirrorPending'), true);
  assert.equal(JSON.parse(await api.invokeAsync('create_channel','{}')).value,'id-1');
  offline=false; await api.retryVoiceMirror();
  assert.equal(store.get('voiceMirrorPending'),false);
  assert.equal(calls.filter(c=>c==='create_channel').length,1);
  failCredentials=true; await assert.rejects(api.restoreCredentials(),/credentials/);
});

test('market HTTP work runs on the N-API worker, not its UI-thread callback', () => {
  const cpp = read('entry/src/main/cpp/bridge.cpp');
  const invoke = cpp.slice(cpp.indexOf('static napi_value InvokeAsync(napi_env env, napi_callback_info info) {'), cpp.indexOf('static napi_value RimeAsync(napi_env env, napi_callback_info info) {'));
  assert.match(invoke, /return Submit\(/);
  const submit = cpp.slice(cpp.indexOf('static napi_value Submit('),cpp.indexOf('static napi_value InvokeAsync(napi_env env, napi_callback_info info) {'));
  assert.match(submit, /napi_create_async_work.*!= napi_ok/);
  assert.match(submit, /napi_queue_async_work.*!= napi_ok/);
  assert.doesNotMatch(invoke, /openless_invoke\(/);
  assert.match(cpp.slice(cpp.indexOf('static void ExecuteAsync'), cpp.indexOf('static void CompleteAsync')), /openless_invoke\(/);
  const rust = read('rust/src/lib.rs');
  assert.match(rust.slice(rust.indexOf('"marketplace_list" =>'), rust.indexOf('"marketplace_detail" =>')), /runtime[\s\S]*block_on[\s\S]*\.list\(/);
});

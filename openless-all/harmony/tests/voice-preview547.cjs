// Synthetic native replies only. No device, credentials or transport.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { stripTypeScriptTypes } = require('node:module');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');
const turn = () => new Promise(resolve => setImmediate(resolve));
const src = file => stripTypeScriptTypes(readFileSync(`${__dirname}/../entry/src/main/ets/${file}`, 'utf8')
  .replace(/^import .*$/gm, '').replace(/^export /gm, ''));
const script = new vm.Script([src('imeactor/ImeSpeechDraft.ts'), src('inputmethod/VoiceClient.ets'), 'VoiceClient'].join('\n'));
const ok = value => JSON.stringify({ok:true, value});
function fixture(mode = 'traditional') {
  const calls = [], texts = [], timers = new Set();
  let allowed = true, n = 0, frame = 0, read, poll, create;
  let catalog;
  const Voice = script.runInNewContext({
    setInterval(fn) { timers.add(fn); return fn; }, clearInterval(fn) { timers.delete(fn); },
    setTimeout, clearTimeout, console:{info(){}, warn(){}},
    abilityAccessCtrl:{GrantStatus:{PERMISSION_GRANTED:true},createAtManager:()=>({checkAccessTokenSync:()=>true})},
    inputMethodEngine:{SecurityMode:{FULL:true},getInputMethodAbility:()=>({getSecurityMode:()=>true})},
    restoreVoiceConfiguration:async()=>{}, restoreHarmonyCredentials:async()=>true, usesSystemDictation:()=>false,
    audio:{AudioSamplingRate:{}, AudioChannel:{}, AudioSampleFormat:{}, AudioEncodingType:{}, SourceType:{},
      AudioState:{STATE_RUNNING:1}, createAudioCapturer:async()=>({state:1,on(_,fn){read=fn;},off(){},async start(){},async stop(){},async release(){}})},
    nativeHost:{initBackend:()=>ok(true), feedPcm:async()=>ok(true),
      async imeActorLiveCall(op, handle, json) { calls.push([op, JSON.parse(json), handle]); return ok(true); },
      async invokeAsync(op,json) {
        calls.push([op,JSON.parse(json)]);
        if (op==='get_credentials') return ok({pipelineMode:mode});
        if (op==='ime_list_style_packs' && catalog) {const next=catalog;catalog=undefined;return next.promise;}
        if (op==='ime_list_style_packs') return ok({packs:[{id:'builtin.raw',revision:'r'},{id:'custom',name:'测试',revision:'v1'}]});
        if (op==='ime_repolish') return JSON.parse(json).styleRevision==='v1'?ok('润色终稿'):JSON.stringify({ok:false});
        if (op==='start_dictation') return ok('take'+(++n));
        if (op==='stop_dictation') return ok({rawText:'终稿',polishedText:'处理结果'});
        if (op==='ime_speech_create') return create ? create.promise : ok({ok:true,handle:'h'+n});
        if (op==='ime_speech_poll') return poll.promise;
        return ok({});
      }
    }
  });
  const client = new Voice(true);
  return {client, texts, timers, ops:op=>calls.filter(c=>c[0]===op),
    async start(advanced=false, active=true) {
      await client.start({applicationInfo:{accessTokenId:1}},()=>{},assert.fail,advanced?()=>{}:undefined,7,()=>allowed,undefined,active?t=>texts.push(t):undefined);
      read(new ArrayBuffer(640)); await turn();
    },
    delayCatalog(){catalog=Promise.withResolvers();return catalog;},
    revoke(){allowed=false;}, delayCreate(){create=Promise.withResolvers();return create;},
    tick(){poll=Promise.withResolvers(); for(const fn of timers) fn(); const pending=poll;
      return async text=>{pending.resolve(ok({ok:true,frame:String(++frame),text})); await turn();};}
  };
}
test('one native session; replace offset-rewritten snapshots; final policy unchanged',async()=>{
  const f=fixture(); await f.start();
  assert.deepEqual(f.ops('start_dictation'),[['start_dictation',{streaming:false}]]);
  assert.deepEqual(f.ops('speech_bind'),[['speech_bind',{session:'take1'},'h1']]);
  for(const text of ['合成甲','合成甲','合成乙']) await f.tick()(text);
  const late=f.tick(); const result=await f.client.stop(); await late('迟到');
  assert.deepEqual(f.texts,['合成甲','合成乙']); assert.equal(result.polishedText,'处理结果');
  assert.deepEqual(f.ops('stop_dictation'),[['stop_dictation',{session:'take1',streaming:false,translate:false}]]);
  for(const op of ['speech_final','ime_speech_polish','cancel_dictation']) assert.equal(f.ops(op).length,0);
  assert.equal(f.timers.size,0); assert.equal(f.ops('speech_destroy').length,1);
});
test('cancel + restart, release, revoke and permission loss suppress pending snapshots',async()=>{
  for(const action of ['cancel','endInput','revokeDraft','permission']) {
    const f=fixture(); await f.start(); const late=f.tick();
    if(action==='permission') f.revoke(); else await f.client[action]();
    if(action==='cancel') await f.start();
    await late('旧结果'); assert.deepEqual(f.texts,[]); assert.equal(f.ops('speech_destroy').length,1);
    await f.client.cancel(); assert.equal(f.timers.size,0);
  }
});
test('explicit pack obtains raw once, applies the pinned revision, then translates only that result',async()=>{
  for(const valid of [true,false]) {
    const f=fixture(); await f.start(); const styles=await f.client.recordingStyles();
    assert.equal(styles.length,1); assert.equal(styles[0].revision,'v1');
    const translations=[]; const output=await f.client.stop('polish','custom',async (text,lang)=>{translations.push([text,lang]);return 'translated'},'en',valid?'v1':'obsolete');
    assert.equal(output.rawText,'终稿'); assert.equal(f.ops('stop_dictation')[0][1].rawRequested,true);
    assert.equal(f.ops('ime_recording_choice').length,0); assert.equal(f.ops('ime_repolish').length,1);
    assert.deepEqual(translations,valid? [['润色终稿','en']]:[]);
    assert.equal(output.polishedText,valid?'translated':''); if(!valid) assert.equal(output.choiceFailed,true);
  }
});
test('pending creation never blocks stop; late owner destroyed; creation failure harmless',async()=>{
  for(const fail of [false,true]) {
    const f=fixture(), gate=f.delayCreate(); await f.start();
    if(fail) gate.reject(Error('unavailable'));
    assert.equal((await f.client.stop('default')).rawText,'终稿');
    if(!fail) gate.resolve(ok({ok:true,handle:'late'})); await turn();
    assert.equal(f.ops('speech_bind').length,0); assert.equal(f.ops('speech_destroy').length,fail?0:1); assert.equal(f.timers.size,0);
  }
});
test('advanced draft is exclusive; no observer without callback or separate ASR',async()=>{
  for(const [mode,advanced,active,count] of [['traditional',true,true,1],['traditional',false,false,0],['omni',false,true,0]]) {
    const f=fixture(mode); await f.start(advanced,active); assert.equal(f.ops('ime_speech_create').length,count);
    assert.equal(f.ops('start_dictation')[0][1].streaming,advanced); await f.client.cancel();
  }
});
test('a delayed menu cannot replace the next recording catalog',async()=>{
  const f=fixture();await f.start();const lag=f.delayCatalog();
  const stale=f.client.recordingStyles();await turn();assert.equal(f.ops('ime_list_style_packs').length,1);
  await f.client.cancel();await f.start();
  const fresh=await f.client.recordingStyles();assert.equal(fresh[0].revision,'v1');
  lag.resolve(ok({packs:[{id:'obsolete',revision:'old'}]}));
  await assert.rejects(stale,/录音已取消/);assert.equal(f.ops('ime_recording_choice').length,0);await f.client.cancel();
});

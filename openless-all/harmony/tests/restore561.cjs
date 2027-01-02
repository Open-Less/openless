const {test} = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const src = require('node:fs').readFileSync(`${__dirname}/../entry/src/main/ets/inputmethod/InputSession.ets`, 'utf8');
const methods = src.slice(src.indexOf('  private voiceError('), src.indexOf('  /**\n   * Photo input'));
const voice = require('node:fs').readFileSync(`${__dirname}/../entry/src/main/ets/inputmethod/VoiceClient.ets`, 'utf8')
const client = voice.replace(/^import .*$/gm, '').replace(/^export /gm, '')
const translation = src.slice(src.indexOf('  private assistantLanguageIdx:'), src.indexOf('  enableAssistantFeature('))
const script = new vm.Script(require('node:module').stripTypeScriptTypes(`${client}
class InputSession {${translation}${methods}} new InputSession()`));

test('English take: direct, system and pinned style reject echoes, preserve drafts and honor ticket opt-in', async () => {
  for (const system of [false,true]) for (const order of ['none','style-first','language-first']) {
    const polish = order !== 'none'
    for (const outcome of ['disabled','echo','success','local','denied','native']) {
      const {s,store,writes,style} = fixture()
      const raw = outcome === 'local' ? '你好' : '我们去北京站'
      const ticket = [], ops = []
      s.actorProConfig = () => ({translation_cloud:outcome !== 'disabled' && outcome !== 'local'})
      s.translateViaTicket = async (text,from,to,current) => {
        ticket.push([text,from,to]); assert.ok(current()); return outcome === 'echo' ? text + '。' : 'Let’s go to 北京站'
      }
      const context = {setTimeout, clearTimeout, restoreVoiceConfiguration:async()=>{},nativeHost:{invokeAsync:async (op,json)=>{
        ops.push([op,JSON.parse(json)])
        if(op==='ime_recording_choice' && outcome==='denied')return JSON.stringify({ok:false,error:'inactive'})
        const value = op==='ime_repolish' ? raw+'！' : {rawText:raw, polishedText:outcome==='native'?'Go to Beijing':raw+'。'}
        return JSON.stringify({ok:true,value})
      }}}
      const vc = vm.runInNewContext(require('node:module').stripTypeScriptTypes(client+'\nnew VoiceClient(true)'),context)
      Object.assign(vc,{check(){},dispose:async()=>{},closeLocal:async()=>{},closePreview(){},run:{session:'a',coreFrameSent:true,localFrameSent:true,
        systemSpeech:system?{finish(){},dispose(){}}:undefined,systemResult:Promise.resolve(raw)}})
      s.voice.stop=vc.stop.bind(vc)
      await s.startVoice()
      store.set('voiceSystemListening',system)
      function pickStyle() { s.changeVoicePicker('polish'); s.chooseTakeOption('polish',style) }
      if(order === 'style-first') pickStyle()
      s.changeVoicePicker('translate')
      if(system || order === 'style-first'){
        s.chooseTakeOption('translate',{id:'fr',name:'法语'})
        assert.ok(!store.get('voiceLangId'))
      }
      s.chooseTakeOption('translate',{id:'en',name:'英语'})
      if(order === 'language-first') pickStyle()
      if(polish) assert.equal(store.get('voiceStyleId'),style.id)
      assert.equal(store.get('voiceLangId'),'en')
      assert.equal(store.get('voicePhase'),'recording')
      assert.deepEqual(writes,[])
      await s.stopVoice('default'); await s.queue
      const native = !system && !polish
      if(native){
        assert.equal(ops[0][1].language,'en');assert.equal(ops[1][1].translate,outcome!=='denied')
        if(outcome==='denied')assert.equal(ops[1][1].rawRequested,true)
      }
      if(outcome==='disabled'||outcome==='echo'){
        assert.deepEqual(writes,[]);assert.equal(store.get('voicePhase'),'review');assert.equal(store.get('voiceText'),raw)
        assert.match(store.get('status'),/未获得有效译文/)
      }else assert.deepEqual(writes,[outcome==='local'?'hello':native&&outcome==='native'?'Go to Beijing':'Let’s go to 北京站'])
      const bypass=outcome==='disabled'||outcome==='local'||native&&outcome==='native'
      assert.deepEqual(ticket,bypass?[]:[[polish?raw+'！':raw,'zh','en']])
    }
  }
})

test('translation disabled blocks target selection even with cloud permission', async () => {
  const {s,store} = fixture()
  s.actorProConfig = () => ({translation:false,translation_cloud:true})
  await s.startVoice()
  s.changeVoicePicker('translate')
  for(const system of [false,true]) {
    store.set('voiceSystemListening',system)
    s.chooseTakeOption('translate',{id:'en',name:'英语'})
    assert.ok(!store.get('voiceLangId'))
    assert.match(s.voiceTranslationIssue(''),/开启翻译输入/)
  }
})

function fixture(result = {}, ok = true) {
  const store = new Map(Object.entries({voicePhase: 'idle', keyboardLayout: 'voice', connected: true}));
  const calls = [], writes = [], snapshots = [];
  const imeStorage = {get: k => store.get(k), setOrCreate(k, v) { store.set(k, v);
    if (k === 'voicePhase' && v === 'idle') snapshots.push(Object.fromEntries(store));
  }};
  const s = script.runInNewContext({imeStorage, setTimeout, clearTimeout, inputMethodEngine: {PATTERN_TEXT: 1}});
  const style = {id: 'short', name: '精简', revision: 'v2'};
  Object.assign(s, {generation: 1, voiceGeneration: 0, context: {}, queue: Promise.resolve(), pendingEdits: 0,
    client: {getEditorAttributeSync: () => ({inputPattern: 1}), insertText: async text => {writes.push(text); return ok;}},
    restrictedGrant: () => ({generation: s.generation, client: s.client}), grantValid: g => g.generation === s.generation && g.client === s.client,
    voiceAllowed: () => true, fullAccess: () => true, requireFullAccess: () => true, reserveEdit() {s.pendingEdits++; return true;},
    actorProConfig: () => ({translation_cloud: true}),
    polishPackOptions: async () => ({packs: [style, {id: 'builtin.raw'}]}),
    voice: {start: async () => calls.push('mic'), cancel: async () => {}, revokeDraft() {},
      stop: async (intent, choice, _, lang, revision) => {calls.push([intent, choice, lang, revision]); return {rawText: '原文', polishedText: '结果', ...result};}}
  });
  return {s, store, calls, writes, snapshots, style};
}

test('floating system end auto-finishes once, including during startup; pauses and local holds do not', async () => {
  for (const mode of ['early','normal','hold','standard','cancel']) {
    const {s,store,writes,calls} = fixture(); let report;
    if (mode === 'standard') store.set('keyboardLayout','standard');
    s.voice.start = async (...args) => { report=args[6]; if(mode==='early') report('结束',true); };
    await s.startVoice(mode==='hold');
    if(mode!=='early') { report('停顿',false); assert.equal(store.get('voicePhase'),'recording'); }
    if(mode==='cancel') s.cancelVoice();
    report('结束',true); report('结束',true); await new Promise(resolve=>setImmediate(resolve)); await s.queue;
    const auto = mode==='normal'||mode==='early';
    assert.equal(calls.length,auto?1:0,mode); assert.equal(writes.length,auto?1:0,mode);
    assert.equal(store.get('voicePhase'),auto||mode==='cancel'?'idle':'recording',mode);
  }
});

test('standby options do not open mic; one floating tap consumes them and publishes clean idle last', async () => {
  const {s, store, calls, writes, snapshots, style} = fixture({polishedText:'Result'});
  s.changeVoicePicker('polish'); const menu = await s.recordingStyles();
  assert.equal(menu.length, 1); s.chooseTakeOption('polish', menu[0]);
  s.changeVoicePicker('translate'); s.chooseTakeOption('translate', {id: 'en', name: '英语'});
  assert.deepEqual(calls, []); assert.equal(store.get('voicePhase'), 'idle');
  await s.startVoice(); s.changeVoicePicker('polish'); store.set('speechSuggestion', '残留');
  await s.stopVoice('default'); await s.queue;
  assert.deepEqual(calls, ['mic', ['polish', style.id, 'en', style.revision]]); assert.deepEqual(writes, ['Result']);
  for (const k of ['voiceText','voicePartial','voicePicker','voiceStyleId','voiceLangId','speechSuggestion']) assert.equal(snapshots[0][k], '', k);
  assert.equal(store.get('status'), '可输入'); assert.equal(s.voiceGrant, null);
  await s.startVoice(); await s.stopVoice('default'); await s.queue; assert.deepEqual(calls.at(-1), ['default','','','']);
});

test('cancel, hold, editor change and nonfloating layout cannot reuse standby options', async () => {
  for (const mode of ['cancel','hold','switch','layout']) {
    const {s, style, store} = fixture(); s.changeVoicePicker('polish'); s.chooseTakeOption('polish', style);
    assert.equal(store.get('voiceStyleId'), style.id);
    if (mode === 'cancel') s.cancelVoice(); if (mode === 'switch') s.generation++;
    if (mode === 'layout') store.set('keyboardLayout','standard');
    await s.startVoice(mode === 'hold'); assert.equal(store.get('voiceStyleId'), '', mode);
  }
});

test('denied standby and revoked pending catalog do not publish styles', async () => {
  const {s, store} = fixture(); s.fullAccess = () => false; s.changeVoicePicker('polish');
  assert.ok(!store.get('voicePicker')); s.fullAccess = () => true; s.changeVoicePicker('polish');
  const list = s.recordingStyles(); s.cancelVoice(); assert.equal((await list).length, 0);
});

test('fallback, unsafe target and uncertain insertion retain drafts without retry', async () => {
  for (const phase of ['review','preview_only','outcome_unknown']) {
    const {s, store, writes} = fixture({choiceFailed: phase === 'review'}, false);
    await s.startVoice(); if (phase === 'preview_only') s.invalidateVoiceTarget();
    await s.stopVoice('default'); await s.queue; assert.equal(store.get('voicePhase'), phase);
    assert.equal(store.get('voiceText'), phase === 'review' ? '原文' : '结果');
    if (phase === 'outcome_unknown') s.confirmVoice();
    assert.equal(writes.length, phase === 'outcome_unknown' ? 1 : 0);
  }
});

test('two rapid takes: late gather callbacks cannot hide idle orbs or duplicate a write', async () => {
  const panel = require('node:fs').readFileSync(`${__dirname}/../entry/src/main/ets/components/ime/ImeVoicePanel.ets`, 'utf8');
  const sync = panel.slice(panel.indexOf('  private gatherTimer:'), panel.indexOf('  private orbDragged:'));
  const visible = panel.slice(panel.indexOf('  private orbVisible('), panel.indexOf('  @Builder private captureBadge'));
  const timers = [];
  const p = vm.runInNewContext(require('node:module').stripTypeScriptTypes(`class Panel {${sync}${visible}} new Panel()`),
    {setTimeout: cb => timers.push(cb), clearTimeout() {}});
  Object.assign(p, {compact:true, reducedMotion:false, toolsOpen:true});
  const {s, store, writes, snapshots, style} = fixture();
  const set = store.set.bind(store);
  store.set = (k,v) => { set(k,v); if (k === 'voicePhase') { p.phase=v; p.syncCapture(); } return store; };
  for (let i=0; i<2; ++i) {
    await s.startVoice();
    if (i === 0) { s.changeVoicePicker('polish'); s.chooseTakeOption('polish',style); }
    else { timers[0](); assert.equal(p.gathering,false); assert.equal(p.orbVisible(true),true); assert.equal(store.get('voiceStyleId'),''); }
    s.changeVoicePicker('translate');
    await Promise.all([s.stopVoice('default'), s.stopVoice('default')]); await s.queue;
    assert.equal(writes.length,i+1); assert.equal(snapshots.length,i+1);
    assert.equal(p.phase,'idle'); assert.equal(p.toolsOpen,false); assert.equal(p.orbVisible(true),true);
    assert.equal(store.get('voicePicker'),'');
  }
  timers.forEach(cb=>cb()); assert.equal(p.orbVisible(true),true);
  const idle = panel.split("if (this.compactPicker() || this.toolsOpen)")[1].split("} else if (this.phase === 'idle') {")[1].split("} else if (this.phase === 'recording') {")[0];
  assert.deepEqual(Array.from(idle.matchAll(/this\.orb\('([^']+)'[^\n]+?, true, /g),m=>m[1]),['enter','erase','polish','standard']);
});

test('in-take picker back, stale tap, toggle and explicit stop stay in one session', async () => {
  const {s, store, calls, writes, style} = fixture();
  const lang = {id:'ja', name:'日语'};
  await s.startVoice();
  s.changeVoicePicker('polish'); s.chooseTakeOption('polish',style);
  s.changeVoicePicker('translate'); s.changeVoicePicker('');
  s.chooseTakeOption('translate',lang);
  assert.equal(store.get('voiceLangId'),''); assert.equal(store.get('voiceStyleId'),style.id);
  for (const expected of ['ja','','ja']) {
    s.changeVoicePicker('translate'); s.chooseTakeOption('translate',lang);
    assert.equal(store.get('voiceLangId'),expected); assert.equal(store.get('voicePicker'),'');
    assert.equal(store.get('voicePhase'),'recording');
  }
  s.changeVoicePicker('polish'); s.clearTakeOption('polish','stale');
  assert.deepEqual(calls,['mic']); assert.deepEqual(writes,[]);
  await s.stopVoice('default'); await s.queue;
  assert.deepEqual(calls,['mic',['polish',style.id,'ja',style.revision]]);
  assert.deepEqual(writes,['结果']); assert.equal(store.get('voicePhase'),'idle');
  assert.equal(store.get('voicePicker'),'');
});

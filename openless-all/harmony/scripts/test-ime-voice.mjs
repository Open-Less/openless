// node --test scripts/test-ime-voice.mjs (Node >= 22.13); no device, audio or network.
import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { SpeechPcm } from '../entry/src/main/ets/common/SpeechPcm.ts';

function methods(file, from, until, env) {
  const source = readFileSync(new URL(`../entry/src/main/ets/${file}.ets`, import.meta.url), 'utf8');
  const begin = source.indexOf(from), end = source.indexOf(until, begin);
  assert.ok(begin >= 0 && end > begin);
  const js = stripTypeScriptTypes(`class Subject {\n${source.slice(begin, end)}\n}`);
  return Function(...Object.keys(env), `${js}\nreturn new Subject()`)(...Object.values(env));
}
const flush = () => new Promise(resolve => setImmediate(resolve));
const result = { rawText: '原文', polishedText: '润色结果' };
test('late acknowledgement cannot trigger a retry or replace a newer voice state', async () => {
  const { session, state, writes } = setup();
  const ack = Promise.withResolvers();
  session.client.insertText = text => { writes.push(text); return ack.promise; };
  await session.startVoice(true); session.releaseVoiceHold(); await flush();
  assert.equal(state.voicePhase, 'inserting'); await session.queue;
  assert.equal(state.voicePhase, 'outcome_unknown'); assert.equal(session.liveQuarantined, true);
  assert.equal(session.pendingEdits, 0); session.confirmVoice(); session.cancelVoice();
  ack.resolve(true); await flush();
  assert.equal(state.voicePhase, 'idle'); assert.deepEqual(writes, [result.polishedText]);
});

function setup(clock = Date, rimeRequest = undefined) {
  const state = { connected: true, voicePhase: 'idle' }, writes = [], stops = [];
  const imeStorage = { get: k => state[k], setOrCreate: (k, v) => { state[k] = v; } };
  const inputMethodEngine = { PATTERN_TEXT: 1, PATTERN_PASSWORD: 2 };
  const session = methods('inputmethod/InputSession', '  private voiceError(', '  /**\n   * Photo input', { imeStorage, inputMethodEngine, Date:clock, rimeRequest });
  const grants = methods('inputmethod/InputSession', '  private restrictedGrant(', '  /** User-triggered restricted action', {});
  const edits = methods('inputmethod/InputSession', '  private reserveEdit()', '  private clipboardPreviewLease:', { imeStorage });
  const client = { getEditorAttributeSync: () => ({ inputPattern: 1 }), insertText: async t => { writes.push(t); return true; }, insertTextSync: () => writes.push('duplicate') };
  Object.assign(session, {
    context: {}, client, generation: 1, voiceGeneration: 0, queue: Promise.resolve(), pendingEdits: 0,
    voiceAllowed: () => true, requireFullAccess: () => true, fullAccess: () => true,
    actorProConfig:()=>({translation_cloud:true}),
    modeEpoch: 0, queueEpoch: 0, selectionBegin: 0, selectionEnd: 0,
    restrictedGrant: grants.restrictedGrant, grantValid: grants.grantValid, reserveEdit: edits.reserveEdit,
    voice: { endInput() {}, start: async () => {}, cancel: async () => {}, revokeDraft() {}, stop: async intent => { stops.push(intent); return result; } },
  });
  return { session, imeStorage, state, writes, stops };
}

test('failed or timed out processing never presents an intermediate draft as the original', async () => {
  for (const flag of ['choiceFailed','reviewRaw']) {
    for (const rawText of ['原始听写','', '长'.repeat(4097)]) {
      const {session,state,writes}=setup();let draft;state.actorEnabled=state.speechDraftEnabled=true;
      session.voice.start=async(_,level,error,preview)=>{draft=preview};await session.startVoice();
      session.voice.stop=async()=>({rawText,polishedText:'中间润色稿',[flag]:true});
      await session.stopVoice('polish');assert.deepEqual(writes,[]);
      draft({text:'迟到中间稿',revoked:false});
      assert.equal(state.voiceText,rawText);
      if (!rawText) assert.equal(state.voicePhase,'error');
      else if (rawText.length>4096) {assert.equal(state.voicePhase,'preview_only');assert.match(state.status,/原文/);}
      else {assert.equal(state.voicePhase,'review');assert.match(state.status,/请确认原文/);}
      session.confirmVoice();session.confirmVoice();await session.queue;
      assert.deepEqual(writes,rawText==='原始听写'?[rawText]:[]);
    }
  }
});

test('voice rechecks the target after queueing and releases the edit slot', async () => {
  for (const [reason, change] of Object.entries({
    focus: s => { s.client = {}; s.generation++; },
    permission: s => { s.fullAccess = () => false; },
    mode: s => s.modeEpoch++, queue: s => s.queueEpoch++,
    selection: s => s.selectionEnd++, caret: s => s.invalidateVoiceTarget(),
    password: s => { s.client.getEditorAttributeSync = () => ({ inputPattern: 2 }); },
    disconnected: (s, state) => { state.connected = false; },
  })) {
    const { session, state, writes } = setup();
    await session.startVoice();
    const gate = Promise.withResolvers(); session.queue = gate.promise;
    await session.stopVoice('polish');
    session.confirmVoice(); session.confirmVoice();
    assert.equal(session.pendingEdits, 1, reason); change(session, state);
    gate.resolve(); await session.queue;
    assert.deepEqual(writes, [], reason); assert.equal(session.pendingEdits, 0, reason);
    assert.notEqual(state.voicePhase, 'inserting', reason);
  }
});

test('empty external transcript shows a short recovery hint without writing', () => {
  const { session, state, writes } = setup();
  session.voiceError('语音提示：empty or oversized external transcript');
  assert.equal(state.voicePhase, 'error'); assert.match(state.status, /未识别.*分段/);
  assert.deepEqual(writes, []);
});
test('disconnected editor cannot start voice', async () => {
  const { session, state, writes } = setup();
  state.connected = false;
  let starts = 0;
  session.voice.start = async () => { starts++; };
  await session.startVoice(true);
  assert.equal(starts, 0);
  assert.equal(state.voicePhase, 'idle');
  assert.deepEqual(writes, []);
});

test('system partials stay local, respect draft toggles and cannot cross takes', async () => {
  const { session, state, writes } = setup();
  const previews = [];
  session.voice.start = async (...args) => { previews.push(args[6]); };
  await session.startVoice(true); previews[0]('未授权');
  assert.equal(state.voiceSystemListening, true); assert.equal(state.voiceText, '');
  session.cancelVoice(); assert.equal(state.voiceSystemListening, false);
  state.actorEnabled = state.speechDraftEnabled = true;
  await session.startVoice(true); previews[1]('当前'); previews[0]('迟到');
  assert.equal(state.voiceText, '当前'); assert.deepEqual(writes, []);
  state.speechDraftEnabled = false; previews[1]('关闭后');
  assert.equal(state.voiceText, '');
  session.cancelVoice(); state.speechDraftEnabled = true;
  await session.startVoice(true); previews[2]('预览');
  session.releaseVoiceHold(); previews[2]('松手后'); await flush();
  assert.deepEqual(writes, [result.polishedText]);
  previews[2]('提交后'); assert.notEqual(state.voiceText, '提交后');
});

test('hands-free picker round trip keeps the take and ignores late navigation', async () => {
  const {session,state,stops,writes} = setup();
  await session.startVoice(true); session.changeVoicePicker('translate'); assert.equal(state.voicePicker,'');
  session.setHoldRect(3,0,0,50,50); session.moveVoiceHold(-90,20,20); session.releaseVoiceHold();
  for (const intent of ['polish','','translate','']) {
    session.changeVoicePicker(intent); assert.equal(state.voicePicker,intent); assert.equal(state.voicePhase,'recording');
  }
  session.cancelVoice(); session.changeVoicePicker('polish'); assert.equal(state.voicePicker,'');
  assert.deepEqual(stops,[]); assert.deepEqual(writes,[]);
});

test('voice menus keep standalone languages and block incompatible combinations in either order', async () => {
  const {session,state}=setup();
  const Api={translationConfig:async()=>({catalog:['fr','en','ko','ja'].map(code=>({code,nativeName:code}))})};
  const menu=methods('components/ime/ImeVoicePanel','  private async load()', '  @Prop inlineMode', {session,Api});
  Object.assign(menu,{intent:'translate',active:true,system:false,styleId:'',langId:''});
  await menu.load();assert.deepEqual(menu.options.map(o=>o.id),['fr','en','ko','ja']);
  menu.styleId='formal';await menu.load();assert.deepEqual(menu.options.map(o=>o.id),['en','ko','ja']);
  await session.startVoice(true);state.voiceHolding=false;
  const pick=(kind,id)=>{session.changeVoicePicker(kind);session.chooseTakeOption(kind,{id,name:id});};
  pick('translate','fr');pick('polish','formal');assert.equal(state.voiceLangId,'fr');assert.equal(state.voiceStyleId,'');
  Object.assign(menu,{intent:'polish',langId:'fr',styleId:'',options:[]});await menu.load();assert.match(menu.message,/更换翻译语言/);
  pick('translate','en');pick('polish','formal');pick('translate','fr');assert.equal(state.voiceLangId,'en');
  session.actorProConfig=()=>({translation_cloud:false});pick('translate','ja');assert.equal(state.voiceLangId,'en');
  Object.assign(menu,{intent:'translate',langId:'en',styleId:'formal',inlineMode:true});
  await menu.load();assert.match(menu.message,/开启/);assert.deepEqual(menu.options,[]);
  assert.equal(menu.selectedId(),'en');
  session.clearTakeOption('translate','ja');assert.equal(state.voiceLangId,'en');
  state.voiceHolding=true;session.clearTakeOption('translate','en');assert.equal(state.voiceLangId,'en');
  state.voiceHolding=false;session.clearTakeOption('translate','en');
  assert.equal(state.voiceLangId,'');assert.equal(state.voiceStyleId,'formal');
  assert.equal(state.voicePicker,'');assert.equal(state.voicePhase,'recording');
  session.changeVoicePicker('polish');session.clearTakeOption('translate','formal');assert.equal(state.voiceStyleId,'formal');
  session.cancelVoice();session.clearTakeOption('polish','formal');assert.equal(state.voicePhase,'idle');
});

test('PCM capture drives the held waveform across silence, soft and loud input', async () => {
  let now=1000, read;
  const {session,state}=setup({now:()=>now});
  const client=methods('inputmethod/VoiceClient','  private bindInput(', '  private closeLocal(', {SpeechPcm});
  const frames=[], levels=[];
  const run={buffered:[],pendingBytes:0,firstFrameTimer:-1,systemSpeech:{pcmWriter:()=>frame=>{frames.push(frame.slice());return true;}}};
  client.run=run; client.fromKeyboard=true; client.check=()=>{};
  client.createMic=async()=>({on(event,cb){assert.equal(event,'readData');read=cb;},async start(){}});
  session.voice.start=async(_,level)=>{
    await client.capture(run,value=>{ levels.push(value); level(value); },assert.fail);
    client.bindLocal(run,assert.fail);
  };
  await session.startVoice(true);
  const history=[];
  // Each callback supplies three 20 ms frames together. The first publishes the
  // peak including the previous callback's two remaining frames.
  let previous=0;
  for(const amplitude of [0,64,512,2048,8192,16384,0,0]){
    const samples=Int16Array.from({length:960},(_,i)=>i%2?amplitude:-amplitude);
    now+=60; read(samples.buffer);
    assert.deepEqual(levels.splice(0),Array(3).fill(Math.min(1,amplitude/8192)));
    assert.deepEqual(Buffer.concat(frames.splice(0)),Buffer.from(samples.buffer));
    history.unshift(Math.sqrt(Math.min(1,Math.max(previous,amplitude)/8192)));
    previous=amplitude;
    assert.deepEqual(state.voiceWave.slice(0,history.length),history);
  }
  session.cancelVoice();
  run.cancelled=true; now+=60; read(new Int16Array(320).fill(8192).buffer);
  assert.equal(frames.length,0); assert.deepEqual(state.voiceWave,Array(11).fill(0));
});

test('floating partials update the local caption only, and cannot outlive this take', async () => {
  const {session,state,writes}=setup(); state.keyboardLayout='voice'; const runs=[];
  session.voice.start=async (...args)=>{runs.push(args)};
  await session.startVoice(); assert.equal(runs[0][3],undefined);
  runs[0][7]('云端预览'); assert.equal(state.voicePartial,'云端预览'); assert.equal(state.voiceText,'');
  runs[0][6]('系统预览',false); assert.equal(state.voicePartial,'系统预览');
  session.cancelVoice(); runs[0][7]('迟到'); assert.equal(state.voicePartial,'');
  await session.startVoice(); runs[0][7]('旧会话'); assert.equal(state.voicePartial,'');
  session.modeEpoch++; runs[1][7]('撤权'); assert.equal(state.voicePartial,''); assert.deepEqual(writes,[]);
  session.cancelVoice(); state.keyboardLayout='standard'; await session.startVoice(); assert.equal(runs[2][7],undefined);
});

test('hands-free microphone publishes peaks and drops callbacks after cancel', async () => {
  const {session,state}=setup(); let sample;
  session.voice.start=async (_,cb)=>{sample=cb};
  await session.startVoice(); sample(0.64); assert.equal(state.voiceWave[0],0.8);
  session.cancelVoice(); sample(1); assert.deepEqual(state.voiceWave,Array(11).fill(0));
});

test('wave history advances on identical silent frames and retains short peaks', async () => {
  const clock={now:()=>now};let now=1000, sample;
  const {session,state}=setup(clock);
  session.voice.start=async (_,cb)=>{sample=cb};
  await session.startVoice(true); sample(0);
  now+=20;sample(0.81);now+=20;sample(0);now+=20;sample(0);
  assert.equal(state.voiceWave[0],0.9);
  session.setHoldRect(3,0,0,50,50);session.moveVoiceHold(-90,20,20);session.releaseVoiceHold();
  for(let i=0;i<11;i++){now+=60;sample(0);}
  assert.deepEqual(state.voiceWave,Array(11).fill(0));
  now+=60;sample(1); assert.equal(state.voiceWave[0],1);
  session.cancelVoice();now+=60;sample(1);
  assert.deepEqual(state.voiceWave,Array(11).fill(0));
});

test('natural end stays visible even with inline choices and never promises resumed capture', () => {
  const panel=methods('components/ime/ImeVoicePanel','  private holdTitle()', '  @Builder private latestLine()', {});
  panel.busy=()=>false;
  Object.assign(panel,{holding:true,armed:true,captureEnded:false,phase:'recording'});
  assert.match(panel.holdHint(),/继续录音/);
  panel.captureEnded=true;
  assert.equal(panel.holdAction(),'松手取消'); assert.match(panel.holdHint(),/保留/);
  panel.armed=false;
  assert.doesNotMatch(panel.holdHint(),/继续按住|继续录音/);
  panel.slide='hold'; assert.equal(panel.holdHint(),'收音已结束'); panel.slide='';
  for(const picker of ['', 'polish', 'translate']){
    panel.picker=picker;panel.holding=false;
    assert.match(panel.holdAction(),/收音已结束/);
  }
  panel.captureEnded=false; assert.equal(panel.holdAction(),'结束录音');
});

test('first buffered PCM frame is visible before backend startup completes', async () => {
  const {session,state}=setup(); const gate=Promise.withResolvers(); let sample;
  session.voice.start=async (_,level)=>{sample=level; await gate.promise;};
  const hold=methods('components/ime/ImeVoicePanel','  private holdTitle()', '  @Builder private latestLine()', {});
  const panel=methods('components/ime/ImeVoicePanel','  private active()', '  private close()', {});
  hold.busy=()=>false;
  const task=session.startVoice(true); await flush();
  const update=()=>[hold,panel].forEach(p=>Object.assign(p,{holding:true,phase:state.voicePhase,audioReady:state.voiceAudioReady}));
  update(); assert.equal(hold.holdTitle(),'正在准备麦克风…'); assert.equal(panel.showCaptureIndicator(),false);
  sample(0.25); update(); assert.equal(state.voicePhase,'starting');
  assert.equal(hold.holdTitle(),'正在聆听…'); assert.equal(panel.showCaptureIndicator(),true);
  assert.match(panel.hint(),/松手结束收音/); assert.equal(state.voiceWave[0],0.5);
  panel.armed=true; assert.equal(panel.showCaptureIndicator(),false); assert.match(panel.hint(),/松手取消/);
  gate.resolve(); await task; session.cancelVoice();
});
test('hold waits for audio, accepts silence and ignores stale frames', async () => {
  const {session,state}=setup(); const callbacks=[];
  session.voice.start=async (_,level)=>{callbacks.push(level)};
  const panel=methods('components/ime/ImeVoicePanel','  private holdTitle()', '  @Builder private latestLine()', {});
  panel.busy=()=>false;
  const title=()=>{Object.assign(panel,{phase:state.voicePhase,audioReady:state.voiceAudioReady});return panel.holdTitle();};
  await session.startVoice(true);
  assert.equal(title(),'正在准备麦克风…'); callbacks[0](0); assert.equal(title(),'正在聆听…');
  session.cancelVoice(); await session.startVoice(true); callbacks[0](1);
  assert.equal(title(),'正在准备麦克风…'); assert.equal(state.voiceLevel,0);
  callbacks[1](0.4); assert.equal(state.voiceLevel,0.4);
  assert.equal(title(),'正在聆听…'); session.cancelVoice();
});

test('returning through the first row to translate preserves the second row unless released there', async () => {
  for (const releaseHere of [false, true]) {
    const {session,state,stops} = setup();
    await session.startVoice(true);
    const move = (x,y) => session.moveVoiceHold(y-2402,x,y);
    session.setHoldRect(1,468,1550,320,122); session.setHoldRect(2,812,1550,320,122);
    session.setHoldRect(3,1155,1550,320,122); move(620,1608);
    session.setOptionViewport('polish',40,1672,1520,640);
    session.setOptionRect('polish',0,{id:'light',name:'轻度润色'},572,1678,456,90);
    session.setOptionRect('polish',1,{id:'formal',name:'正式表达'},806,1781,456,90);
    move(700,1720); move(920,1820); move(930,1780); move(940,1740); move(950,1700);
    if (!releaseHere) {
      move(970,1608);
      session.setOptionViewport('translate',40,1672,1520,640);
      session.setOptionRect('translate',0,{id:'en',name:'英语'},104,1678,456,90);
      move(500,1720); move(1310,1608);
    }
    session.releaseVoiceHold();
    assert.equal(state.voiceStyleId,releaseHere?'light':'formal');
    assert.equal(state.voiceLangId,releaseHere?'':'en');
    assert.equal(state.voicePhase,releaseHere?'processing':'recording'); assert.deepEqual(stops,releaseHere?['polish']:[]); session.cancelVoice();
  }
});

test('opening translation after choosing a style waits for a language', async () => {
  const {session,state,stops,writes}=setup(); await session.startVoice(true);
  session.setHoldRect(1,100,0,80,50); session.moveVoiceHold(-200,110,10);
  session.chooseTakeOption('polish',{id:'formal',name:'正式'});
  session.setHoldRect(2,200,0,80,50); session.moveVoiceHold(-200,210,10);
  session.releaseVoiceHold(); await flush();
  assert.equal(state.voicePhase,'recording'); assert.equal(state.voicePicker,'translate');
  assert.deepEqual(stops,[]); assert.deepEqual(writes,[]); session.cancelVoice();
});

test('space style release stops once, inserts only successful output and preserves fallback review', async () => {
  for (const failed of [false, true]) {
    const {session,state,writes,imeStorage} = setup(); const events=[], phases=[];
    const set=imeStorage.setOrCreate; imeStorage.setOrCreate=(k,v)=>{if(k==='voicePhase') phases.push(v);set(k,v)};
    await session.startVoice(true);
    session.voice.endInput=()=>events.push('end');
    session.voice.stop=async(intent,id)=>{events.push([intent,id]);return {...result,choiceFailed:failed}};
    session.setHoldRect(1,100,0,80,50); session.moveVoiceHold(-200,110,10);
    session.setOptionViewport('polish',0,55,300,60);
    session.setOptionRect('polish',0,{id:'formal',name:'正式'},10,60,90,40);
    session.moveVoiceHold(-100,20,70); session.releaseVoiceHold(); session.releaseVoiceHold();
    await flush(); await session.queue;
    assert.deepEqual(events,['end',['polish','formal']]);
    assert.equal(phases.includes('review'),failed);
    assert.deepEqual(writes,failed?[]:[result.polishedText]);
    assert.equal(state.voicePhase,failed?'review':'idle');
  }
});

test('release after style and language ends input and inserts once', async () => {
  const {session,state,stops,writes} = setup();
  await session.startVoice(true);
  for (const [i,k,id] of [[1,'polish','p'],[2,'translate','en']]) {
    session.setHoldRect(i,i*100,0,80,50); session.moveVoiceHold(-200,i*100+5,10);
    session.setOptionViewport(k,0,55,300,30);
    session.setOptionRect(k,0,{id,name:id},10,60,90,40); session.moveVoiceHold(-100,20,70);
    session.setOptionRect(k,1,{id:'hidden',name:'hidden'},10,100,90,40);
    session.moveVoiceHold(-90,20,110);
  }
  session.voice.stop=async (intent,id,cb,lang)=>{stops.push([intent,id,lang]);return result};
  session.releaseVoiceHold(); session.releaseVoiceHold(); await flush(); await session.queue;
  assert.deepEqual(stops,[['polish','p','en']]); assert.deepEqual(writes,[result.polishedText]);
  assert.equal(state.voicePhase,'idle');
});

test('space slide targets retain one recording until explicit finish, cancel or return', async () => {
  for (const [i, action] of ['cancel','polish','translate','hold'].entries()) {
    const {session,state,stops,writes} = setup();
    await session.startVoice(true);
    session.setHoldRect(i, 10, 20, 80, 40);
    session.moveVoiceHold(-100, 30, 40); assert.equal(state.voiceSlide,action);
    session.moveVoiceHold(-100, 90, 40); assert.equal(state.voiceSlide,"");
    session.moveVoiceHold(-110,-1,-1); assert.equal(state.voiceSlide,''); assert.notEqual(state.voiceCancelArmed,true);
    session.moveVoiceHold(-100, 30, 40); session.releaseVoiceHold(); session.releaseVoiceHold();
    assert.equal(state.voicePhase,i ? 'recording' : 'idle'); assert.equal(state.voiceHolding,false);
    assert.equal(state.voicePicker,i===1||i===2 ? action : '');
    assert.deepEqual(stops,[]); assert.deepEqual(writes,[]); session.cancelVoice();
  }
});

test('successive holds, jitter, slide back, repeated Up and confirm: one dispatch per take', async () => {
  const { session, state, writes, stops } = setup();
  for (let i = 0; i < 2; i++) {
    await session.startVoice(true);
    session.moveVoiceHold(-48); session.moveVoiceHold(-36);
    assert.equal(state.voiceCancelArmed, true);
    session.moveVoiceHold(-10);
    session.releaseVoiceHold(); session.releaseVoiceHold();
    await Promise.resolve(); session.confirmVoice(); await flush();
    assert.equal(state.voicePhase, 'idle');
  }
  assert.deepEqual(stops, ['default', 'default']);
  assert.deepEqual(writes, [result.polishedText, result.polishedText]);
});
test('cancel gesture and system Cancel cannot submit', async () => {
  const { session, stops, writes, state } = setup();
  await session.startVoice(true); session.moveVoiceHold(-60); session.releaseVoiceHold();
  await session.startVoice(true); session.cancelVoiceHold(); session.releaseVoiceHold(); await flush();
  assert.equal(state.voicePhase, 'idle'); assert.deepEqual([stops, writes], [[], []]);
});
test('external PCM deadline finishes once, preserves final text and ignores stale timers', () => {
  const timers=[], finishes=[];
  const speech=methods('common/SystemSpeech','  snapshot():','  cancel():',{
    setTimeout(fn,ms){timers.push({fn,ms});return timers.length;},clearTimeout(){},
  });
  assert.equal(speech.audioLimitMs(),20000);
  Object.assign(speech,{externalPcm:true,keyboard:true,phase:'starting',deadline:-1,generation:1,sessionId:'a',
    engine:{finish(id){finishes.push(id)},shutdown(){}},onChange(){}});
  const listener=speech.listener(1,'a'); listener.onStart('a','');
  assert.equal(timers[0].ms,60000);
  listener.onResult('a',{result:'草稿'}); timers[0].fn(); speech.finish();
  assert.deepEqual(finishes,['a']); assert.equal(speech.phase,'finishing'); assert.equal(timers[1].ms,10000);
  listener.onResult('a',{result:'完整文字'}); listener.onComplete('a','');
  assert.equal(speech.takeCompletion(),'完整文字'); assert.equal(speech.takeCompletion(),undefined);
  Object.assign(speech,{generation:3,sessionId:'b',phase:'listening',engine:{finish(id){finishes.push(id)}}});
  timers[0].fn(); timers[1].fn(); assert.deepEqual(finishes,['a']); assert.equal(speech.phase,'listening');
});

test('system PCM writer accepts only live frames for its own session', () => {
  const events = [];
  const speech = methods('common/SystemSpeech', '  snapshot():', '  cancel():', { Store: {put() {}} });
  const engine = { writeAudio(id, frame) { events.push([id,frame.length]); }, cancel() {}, shutdown() {} };
  Object.assign(speech,{engine,generation:1,sessionId:'a',phase:'starting',deadline:-1,onChange() {}});
  assert.equal(speech.pcmWriter(),undefined);
  speech.phase='listening'; assert.equal(speech.pcmWriter(),undefined);
  speech.externalPcm=true; const write = speech.pcmWriter();
  assert.equal(write(new Uint8Array(640)),true); assert.equal(write(new Uint8Array(1280)),true);
  speech.phase='finishing'; assert.equal(write(new Uint8Array(640)),false);
  Object.assign(speech,{generation:2,sessionId:'b',phase:'listening'});
  assert.equal(write(new Uint8Array(640)),false);
  assert.deepEqual(events,[['a',640],['a',1280]]);
  const next=speech.pcmWriter(); assert.equal(next(new Uint8Array(2)),false);
  assert.equal(speech.phase,'error');assert.equal(next(new Uint8Array(640)),false);
  assert.equal(events.length,2);
});

test('keyboard release before engine onStart shuts down and ignores late callbacks', () => {
  const events = [];
  const speech = methods('common/SystemSpeech', '  snapshot():', '  cancel():', {
    Store: { put: (key, value) => events.push([key, value]) },
  });
  const listener = speech.listener(1, 'take');
  Object.assign(speech, { keyboard: true, generation: 1, sessionId: 'take', phase: 'starting',
    ownsMicrophone: true, deadline: -1, text: '', onChange: s => events.push(s.phase),
    engine: { cancel: id => { events.push('cancel'); listener.onStart(id, ''); }, shutdown: () => events.push('shutdown') } });
  speech.finish(); speech.finish(); listener.onStart('take', ''); listener.onComplete('take', '');
  assert.deepEqual(events, ['cancel', 'shutdown', ['systemSpeechBusy', false], 'error']);
  assert.match(speech.error, /尚未就绪/); assert.equal(speech.takeCompletion(), undefined);
});

test('short floating voice keeps 44vp controls and room for a draft', () => {
  const panel = methods('components/ime/ImeVoicePanel', '  private micDiameter()', '  private hint()', {});
  panel.shortSurface = true; assert.equal(panel.micDiameter(), 44);
  panel.shortSurface = false; assert.equal(panel.micDiameter(), 68);
  panel.holdHeight = 224; assert.equal(panel.holdSize(), 36);
  panel.holdHeight = 360; assert.equal(panel.holdSize(), 60);
  panel.holdHeight = 442; assert.equal(panel.holdSize(), 84);
  panel.shortSurface = true; assert.equal(panel.holdCore(), 24);
  panel.compact = true; panel.windowHeight = 100; assert.equal(panel.micDiameter(), 52);
});

test('release while queued skips native clear; release during clear suppresses stale publication and capture', async () => {
  for (const queued of [true, false]) {
    const gate = Promise.withResolvers(); const calls = [];
    const {session,state,stops,writes} = setup(Date, async op => { calls.push(op); await gate.promise; return {}; });
    session.rimeSession = 'test';
    session.publish = () => calls.push('publish');
    session.voice.start = async () => calls.push('start');
    if (queued) session.queue = gate.promise;
    const task = session.startVoice(true); await flush();
    session.releaseVoiceHold(); gate.resolve(); await task;
    assert.deepEqual(calls, queued ? [] : ['clear']);
    assert.equal(state.voicePhase, 'error'); assert.match(state.status, /尚未就绪/);
    assert.deepEqual(stops, []); assert.deepEqual(writes, []);
  }
});
test('publishing an empty native draft keeps the microphone preparation hint until start resolves', async () => {
  const gate = Promise.withResolvers(); const calls = [];
  const {session,state} = setup(Date, async op => { calls.push(op); return {input:''}; });
  session.rimeSession = 'native:test';
  session.publish = () => { state.status = 'OpenLess 原生拼音'; };
  session.voice.start = async () => { calls.push('start'); await gate.promise; };
  const task = session.startVoice(true); await flush();
  assert.deepEqual(calls, ['clear','start']);
  assert.equal(state.voicePhase, 'starting'); assert.equal(state.status, '正在准备麦克风');
  gate.resolve(); await task;
  assert.equal(state.voicePhase, 'recording'); assert.match(state.status, /正在录音/);
});
test('release during startup stops once; before startup gives visible feedback', async () => {
  const { session, state, stops } = setup();
  const early = session.startVoice(true); session.releaseVoiceHold(); await early;
  assert.equal(state.voicePhase, 'error'); assert.equal(stops.length, 0);
  session.cancelVoice();
  const pending = Promise.withResolvers(); session.voice.start = () => pending.promise;
  let frozen=0; session.voice.endInput=()=>{frozen++;};
  const starting = session.startVoice(true); await flush(); session.releaseVoiceHold(); session.releaseVoiceHold();
  assert.equal(frozen,1); assert.deepEqual(stops,[]);
  const panel = methods('components/ime/ImeVoicePanel', '  private active()', '  private copyOnly()', {});
  Object.assign(panel, { phase: state.voicePhase, fromHold: state.voiceFromHold, holding: state.voiceHolding });
  assert.equal(panel.holding, false); assert.equal(panel.showHoldSurface(), true);
  panel.fromHold = false; assert.equal(panel.showHoldSurface(), false);
  panel.fromHold = true; panel.compact = true; assert.equal(panel.showHoldSurface(), false);
  panel.compact = false; panel.panel = '语音'; assert.equal(panel.showHoldSurface(), false);
  pending.resolve(); await starting; await flush(); assert.deepEqual(stops, ['default']);
});
test('permission denied and empty ASR remain visible; never write', async () => {
  const { session, state, writes } = setup();
  session.requireFullAccess = () => false; await session.startVoice(true);
  assert.equal(state.voicePhase, 'error'); assert.match(state.status, /权限/);
  session.cancelVoice(); session.requireFullAccess = () => true;
  session.voice.stop = async () => ({ polishedText: '', rawText: '  ' });
  await session.startVoice(true); session.releaseVoiceHold(); await flush();
  assert.equal(state.voicePhase, 'error'); assert.match(state.status, /未识别/); assert.deepEqual(writes, []);
});
test('enter writes raw spelling once before ack, never the first candidate or a stale target', async () => {
  const calls = [], writes = [];
  const session = methods('inputmethod/InputSession', '  enter(): void {', '  retryCommit(): void {', {
    imeStorage: { get: () => 'ni hao' }, inputMethodEngine: { ENTER_KEY_TYPE_UNSPECIFIED: 0 },
    rimeRequest: async (op, id, arg) => {
      calls.push([op, arg]);
      return { commit: op === 'external' ? arg.split('@')[1] : '' };
    }
  });
  Object.assign(session, { action: 0, encoding: 'nihao', rimeSession: 'native:1', compositionDigits: '2',
    client: {}, playKeySound() {}, perform(kind, op) { this.run = op; }, preeditActionRevision: () => 7,
    publish() {}, writeText: async (_, text) => { writes.push(text); return true; } });
  session.enter();
  assert.equal(await session.run(session.client), true);
  assert.deepEqual(calls, [['external', '7@nihao2'], ['ack', undefined]]);
  assert.deepEqual(writes, ['nihao2']);
  session.enter();
  const pending = session.run(session.client);
  session.client = {};
  assert.equal(await pending, false);
  assert.equal(calls.length, 3);
  session.encoding = '';
  session.enter();
  assert.equal(await session.run(session.client), true);
  assert.deepEqual(writes, ['nihao2', '\n']);
  let raw = 0;
  session.live = { canHandoff: () => false, hasDraft: () => true, commitRawForLanguageSwitch: async () => { raw++; } };
  session.enter();
  assert.equal(raw, 1);
});

test('successful speech processing writes once without a confirm tap', async () => {
  for(const intent of ['default','polish','translate']) {
    const {session,state,writes}=setup();await session.startVoice();await session.stopVoice(intent);await session.queue;
    assert.equal(state.voicePhase,'idle');assert.deepEqual(writes,[result.polishedText]);
    session.confirmVoice();await session.queue;assert.equal(writes.length,1);
  }
});
test('explicit translation auto-inserts; uncertain dispatch never retries', async () => {
  const { session, state, writes } = setup();
  session.client.insertText = async t => { writes.push(t); throw Error('unknown'); };
  await session.startVoice(); await session.stopVoice('translate');
  session.confirmVoice(); session.confirmVoice(); await flush();
  assert.equal(state.voicePhase, 'outcome_unknown'); assert.deepEqual(writes, [result.polishedText]);
});
test('system deadline offers raw text for review, never auto-inserts late output', async () => {
  const { session, state, writes } = setup();
  const late = Promise.withResolvers(); let expire, cleared = false;
  const client = methods('inputmethod/VoiceClient', '  private async completeSystem(', '  private async release(', {
    nativeHost: { invokeAsync: () => late.promise },
    setTimeout(fn, ms) { assert.equal(ms, 15000); expire = fn; return 9; },
    clearTimeout(id) { cleared = id === 9; },
  });
  client.check = () => {}; session.voice.stop = () => client.completeSystem({}, '超时原文');
  await session.startVoice(true); session.releaseVoiceHold(); expire(); await flush();
  assert.ok(cleared); assert.equal(state.voicePhase, 'review'); assert.match(state.status, /超时/);
  late.resolve(JSON.stringify({ ok: true, value: result })); await flush();
  assert.equal(state.voiceText, '超时原文'); assert.deepEqual(writes, []);
  session.confirmVoice(); session.confirmVoice(); await session.queue; assert.deepEqual(writes, ['超时原文']);
});

test('oversized system takes stay intact for copy without invoking post-processing', async () => {
  const calls=[];
  const nativeHost={invokeAsync:async op=>{calls.push(op);return JSON.stringify({ok:true,value:result})}};
  const c=methods('inputmethod/VoiceClient','  private closePreview(', '  async cancel(', {nativeHost});
  c.check=()=>{};
  const exact='中'.repeat(21844)+'😀'; assert.equal(Buffer.byteLength(exact),65536);
  for(const [raw,intent,id] of [[exact+'a','default',''],['😀'.repeat(16385),'default',''],['字'.repeat(16385),'polish','formal'],['字'.repeat(16385),'translate','en']]){
    const {session,state,writes}=setup();await session.startVoice();
    c.run={systemSpeech:{finish(){},dispose(){}},systemResult:Promise.resolve(raw)};
    session.voice.stop=()=>c.stop(intent,id,async()=>{calls.push('translate');return 'bad'});
    await session.stopVoice(intent,id);session.confirmVoice();await session.queue;
    assert.equal(state.voicePhase,'preview_only');assert.equal(state.voiceText,raw);assert.match(state.status,/过长/);
    assert.deepEqual(writes,[]);assert.deepEqual(calls,[]);
  }
  await c.completeSystem({},exact);assert.deepEqual(calls,['complete_external_transcription']);
  const ok=await c.selectedSystem({},'字'.repeat(16384),'translate','en',async()=>'valid');assert.equal(ok.polishedText,'valid');
});

test('system choices stay per take and never run the default pipeline', async () => {
  const calls = [];
  const nativeHost = { invokeAsync: async (name, args) => { calls.push([name, JSON.parse(args)]); return JSON.stringify({ok:true,value:'styled'}); } };
  const c = methods('inputmethod/VoiceClient','  private closePreview(', '  async cancel(', {nativeHost});
  c.check = () => {};
  const start = () => { c.run = {systemSpeech:{finish(){},dispose(){}},systemResult:Promise.resolve('sample')}; };
  start(); assert.equal((await c.stop('polish','one')).polishedText,'styled');
  start(); assert.equal((await c.stop('translate','ja',async (s,t)=>s+t)).polishedText,'sampleja');
  start(); assert.equal((await c.stop('translate','ko',async ()=>'' )).choiceFailed,true);
  assert.deepEqual(calls,[['repolish',{rawText:'sample',stylePackId:'one'}]]);
});

test('system route retains Core result; ordinary streaming requests non-raw Core polish', async () => {
  const calls = [];
  const nativeHost = { invokeAsync: async (op, json) => {
    calls.push([op, JSON.parse(json)]); return JSON.stringify({ ok: true, value: result });
  } };
  const client = methods('inputmethod/VoiceClient', '  private closePreview(', '  async cancel(', { nativeHost });
  client.check = () => {}; client.dispose = async () => {};
  client.run = { systemSpeech: { finish() {}, dispose() {} }, systemResult: Promise.resolve(result.rawText) };
  assert.deepEqual(await client.stop('default'), result); assert.deepEqual(calls.splice(0), [['complete_external_transcription', { text: result.rawText }]]);
  client.run = { session: 'fake', speech: { close() {} } };
  assert.deepEqual(await client.stop('default'), result);
  assert.deepEqual(calls, [['stop_dictation', { session: 'fake', streaming: true, translate: false }]]);
});

test('hands-free preview reserves the same space before and after speech', () => {
  const panel = methods('components/ime/ImeVoicePanel', '  private active()', '  private close()', {});
  Object.assign(panel, { phase:'recording', compact:false, shortSurface:false, holding:false });
  for (const text of ['', '短句', '长句'.repeat(300)]) {
    panel.transcript = text; assert.equal(panel.reservePreview(), true);
  }
  for (const flag of ['compact','shortSurface','holding']) {
    panel[flag] = true; assert.equal(panel.reservePreview(), false); panel[flag] = false;
  }
  panel.phase='review'; assert.equal(panel.reservePreview(),false);
});

test('compact voice gives cancellation priority and distinguishes timeout raw text', () => {
  const panel = methods('components/ime/ImeVoicePanel', '  private active()', '  private close()', {});
  Object.assign(panel, { compact: true, holding: true, phase: 'recording', captureEnded: true, armed: true });
  assert.match(panel.hint(), /^松手取消/); assert.equal(panel.action(), '松手取消输入');
  assert.equal(panel.showCaptureIndicator(), false); panel.armed = false;
  assert.match(panel.hint(), /松手识别/); assert.equal(panel.action(), '松手识别');
  assert.equal(panel.showCaptureIndicator(), false); panel.captureEnded = false;
  assert.equal(panel.showCaptureIndicator(), true); panel.armed = true;
  assert.equal(panel.showCaptureIndicator(), false); panel.armed = false;
  panel.phase = 'review'; panel.status = '处理超时，请确认原文'; assert.equal(panel.action(), '原文上屏');
  for (const compact of [true,false]) {
    panel.compact=compact;panel.status='处理失败，请确认原文';assert.equal(panel.action(),'原文上屏');
  }
  panel.status = '请确认后上屏'; assert.equal(panel.action(), '上屏');
});
const TouchType = { Down: 0, Move: 1, Up: 2, Cancel: 3 };
function event(type, y = 100, id = 1) {
  const changedTouches = [{ id, windowY: y, windowX: 50 }];
  return { type, changedTouches, touches: type === TouchType.Up ? [] : changedTouches, stopPropagation() {} };
}
test('mic escape before hold disarms both delayed start and click; jitter still taps', () => {
  let timer, starts = 0;
  const session = { beginVoiceHold: () => ++starts, startVoice: () => ++starts, ownsVoiceHold: () => false };
  const mic = methods('components/ime/ImeVoicePanel', '  private tap()', '  aboutToDisappear()', {
    session, TouchType, setTimeout(fn) { timer = fn; return 1; }, clearTimeout() {},
  });
  Object.assign(mic, { phase: 'idle', pointer: -1, pressEpoch: 0, copyOnly: () => false });
  for (const [type, x, y] of [[TouchType.Move, 50, 81], [TouchType.Move, 69, 100], [TouchType.Up, 50, 120]]) {
    mic.touch(event(TouchType.Down)); const stale = timer;
    const escape = event(type, y); escape.changedTouches[0].windowX = x; mic.touch(escape);
    stale(); if (type === TouchType.Move) mic.touch(event(TouchType.Up)); mic.tap();
    assert.equal(starts, 0);
  }
  mic.touch(event(TouchType.Down)); mic.touch(event(TouchType.Move, 96)); mic.touch(event(TouchType.Up, 98));
  mic.tap(); timer(); assert.equal(starts, 1);
});
for (const mic of [false, true]) {
  test(`${mic ? 'mic' : 'space'} owns its pointer across repeated holds, Cancel and fast upward release`, async () => {
    const { session, imeStorage, state, writes, stops } = setup();
    session.bindingVersion = () => 1;
    let timer;
    const env = { session, imeStorage, TouchType, activeHoldCancels: new Set(), setTimeout(fn) { timer = fn; return 1; }, clearTimeout() { timer = null; } };
    const control = mic ? methods('components/ime/ImeVoicePanel', '  private tap()', '  aboutToDisappear()', env) :
      methods('components/ime/ImeKey', '  private holdEpoch:', '  @Builder face()', env);
    Object.assign(control, { keyWidth: 150, holdHeight: 48, pressEpoch: 0, hold: 'voice', pointer: -1, deleteSteps: -1, modeGuardUntil: 0, phase: 'idle' });
    for (const end of ['ok', 'ok', 'cancel', 'swipe']) {
      control.touch(event(TouchType.Down)); timer(); await flush();
      if (!mic) session.setHoldRect(0,20,30,60,41);
      control.touch({ ...event(TouchType.Up, 100, 2), touches: [{ id: 1, windowY: 100, windowX: 50 }] });
      assert.equal(state.voicePhase, 'recording');
      control.touch(event(end === 'cancel' ? TouchType.Cancel : TouchType.Up, end === 'swipe' ? 40 : 100));
      if (mic) control.tap();
      await flush(); assert.equal(state.voicePhase, 'idle');
    }
    assert.deepEqual(writes, [result.polishedText, result.polishedText]);
    control.touch(event(TouchType.Down)); timer(); await flush();
    if (!mic) session.setHoldRect(0,20,30,60,41);
    for (const [y, armed] of [[56, true], [65, true], [70, true], [71, false], [58, !mic], [99, false]]) {
      control.touch(event(TouchType.Move, y)); assert.equal(state.voiceCancelArmed, armed);
    }
    control.touch(event(TouchType.Up)); if (mic) control.tap(); await flush();
    assert.equal(writes.length, 3);
    for (const changedTouches of [[], [{ id: 9, windowY: 100, windowX: 50 }], [{ id: 1, windowY: NaN, windowX: 50 }]]) {
      control.touch(event(TouchType.Down)); timer(); await flush();
      assert.equal(state.voicePhase, 'recording');
      control.touch({ ...event(TouchType.Up), changedTouches }); if (mic) control.tap(); await flush();
      assert.equal(state.voicePhase, 'idle'); assert.equal(writes.length, 3);
    }
    let preview;
    session.voice.start = async (...args) => { preview = args[6]; };
    for (const restore of [false, true]) {
      const before = stops.length;
      control.touch(event(TouchType.Down)); timer(); await flush();
      if (!mic) session.setHoldRect(0,20,30,60,41);
      control.touch(event(TouchType.Move, 50));
      preview('测试', true);
      assert.equal(state.voiceCaptureEnded, true);
      assert.equal(state.voiceCancelArmed, true);
      control.touch(event(TouchType.Move, restore ? 71 : 70));
      assert.equal(state.voiceCancelArmed, !restore);
      assert.equal(state.voiceCaptureEnded, true);
      assert.equal(stops.length, before);
      assert.equal(writes.length, 3);
      control.touch(event(TouchType.Up, restore ? 71 : 70));
      if (mic) control.tap();
      await flush();
      preview('迟到回调', true);
      assert.equal(state.voiceCaptureEnded, false);
      assert.equal(state.voicePhase, 'idle');
      assert.equal(stops.length, before + Number(restore));
      assert.equal(writes.length, 3 + Number(restore));
    }
  });
}

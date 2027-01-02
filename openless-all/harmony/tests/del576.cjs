'use strict';
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { stripTypeScriptTypes } = require('node:module');
const { runInNewContext } = require('node:vm');
const source = require('node:fs').readFileSync(__dirname+'/../entry/src/main/ets/inputmethod/InputSession.ets','utf8');
function section(from,to) {
  const start=source.indexOf(from), end=source.indexOf(to,start);
  assert.ok(start>=0 && end>start); return source.slice(start,end);
}
const script = stripTypeScriptTypes(['class Editor {',
  section('  private computerEpoch:', '  private cardInput:'),
  section('  private deletePress:', '  private reserveEdit('),
  section('  backspace(repeat:', '  private resetCandidates('),
  '} new Editor()'].join('\n'));
function setup() {
  const io={sent:0, checks:0};
  const imeStorage = new Map([['editorVerified',true],['password',false]]);imeStorage.setOrCreate=imeStorage.set;
  const editor=runInNewContext(script,{imeStorage,
    computerConnected:async()=>{io.checks++;return io.connect?.promise??true;},
    sendComputerBackspace:async()=>{io.sent++;return io.ack?.promise;},
    rimeRequest:async()=>({session:1,input:'',commit:''})});
  Object.assign(editor,{client:{},context:{},computerTarget:'pc',computerRealtime:true,generation:2,
    clearNextWords(){},beginClearScope:()=>0,fullAccess:()=>true,privacyRestricted:()=>false});
  return {io,editor,repeat:()=>editor.backspace(true),flush:()=>editor.computerQueue};
}
const tick = () => new Promise(resolve=>setImmediate(resolve));
test('realtime repeats require a press; one action per ACK, no burst after release',async()=>{
  const {io,editor,repeat,flush}=setup();repeat();await flush();assert.equal(io.sent,0);
  editor.beginDeletePress();io.ack=Promise.withResolvers();repeat();await tick();
  for(let i=0;i<40;i++)repeat();assert.equal(io.sent,1);assert.equal(editor.computerPending,1);
  io.ack.resolve();await flush();assert.equal(io.sent,1);
  io.ack=Promise.withResolvers();repeat();await tick();assert.equal(io.sent,2);
  editor.endDeletePress();io.ack.resolve();await flush();repeat();await flush();
  assert.equal(io.sent,2);assert.equal(editor.computerUnconfirmed,false);assert.equal(editor.computerPending,0);
  editor.backspace();await flush();assert.equal(io.sent,3);
});
test('release drops unstarted and connection-pending ticks even across re-press',async()=>{
  const {io,editor,repeat,flush}=setup();editor.beginDeletePress();repeat();editor.endDeletePress();await flush();
  assert.equal(io.checks,0);editor.beginDeletePress();io.connect=Promise.withResolvers();repeat();await tick();
  assert.equal(io.checks,1);editor.endDeletePress();editor.beginDeletePress();io.connect.resolve(true);await flush();
  assert.equal(io.sent,0);repeat();await flush();assert.equal(io.sent,1);
});
test('draining composition never crosses into remote or draft deletion',async()=>{
  for(const realtime of [true,false]) {
    const {io,editor,repeat,flush}=setup();editor.computerRealtime=realtime;
    if(!realtime)editor.computerDraft='abc';editor.computerState={input:'n',session:1};
    editor.beginDeletePress();repeat();await flush();assert.equal(editor.computerState.input,'');
    repeat();await flush();assert.equal(io.sent,0);assert.equal(editor.computerDraft,realtime?'':'abc');
    editor.endDeletePress();editor.beginDeletePress();repeat();await flush();assert.equal(io.sent,realtime?1:0);
    assert.equal(editor.computerDraft,realtime?'':'ab');
  }
});
test('mode, binding, voice, composition or computer changes invalidate the old press',async()=>{
  for(const change of [{generation:5},{computerEpoch:9},{computerPaused:true},{computerVoicePhase:'recording'},
      {computerUnconfirmed:true},{computerState:{input:'n'}},{computerRealtime:false}]) {
    const {io,editor,repeat,flush}=setup();editor.beginDeletePress();Object.assign(editor,change);repeat();await flush();
    assert.equal(io.sent,0);assert.equal(io.checks,0);
  }
});
test('a refusal stops this press only; a missing ACK pauses the session',async()=>{
  for(const message of ['lost','computer_rejected']) {
    const {io,editor,repeat,flush}=setup();editor.beginDeletePress();io.ack=Promise.withResolvers();repeat();await tick();
    io.ack.reject(Error(message));await flush();repeat();await flush();
    assert.equal(io.sent,1);assert.equal(editor.computerPaused,message==='lost');assert.equal(editor.computerUnconfirmed,message==='lost');
    io.ack=undefined;editor.beginDeletePress();repeat();await flush();assert.equal(io.sent,message==='lost'?1:2);
  }
});
test('a late refusal cannot retire a newer delete press',async()=>{
  const {io,editor,repeat,flush}=setup();editor.beginDeletePress();io.ack=Promise.withResolvers();repeat();await tick();
  editor.endDeletePress();const next=editor.beginDeletePress();
  io.ack.reject(Error('computer_rejected'));await flush();assert.ok(editor.ownsDeletePress(next));
  io.ack=undefined;repeat();await flush();assert.equal(io.sent,2);
});

test('late ACK, refusal or lost receipt cannot change a replacement computer session', async()=>{
  for (const result of ['applied','computer_rejected','lost']) {
    const {io,editor,repeat,flush}=setup();
    editor.beginDeletePress();io.ack=Promise.withResolvers();repeat();await tick();
    assert.equal(io.sent,1);assert.equal(editor.computerUnconfirmed,true);
    const oldQueue=flush();
    // Simulate a freshly bound target with its own pending send and draft.
    Object.assign(editor,{computerEpoch:editor.computerEpoch+1,computerTarget:'replacement',
      computerDraft:'new draft',computerPending:1,computerUnconfirmed:true,computerPaused:false});
    if(result==='applied')io.ack.resolve();else io.ack.reject(Error(result));
    await oldQueue;
    assert.equal(editor.computerDraft,'new draft');assert.equal(editor.computerUnconfirmed,true);
    assert.equal(editor.computerPaused,false);assert.equal(editor.computerPending,1);
    assert.equal(io.sent,1);
  }
});

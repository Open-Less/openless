const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { ImeBackendExecutor, ImeBackendSignals } = require(process.argv[2]);
const { ImeBackendAsrRelay } = require(path.join(path.dirname(process.argv[2]), 'ImeBackendAsrRelay.js'));
const { ImeInputSessionAdapter } = require(path.join(path.dirname(process.argv[2]), 'ImeInputSessionAdapter.js'));
const fixturePath = path.resolve(__dirname, '../../../scripts/fixtures/ime-backend-parity.tsv');
const scope = {session:'1',generation:'1',revision:'1'};
const state = () => ({editor:'10',documentRevision:'1',start:1,end:4,field:'normal',composing:false,verified:true});
const write = () => ({scope:{...scope},token:{session:'1',transaction:'1',attempt:'1'},expected:state(),text:'你好',consumeEnd:5});
function fake() {
  return {
    actual:state(), fault:'normal', text:'甲旧内容乙', commits:0, begins:0, ends:0, forbidden:0,
    expired:false, recovery:false, beforeCommit:undefined,
    onEditorThread() { return this.fault!=='wrong_thread'; },
    async inspect() { if(this.fault==='read_exception') throw Error('read'); return {...this.actual}; },
    async beginBatchEdit() {
      this.begins++;
      if(this.fault==='throw_before') throw Error('begin');
      if(this.fault==='focus_during_begin') this.actual.editor='20';
      return this.fault!=='batch_fail';
    },
    async commitText(expected,text,stillAuthorized) {
      if(this.beforeCommit) await this.beforeCommit();
      if(this.fault==='native_focus_during_commit') this.actual.editor='20';
      if(!stillAuthorized() || JSON.stringify(expected)!==JSON.stringify(this.actual)) return 'not_applied';
      if(this.fault==='not_applied') return 'not_applied';
      this.commits++;
      const value=this.fault==='partial'?Array.from(text).slice(0,1).join(''):text;
      const old=Array.from(this.text);
      this.text=old.slice(0,expected.start).join('')+value+old.slice(expected.end).join('');
      const caret=expected.start+Array.from(value).length;
      this.actual={...this.actual,documentRevision:'2',start:caret,end:caret};
      if(this.fault==='throw_after') throw Error('already changed');
      if(this.fault==='timeout_after') this.expired=true;
      return this.fault==='partial'?'outcome_unknown':'applied';
    },
    async undoCommit(expected,start,end,text,expectedInserted,stillAuthorized) {
      if(this.beforeCommit) await this.beforeCommit();
      if(!stillAuthorized() || JSON.stringify(expected)!==JSON.stringify(this.actual)) return 'not_applied';
      const old=Array.from(this.text);
      if(old.slice(start,end).join('')!==expectedInserted) return 'not_applied';
      this.commits++; const replacement=this.fault==='partial'?Array.from(text).slice(0,1).join(''):text;
      this.text=old.slice(0,start).join('')+replacement+old.slice(end).join('');
      const caret=start+Array.from(replacement).length;
      this.actual={...this.actual,documentRevision:'3',start:caret,end:caret};
      return this.fault==='partial'?'outcome_unknown':'applied';
    },
    async endBatchEdit() { this.ends++; if(this.fault==='end_exception') throw Error('end'); return this.fault!=='end_fail'; },
    async setComposingText() { this.forbidden++; return false; },
    async deleteSurroundingText() { this.forbidden++; return false; },
    async recoveryReady() { return this.recovery; }
  };
}
function deferred() { let resolve; const promise=new Promise(r=>resolve=r); return {promise,resolve}; }
(async()=>{
  const fixtures=fs.readFileSync(fixturePath,'utf8').trim().split('\n').map(line=>line.split('\t'));
  assert.equal(fixtures.length,20);
  for(const [fault,expected] of fixtures) {
    const port=fake(); port.fault=fault;
    const executor=new ImeBackendExecutor(port,true); executor.bindScope(scope);
    const w=write();
    switch(fault) {
      case 'local_composition': w.text='你'; w.consumeEnd=2; break;
      case 'system_composition': port.actual.composing=true; break;
      case 'unverified': port.actual.verified=false; break;
      case 'focus_before': port.actual.editor='20'; break;
      case 'privacy_changed': port.actual.field='password'; break;
      case 'scope_during_commit': port.beforeCommit=async()=>executor.bindScope({...scope,generation:'2'}); break;
      case 'timeout_before': port.expired=true; break;
    }
    const result=await executor.execute(w,()=>port.expired);
    assert.equal(result,expected,fault);
    assert.equal(port.forbidden,0,`no fake rollback: ${fault}`);
    assert.ok(port.commits<=1); assert.equal(port.begins,port.ends);
    if(fault==='normal') assert.equal(port.text,'甲你好乙');
    if(fault==='local_composition') assert.equal(port.text,'甲你乙');
    if(result==='outcome_unknown') {
      assert.equal(await executor.execute({...w,token:{...w.token,transaction:'2'}}),'busy');
      assert.equal(await executor.reconcile(w.token),false); port.recovery=true;
      assert.equal(await executor.reconcile(w.token),true);
    }
    assert.equal(await executor.execute(w),'duplicate');
  }
  const port=fake(), w=write();
  assert.equal(await new ImeBackendExecutor(port).execute(w),'disabled');
  const executor=new ImeBackendExecutor(port,true); executor.bindScope(scope);
  assert.equal(await executor.execute({...w,text:''}),'invalid_grant');
  const entered=deferred(), release=deferred();
  port.beforeCommit=async()=>{entered.resolve(); await release.promise;};
  const first=executor.execute(w); await entered.promise;
  assert.equal(await executor.execute(w),'busy');
  release.resolve(); assert.equal(await first,'applied'); assert.equal(port.commits,1);

  for(const replaced of ['旧内容','']) {
    const port=fake(), normal=write();
    if(!replaced) { normal.expected.end=1; port.actual.end=1; port.text='甲乙'; }
    const exec=new ImeBackendExecutor(port,true); exec.bindScope(scope);
    assert.equal(await exec.execute(normal),'applied');
    const next={...scope,revision:'2'}; exec.bindScope(next);
    const undo={scope:next,token:{session:'1',transaction:'2',attempt:'1'},expected:{...port.actual},text:replaced,consumeEnd:0,kind:'undo',replaceStart:1,replaceEnd:3,expectedInserted:'你好'};
    assert.equal(await exec.execute(undo),'applied');
    assert.equal(port.text,replaced?'甲旧内容乙':'甲乙'); assert.equal(port.commits,2); assert.equal(port.forbidden,0);
  }

  for(const receipt of [false,true]) for(const confirmed of [false,true]) {
    let calls=0;
    const api={
      onEditorThread:()=>true, snapshot:async()=>state(), beginBatchEdit:async()=>true, endBatchEdit:async()=>true,
      setComposingText:async()=>assert.fail('not authorized'), deleteSurroundingText:async()=>assert.fail('not authorized'),
      async commitGuarded(expected,text,stillAuthorized) {
        if(JSON.stringify(expected)!==JSON.stringify(state()) || !stillAuthorized()) return 'blocked';
        calls++; return receipt?'returned_true':'returned_false';
      },
      confirmedApplied:async()=>confirmed, recoveryReady:async()=>false
    };
    const adapter=new ImeInputSessionAdapter(api);
    assert.equal(await adapter.commitText(state(),'你',()=>false),'not_applied'); assert.equal(calls,0);
    const native=new ImeBackendExecutor(adapter,true); native.bindScope(scope);
    assert.equal(await native.execute(write()),receipt&&confirmed?'applied':'outcome_unknown'); assert.equal(calls,1);
  }

  const signals=new ImeBackendSignals(true);
  const opts={learning:true,rerank:true,rejection:true,cloudConsent:true,localSpeech:true,sensitiveLocal:false};
  const operations=['learning','stats','rejection','rerank','cloud_asr','local_asr'];
  for(const field of ['password','unknown']) {
    signals.bind(scope,field,opts); for(const op of operations) assert.equal(signals.authorize(scope,op),false);
  }
  signals.bind(scope,'normal',opts); for(const op of operations) assert.equal(signals.authorize(scope,op),true);
  assert.equal(signals.authorize({...scope,revision:'2'},'stats'),false);
  signals.bind(scope,'normal',{...opts,learning:false});
  assert.equal(signals.authorize(scope,'stats'),false); assert.equal(signals.authorize(scope,'rejection'),false);
  signals.bind(scope,'normal',opts,true); assert.equal(signals.authorize(scope,'cloud_asr'),false);
  signals.bind(scope,'password',{...opts,sensitiveLocal:true});
  assert.equal(signals.authorize(scope,'local_asr'),true); assert.equal(signals.authorize(scope,'cloud_asr'),false);

  const advanced=['spatial','glide','prediction','undo_commit','calibration','calibration_stats'];
  signals.bind(scope,'normal',{...opts,advanced:true});
  for(const op of advanced) assert.equal(signals.authorize(scope,op),true);
  signals.bind(scope,'normal',{...opts,advanced:true,learning:false});
  assert.equal(signals.authorize(scope,'calibration'),false); assert.equal(signals.authorize(scope,'prediction'),true);
  for(const field of ['password','unknown']) {
    signals.bind(scope,field,{...opts,advanced:true}); for(const op of advanced) assert.equal(signals.authorize(scope,op),false);
  }

  let callback,guard,results=0,cancels=0;
  const audioPort={
    enqueue(ticket,pcm,stillAuthorized,complete) { assert.deepEqual(Array.from(pcm),[1,2,3,4,5,6]); callback=complete; guard=stillAuthorized; },
    result() {results++;}, cancel() {cancels++;}
  };
  signals.bind(scope,'normal',opts);
  const relay=new ImeBackendAsrRelay(signals,audioPort);
  const ticket={scope,recording:'1',attempt:'1',backend:'cloud',sampleRate:16000};
  const pcm=Int16Array.from([1,2,3,4,5,6]);
  assert.equal(relay.dispatch(ticket,pcm),true); assert.equal(guard(),true);
  callback(null); callback('duplicate'); assert.equal(results,1);
  assert.equal(relay.dispatch(ticket,pcm),false);
  const local={...ticket,attempt:'2',backend:'local'};
  assert.equal(relay.dispatch(local,pcm),true);
  signals.bind({...scope,revision:'2'},'normal',opts);
  assert.equal(guard(),false); callback('stale'); assert.equal(results,1); assert.equal(cancels,1);
  signals.bind(scope,'password',opts);
  assert.equal(relay.dispatch({...ticket,recording:'2'},pcm),false);
  console.log(`IME backend parity: PASS (${fixtures.length} shared faults + concurrency/privacy/full-audio callback contracts)`);
})().catch(error=>{console.error(error);process.exitCode=1;});

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';
import { frontendPolicy as policy } from './harmony-frontend-fixture.mjs';
const root = new URL('../../harmony/entry/src/main/ets/', import.meta.url);
const session = readFileSync(new URL('inputmethod/InputSession.ets', root), 'utf8');
function members(source, names) {
  const ast = ts.createSourceFile('probe.ts', source, ts.ScriptTarget.Latest, true);
  const cls = ast.statements.find(n => ts.isClassDeclaration(n) && n.name?.text === 'InputSession');
  return cls.members.filter(n => names.includes(n.name?.getText(ast))).map(n => n.getText(ast)).join('\n');
}
function probe(names, extra = '') {
  const state = new Map(); const writes = []; const exports = {};
  const code = `export class Probe {
    queue=Promise.resolve();pendingEdits=0;repeatPending=false;deleteHeld=false;deletePress=0;
    generation=1;queueEpoch=1;client={};liveQuarantined=false;rimeSession='';encoding='';clipboardPreviewLease=0;
    playKeySound(){} grantValid(g){return g.generation===this.generation;}
    restrictedGrant(){return {generation:this.generation};}requireFullAccess(){return true;}
    deleteText(){writes.push('delete');return Promise.resolve(true);}
    clipboardLoaded=true; cloudSettings={};
    insertRestrictedClipboard(t){writes.push(t);}saveClipboard(){writes.push('saved');}
    ${members(session,['canMutateClipboard'])}
    ${extra}
    ${members(session,names)}
  }`;
  vm.runInNewContext(ts.transpileModule(code,{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}}).outputText,
    {exports,...policy,Promise,console,writes,imeStorage:{get:k=>state.get(k),setOrCreate:(k,v)=>state.set(k,v)}});
  return {p:new exports.Probe(),writes,state};
}
test('base edit FIFO accepts at most 32, reports rejection, and recovers capacity',async()=>{
  const {p,state}=probe(['reserveEdit','perform']);let unblock;let count=0;
  const gate=new Promise(r=>unblock=r);
  for(let i=0;i<100;i++)p.perform('input',async()=>{await gate;count++;return true;});
  assert.equal(p.pendingEdits,32);assert.match(state.get('status'),/已满.*未接收/);
  unblock();await p.queue;assert.equal(count,32);assert.equal(p.pendingEdits,0);
  p.perform('input',async()=>{count++;return true;});await p.queue;assert.equal(count,33);
});
test('repeat deletion is capacity one and queued press leases expire on release or new DOWN',async()=>{
  for(const release of [true,false]){
    const {p,writes}=probe(['reserveEdit','beginDeletePress','endDeletePress','ownsDeletePress','backspace','rimeOperation']);
    let unblock;p.queue=new Promise(r=>unblock=r);p.beginDeletePress();
    for(let i=0;i<100;i++)p.backspace(true);
    assert.equal(p.pendingEdits,1);
    if(release)p.endDeletePress();else p.beginDeletePress();
    unblock();await p.queue;assert.deepEqual(writes,[]);assert.equal(p.repeatPending,false);
    p.beginDeletePress();p.backspace(true);await p.queue;assert.deepEqual(writes,['delete']);
  }
});
test('history preview is full, cancellable, single-use and editor-bound, including same-ID replacement',()=>{
  const names=['pasteClipboardItem','cancelClipboardPreview','confirmClipboardPreview'];
  for(const action of ['cancel','switch','replace','password','unverified','busy','confirm']){
    const {p,writes,state}=probe(names,"text='首行\\n'+ '长'.repeat(200);clipboard={get:()=>this.text,add:()=>{}};");
    state.set('editorVerified',true);p.pasteClipboardItem('id');
    assert.equal(state.get('clipboardPreviewText'),p.text);assert.deepEqual(writes,[]);
    const lease=state.get('clipboardPreviewLease');
    if(action==='cancel')p.cancelClipboardPreview();
    if(action==='switch')p.generation++;
    if(action==='replace')p.text='replacement';
    if(action==='password')state.set('password',true);
    if(action==='unverified')state.set('editorVerified',false);
    if(action==='busy')state.set('writeInFlight',true);
    p.confirmClipboardPreview(lease);p.confirmClipboardPreview(lease);
    assert.deepEqual(writes,action==='confirm'?['saved',p.text]:[]);
    assert.equal(state.get('clipboardPreviewText'),'');
  }
});
test('old preview confirm/cancel callbacks cannot consume a newer preview',()=>{
  const {p,writes,state}=probe(['pasteClipboardItem','cancelClipboardPreview','confirmClipboardPreview'],
    "text='多行\\n全文';clipboard={get:()=>this.text,add:()=>{}};");
  state.set('editorVerified',true);p.pasteClipboardItem('id');const old=state.get('clipboardPreviewLease');
  p.cancelClipboardPreview();p.pasteClipboardItem('id');const fresh=state.get('clipboardPreviewLease');
  p.confirmClipboardPreview(old);p.cancelClipboardPreview(old);assert.deepEqual(writes,[]);
  assert.equal(state.get('clipboardPreviewText'),p.text);
  p.confirmClipboardPreview(fresh);assert.deepEqual(writes,['saved',p.text]);
});
test('shared cluster policy moves and deletes CRLF, ZWJ, extended marks and Korean Jamo intact',async()=>{
  const clusters=['\r\n','👩🏽‍💻','a\u1ab0\u1dc0\u20d0\ufe20','\u1100\u1161\u11a8','\ua960\ud7b0\ud7cb','각\u11a8'];
  for(const cluster of clusters){
    assert.equal(policy.draftRuns(cluster).length,1,cluster);
    const text='x'+cluster;const end=Array.from(text).length;
    assert.equal(policy.draftStep(text,end,-1),1);
    for(let i=2;i<=end;i++)assert.equal(policy.draftBoundary(text,i),end);
  }
  const exports={}, nativePinyin={};
  vm.runInNewContext(ts.transpileModule(readFileSync(new URL('inputmethod/NativePinyin.ts',root),'utf8'),
    {compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}}).outputText,
    {exports:nativePinyin});
  assert.equal(typeof nativePinyin.spellingRows,'function');
  vm.runInNewContext(ts.transpileModule(readFileSync(new URL('imeactor/ImeLiveController.ts',root),'utf8'),
    {compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}}).outputText,
    {exports,Promise,console,require:id=>{
      if(id==='../inputmethod/NativePinyin')return nativePinyin;
      assert.equal(id,'../inputmethod/FrontendPolicy');return policy;
    }});
  const c=new exports.ImeLiveController(()=>{}, {},()=>{},()=>{},()=>{});const commands=[];
  c.refresh=async()=>{};c.command=async cmd=>commands.push(cmd);
  for(const cluster of clusters){c.raw='x'+cluster;c.draftCursor=-1;await c.editDraft({},'',true);
    assert.equal(commands.at(-1).delete_before,Array.from(cluster).length);}
  assert.equal(commands.length,clusters.length);
});

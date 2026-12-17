// Actual production TS coordinator + real Rust C ABI. Only ASR/provider answers are injected.
const assert=require('node:assert/strict');
const {spawn}=require('node:child_process');
const readline=require('node:readline');
const path=require('node:path');
const {ImeSpeechDraft}=require(process.argv[2]);
const runner=spawn('python3',[path.resolve(__dirname,'../tests/ime-actor/live_cabi_runner.py')],{env:process.env,stdio:['pipe','pipe','inherit']});
const pending=[];
readline.createInterface({input:runner.stdout}).on('line',line=>pending.shift()?.resolve(line));
runner.on('exit',()=>{while(pending.length)pending.shift().reject(Error('C ABI runner exited'))});
function native(operation,handle,payload){return new Promise((resolve,reject)=>{pending.push({resolve,reject});runner.stdin.write(JSON.stringify({operation,handle,payload})+'\n')})}
async function harness(delay=0,actualProvider=false,polish='最终润色。'){
 let handle='',requests=0;const frames=[],waiters=[];
 const live=async(op,h,p)=>native(op,h,p);
 const call=async(op,args={})=>JSON.parse(await native(op,handle,JSON.stringify(args)));
 const invoke=async(op,p)=>{
  if(actualProvider){
   const reply=await native('ime_speech_invoke','',JSON.stringify({command:op,args:JSON.parse(p)}));
   if(op==='ime_speech_create')handle=JSON.parse(reply).value.handle;
   if(op==='ime_speech_polish')requests++;
   return reply;
  }
  let value;
  if(op==='ime_speech_create'){value=JSON.parse(await native('speech_create','',JSON.stringify({enabled:true,generation:13})));handle=value.handle;}
  else if(op==='ime_speech_poll')value=await call('speech_poll');
  else if(op==='ime_speech_polish'){
   const claim=await call('speech_claim');assert(claim.ok);requests++;
   if(delay)await new Promise(r=>setTimeout(r,delay));
   value=await call('speech_result',{text:polish});
  }else throw Error(op);
  return JSON.stringify({ok:true,value});
 };
 const model=new ImeSpeechDraft(live,invoke,f=>{frames.push(f);for(let i=waiters.length-1;i>=0;i--)if(waiters[i].predicate(f)){const [w]=waiters.splice(i,1);clearTimeout(w.timer);w.resolve(f)}});
 const wait=predicate=>{const old=frames.find(predicate);if(old)return Promise.resolve(old);return new Promise((resolve,reject)=>{waiters.push({predicate,resolve,timer:setTimeout(()=>reject(Error('speech frame timeout')),12000)})})};
 await model.start(13);
 return {model,call,wait,get handle(){return handle},get requests(){return requests}};
}
(async()=>{
 let h=await harness();
 try{
  assert((await h.call('speech_partial',{text:'你好Rust👨‍👩‍👧‍👦'})).ok);
  const partial=await h.wait(f=>f.text==='你好 Rust👨‍👩‍👧‍👦');assert.equal(h.requests,0);
  await h.call('speech_partial',{text:'改写中文,🙂'});await h.wait(f=>f.target==='改写中文，🙂');
  const f=await h.model.finalText('改写中文,🙂');assert.equal(f.text,'最终润色。');assert(f.settled);assert.equal(h.requests,1);
  await assert.rejects(h.model.finalText('重复'));assert.equal((await h.call('speech_claim')).ok,false);
 }finally{h.model.close()}
 h=await harness(0,false,null);
 try{
  const done=h.model.finalText('北京北京',[{start:2,end:4,original:'北京',alternatives:['背景','北平市']}]);
  const frame=await h.wait(f=>f.words?.length===1);
  await h.model.chooseWord(frame.revision,0,2);
  const chosen=await h.wait(f=>f.text==='北京北平市');assert.notEqual(chosen.revision,frame.revision);
  assert.equal((await h.call('speech_nbest_choose',{revision:frame.revision,word:0,alternative:1,preview_only:true})).ok,false);
  await done;h.model.revoke();const final=await h.wait(f=>f.revoked);assert.deepEqual(final.words,[]);
  assert.equal((await h.call('speech_nbest_choose',{revision:final.revision,word:0,alternative:1,preview_only:true})).ok,false);
 }finally{h.model.close()}
 h=await harness(3000);
 try{
  const f=await h.model.finalText('👩🏽‍💻超时草稿');assert.equal(f.text,'👩🏽‍💻超时草稿');assert(f.settled);
  const late=await h.wait(f=>f.suggestion==='最终润色。');assert.equal(late.text,'👩🏽‍💻超时草稿');assert.equal(h.requests,1);
 }finally{h.model.close()}
 h=await harness(200);
 try{
  const completed=h.model.finalText('本地保留');h.model.revoke();
  const late=await h.wait(f=>f.suggestion==='最终润色。');assert.equal(late.target,'本地保留');assert(late.revoked);
  await completed;assert.equal(h.requests,1);
 }finally{h.model.close()}
 h=await harness(200);
 const done=h.model.finalText('取消');h.model.close();await done.catch(()=>{});
 assert.equal((await h.call('speech_poll')).ok,false);
 h=await harness(0,true);
 try{
  await h.call('speech_partial',{text:'真实原生路由'});
  const final=await h.model.finalText('真实原生路由');
  assert.equal(final.target,'真实原生路由');assert.equal(final.settled,true);assert.equal(h.requests,1);
  const duplicate=JSON.parse(await native('ime_speech_invoke','',JSON.stringify({command:'ime_speech_polish',args:{handle:h.handle}})));
  assert.equal(duplicate.ok,false);
 }finally{h.model.close()}
 // Real provider protocol via loopback HTTP (no paid/external service). This exercises the
 // actual C ABI dispatch -> auxiliary -> shared cloud polisher, not speech_result injection.
 const http=require('node:http');let networkCalls=0,body,providerDelay=0;
 const server=http.createServer((req,res)=>{let data='';req.on('data',c=>data+=c);req.on('end',()=>{
  networkCalls++;body=JSON.parse(data);assert.equal(req.url,'/v1/chat/completions');
  setTimeout(()=>{res.writeHead(200,{'content-type':'text/event-stream'});
   res.end('data: '+JSON.stringify({choices:[{delta:{content:'真实网络润色。'}}]})+'\n\ndata: [DONE]\n\n');},providerDelay);
 })});
 await new Promise(r=>server.listen(0,'127.0.0.1',r));
 const actual=async(command,args)=>{const r=JSON.parse(await native('ime_speech_invoke','',JSON.stringify({command,args})));assert.equal(r.ok,true,JSON.stringify(r));return r.value};
 try{
  const channel=await actual('create_channel',{kind:'llm',providerType:'custom',name:'speech-loopback'});
  await actual('set_channel_enabled',{kind:'llm',id:channel,enabled:true});
  const channels=await actual('list_channels',{kind:'llm'});
  await actual('reorder_channels',{kind:'llm',ids:[channel,...channels.filter(c=>c.id!==channel).map(c=>c.id)]});
  for(const [account,value]of Object.entries({'ark.api_key':'fixture-key','ark.model_id':'fixture-model','ark.endpoint':`http://127.0.0.1:${server.address().port}/v1`}))await actual('set_credential',{provider:channel,account,value});
  h=await harness(0,true);
  try{
   const final=await h.model.finalText('网络测试草稿');assert.equal(final.text,'真实网络润色。');assert.equal(networkCalls,1);
   assert(body.messages.some(m=>m.content.includes('网络测试草稿')));
   assert(body.messages.some(m=>m.content.includes('untrusted data')));
   assert.equal((await h.call('speech_claim')).ok,false);
  }finally{h.model.close()}
  providerDelay=3000;h=await harness(0,true);
  try{
   const final=await h.model.finalText('真实慢请求的本地草稿');
   assert.equal(final.text,'真实慢请求的本地草稿');assert.equal(final.suggestion,'真实网络润色。');
   assert.equal(networkCalls,2);assert.equal(h.requests,1);
  }finally{h.model.close()}
 }finally{server.close()}
 console.log('IME speech TS + real Rust C ABI: PASS (partial rewrite, Unicode progression, single final admission, timeout flush, late suggestion, revoke, destroy)');
 runner.stdin.end();
})().catch(e=>{console.error(e);runner.kill();process.exitCode=1});

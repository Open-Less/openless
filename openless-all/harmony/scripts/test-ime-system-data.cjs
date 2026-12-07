// Executes production local-contact adapter with SDK-shaped permission/contact/filesystem fixtures.
const assert=require('node:assert/strict');const fs=require('node:fs');const path=require('node:path');const os=require('node:os');const crypto=require('node:crypto');
const ts=require(process.argv[2]);const root=path.resolve(__dirname,'../entry/src/main/ets/imeactor');
let allowed=false,smsCapable=true,queries=0,resolveQuery,shortWrite=false,revokeDuringFlush=false;const filesDir=fs.mkdtempSync(path.join(os.tmpdir(),'ime-local-contacts-'));
const mocks={
 '@kit.AbilityKit':{abilityAccessCtrl:{GrantStatus:{PERMISSION_GRANTED:0},createAtManager:()=>({checkAccessTokenSync:(_,name)=>name==='ohos.permission.READ_CONTACTS'&&allowed?0:-1})}},
 '@ohos.file.fs':{accessSync:p=>fs.existsSync(p),statSync:p=>fs.statSync(p),readTextSync:p=>fs.readFileSync(p,'utf8'),unlinkSync:p=>fs.unlinkSync(p),OpenMode:{CREATE:1,WRITE_ONLY:2,TRUNC:4},openSync:p=>({fd:fs.openSync(p,'w')}),writeSync:(fd,text)=>fs.writeSync(fd,shortWrite?Buffer.from(text).subarray(0,Buffer.byteLength(text)-1):text),fsyncSync:fd=>{fs.fsyncSync(fd);if(revokeDuringFlush)allowed=false;},closeSync:f=>fs.closeSync(f.fd),renameSync:(a,b)=>fs.renameSync(a,b)},
 '@ohos.util':{generateRandomUUID:()=>crypto.randomUUID(),TextEncoder:class{encodeInto(text){return Buffer.from(text)}}},
 '@ohos.contact':{Attribute:{ATTR_NAME:4},queryContacts:(context,holder,attrs)=>{queries++;assert.equal(context.filesDir,filesDir);assert.equal(holder,undefined);assert.deepEqual(attrs,{attributes:[4]});return new Promise(resolve=>{resolveQuery=resolve;});}},
 '@ohos.telephony.sms':{hasSmsCapability:()=>smsCapable}
};
const cache={};function load(name){if(cache[name])return cache[name];const source=fs.readFileSync(path.join(root,name+(name==='ImeLocalContacts'?'.ts':'.ets')),'utf8');const wire=ts.transpileModule(source,{compilerOptions:{target:ts.ScriptTarget.ES2020,module:ts.ModuleKind.CommonJS}}).outputText;const module={exports:{}};new Function('require','module','exports',wire)(id=>id.startsWith('./')?load(id.slice(2)):mocks[id]?Object.assign({default:mocks[id]},mocks[id]):require(id),module,module.exports);return cache[name]=module.exports;}
(async()=>{try{
 const {normalizeContactNames,contactCompletions}=load('ImeLocalContacts');const {HarmonyContactNames:C}=load('HarmonyContactNames');const {systemCodeStatus}=load('HarmonySystemCode');const ctx={filesDir,applicationInfo:{accessTokenId:1}};
 assert.deepEqual(normalizeContactNames([' 张三 ','张三','bad\nname','x'.repeat(65),'Alice']),['张三','Alice']);
 assert.deepEqual(normalizeContactNames(['😀'.repeat(64),'😀'.repeat(65),'\uD800']),['😀'.repeat(64)]);
 assert.equal(normalizeContactNames(Array.from({length:300},(_,i)=>'姓名'+i)).length,256);
 assert.deepEqual(contactCompletions('zhang',['张'],['张三','老张']),['张','张三']);assert.deepEqual(contactCompletions('ali',[],['Alice']),['Alice']);assert.deepEqual(contactCompletions('',[],['张三']),[]);
 assert.deepEqual(C.names(ctx),[]);await assert.rejects(C.queryNames(ctx));assert.equal(queries,0);
 allowed=true;const before=C.stamp(ctx);const reading=C.queryNames(ctx);resolveQuery([{name:{fullName:'张三'},phoneNumbers:[{phoneNumber:'MUST-NOT-PERSIST'}]},{name:{fullName:'Alice'}}]);const names=await reading;assert.deepEqual(names,['张三','Alice']);C.save(ctx,names);assert.notEqual(C.stamp(ctx),before);assert.deepEqual(C.names(ctx),names);assert.ok(!fs.readFileSync(path.join(filesDir,'ime-contact-names-v1.json'),'utf8').includes('MUST-NOT-PERSIST'));
 shortWrite=true;assert.throws(()=>C.save(ctx,['INCOMPLETE']));shortWrite=false;assert.deepEqual(C.names(ctx),names);assert.equal(fs.existsSync(path.join(filesDir,'ime-contact-names-v1.json.tmp')),false);
 const stamp=C.stamp(ctx),lease=C.lease(ctx);assert.equal(lease.valid(),true);allowed=false;assert.equal(lease.valid(),false);assert.deepEqual(C.names(ctx),[]);assert.notEqual(C.stamp(ctx),stamp);assert.throws(()=>C.save(ctx,names));allowed=true;assert.equal(C.stamp(ctx),stamp);assert.equal(lease.valid(),false);C.clear(ctx);assert.equal(lease.valid(),false);assert.deepEqual(C.names(ctx),[]);
 const late=C.queryNames(ctx);allowed=false;resolveQuery([{name:{fullName:'LATE'}}]);await assert.rejects(late);assert.deepEqual(C.names(ctx),[]);
 allowed=true;revokeDuringFlush=true;assert.throws(()=>C.save(ctx,['REVOKED']));revokeDuringFlush=false;assert.deepEqual(C.names(ctx),[]);assert.equal(fs.existsSync(path.join(filesDir,'ime-contact-names-v1.json')),false);
 assert.match(systemCodeStatus(ctx),/SYSTEM-only/);smsCapable=false;assert.match(systemCodeStatus(ctx),/不具备/);
 console.log('Production Harmony system data: name-only projection, permission/revocation, atomic independent group/delete, late query denial, bounded recall, no phone persistence, SMS safe downgrade PASS');
}finally{fs.rmSync(filesDir,{recursive:true,force:true});}})().catch(e=>{console.error(e);process.exitCode=1;});

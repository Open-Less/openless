// Controlled native evidence fixture: not a claim that API23 has a preview-range getter.
const assert=require('node:assert/strict');
const {HarmonySpeechPreedit}=require(process.argv[2]);
function fixture(enabled=true){
  let e={editorGeneration:1,speechSession:2,document:'甲乙',selectionStart:1,selectionEnd:1,ownedStart:1,ownedEnd:1,nativeOwned:false};
  let alive=true,supported=true,missing=false,error=false,writes=0,finishes=0,ranges=[];
  const client={getEditorAttributeSync:()=>({isTextPreviewSupported:supported}),setPreviewTextSync(text,range){
    writes++;ranges.push({...range});if(error)throw {code:12800011};
    e.document=e.document.slice(0,range.start)+text+e.document.slice(range.end);
    e.selectionStart=e.selectionEnd=range.start+text.length;e.ownedStart=range.start;e.ownedEnd=e.selectionEnd;e.nativeOwned=true;
  },finishTextPreviewSync(){finishes++;e.nativeOwned=false;e.ownedStart=e.ownedEnd=e.selectionEnd;}};
  const p=new HarmonySpeechPreedit(client,1,2,()=>missing?undefined:e,()=>alive,enabled);
  return {p,get e(){return e},get writes(){return writes},get finishes(){return finishes},ranges,
    loseFocus(){alive=false},unsupported(){supported=false},noProof(){missing=true},fail(){error=true}};
}
let count=0;function test(name,fn){fn();count++;console.log('PASS',name)}
test('default-off never writes',()=>{const f=fixture(false);assert.equal(f.p.apply(1,'草稿'),false);assert.equal(f.writes,0)});
test('missing native ownership proof is keyboard-only',()=>{const f=fixture();f.noProof();assert.equal(f.p.apply(1,'草稿'),false);assert.equal(f.writes,0)});
test('unsupported host is terminal',()=>{const f=fixture();f.unsupported();assert.equal(f.p.apply(1,'草稿'),false);assert.equal(f.writes,0)});
test('exact ranges including surrogate pairs and final finish',()=>{const f=fixture();assert(f.p.apply(1,'😀'));assert(f.p.apply(2,'你好'));assert(f.p.apply(3,'你好。',true));assert.deepEqual(f.ranges,[{start:1,end:1},{start:1,end:3},{start:1,end:3}]);assert.equal(f.e.document,'甲你好。乙');assert.equal(f.finishes,1);assert.equal(f.p.apply(4,'迟到'),false)});
test('SDK error never retries or finishes',()=>{const f=fixture();f.fail();assert.equal(f.p.apply(1,'草稿'),false);assert.equal(f.p.apply(2,'润色',true),false);assert.equal(f.writes,1);assert.equal(f.finishes,0)});
test('host silently ended preview cannot overwrite committed text',()=>{const f=fixture();assert(f.p.apply(1,'草稿'));f.e.nativeOwned=false;f.e.ownedStart=f.e.ownedEnd=f.e.selectionEnd;assert.equal(f.p.apply(2,'润色'),false);assert.equal(f.writes,1)});
test('same object mutation cannot forge expected document',()=>{const f=fixture();assert(f.p.apply(1,'草稿'));f.e.document='被用户编辑';assert.equal(f.p.apply(2,'覆盖'),false);assert.equal(f.writes,1)});
test('cursor ABA invalidation is terminal',()=>{const f=fixture();assert(f.p.apply(1,'草稿'));f.e.selectionStart=f.e.selectionEnd=0;f.p.observe();f.e.selectionStart=f.e.selectionEnd=3;assert.equal(f.p.apply(2,'覆盖'),false)});
test('lost focus never finishes a new editor',()=>{const f=fixture();assert(f.p.apply(1,'草稿'));f.loseFocus();assert.equal(f.p.apply(2,'润色',true),false);assert.equal(f.finishes,0)});
test('stale revisions and invalid UTF16 cannot write',()=>{const f=fixture();assert(f.p.apply(1,'😀'));assert.equal(f.p.apply(1,'旧'),false);assert.equal(f.p.apply(2,'\ud800'),false);assert.equal(f.writes,1)});
console.log(`${count} Harmony speech preedit fault tests passed`);

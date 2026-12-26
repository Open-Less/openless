#!/usr/bin/env node
const assert=require('node:assert/strict');
const path=require('node:path');
const {ImePhraseCatalog:C}=require(path.resolve(process.argv[2]));
const old={trigger:'a',template:'旧格式'};
assert.ok(C.validate([old]));
assert.ok(C.valid({...old,category:'😀'.repeat(32)}));
for(const row of [{...old,category:'😀'.repeat(33)},{...old,category:'分类\n'},{...old,pinned:'true'},{...old,category:3},null])assert.ok(!C.valid(row));
for(const template of ['', '{other}', '\0','x'.repeat(513)])assert.ok(!C.valid({...old,template}));
assert.ok(!C.validate([old,old]));
assert.ok(!C.validate(Array.from({length:65},(_,n)=>({...old,trigger:`a${n}`}))));
const rows=[{...old,trigger:'b',category:'地址'},{...old,template:'HELLO',pinned:true}];
assert.equal(C.filter(rows,'hello')[0].trigger,'a');
assert.equal(C.filter(rows,'')[0].trigger,'a');
assert.equal(C.filter(rows,'','地址')[0].trigger,'b');
assert.deepEqual(C.filter(rows,'missing'),[]);
assert.equal(rows[0].trigger,'b'); // Filtering/sorting never mutates stored order.
console.log('Harmony phrase catalog: legacy, type checks, scalar bounds, search, category, stable pin and no mutation passed');

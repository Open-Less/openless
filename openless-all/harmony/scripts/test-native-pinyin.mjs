import assert from 'node:assert/strict';
import { hanCount, NativePinyin, confirmedPinyinPrefix, loadPinyinPriors, selectionRows, spellingRows } from '../entry/src/main/ets/inputmethod/NativePinyin.ts';

import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';
const source = readFileSync(new URL('../entry/src/main/ets/inputmethod/PinyinSyllables.ets', import.meta.url), 'utf8');
const { pinyinSyllables, pinyinComplete, pinyinRemainder, pinyinBoundaries } = await import('data:text/javascript,' + encodeURIComponent(stripTypeScriptTypes(source)));
for (const input of ['zhong','chang','shang']) assert.deepEqual(pinyinBoundaries(input,true),pinyinBoundaries(input));
for (const [value,count] of [['㐀',1],['鿿',1],['〇',0],['𠀀',1],['时𠀀',2],['时a',0],['😀',0],['',0]]) {
  assert.equal(hanCount(value),count,value);
}
// Ranking the same draft twice used to repeat the entire segmentation pass.
{
  let probes = 0;
  const complete = part => { if (part === 'woxian') probes++; return pinyinComplete(part); };
  const words = ['我想去北京','我先去北京'];
  spellingRows('woxiangqubeijing', words, word => word, complete);
  assert.equal(probes, 1, 'rank a multi-syllable draft with one segmentation pass');
  const ime = new NativePinyin('native:split', async frame => {
    const {request,command}=JSON.parse(frame), raw=command.request.raw;
    const candidates=['我想去北京','我先去北京','我想去背景'].map((text,i)=>({id:String(i+1),text,consume_end:raw.length}));
    const reply={generation:'1',revision:'1',status:null,candidates};
    return JSON.stringify({ok:true,response:JSON.stringify({request,events:[{event:'text_candidates',reply}]})});
  }, false, complete);
  probes = 0;
  const state = await ime.request('t9_encoding','woxiangqubeijing');
  assert.equal(state.preedit,'wo xiang qu bei jing');
  assert.equal(probes,1,'ranking, prefix selection and preedit should share one split');
}

// A confirmed abbreviated connector must survive the shorter display split.
{
  const raw = "dengwobanwanzhuifu";
  const rows = ["等我办完再回复", "等我搬完追服"].map((text,i)=>({text,id:String(i+1),consume_end:raw.length}));
  const index = [["deng","等"],["wo","我"],["ban","办"],["wan","完"],["hui","回"],["fu","复"]];
  loadPinyinPriors(index);
  assert.equal(selectionRows(raw,rows,pinyinComplete)[0].text,rows[1].text);
  loadPinyinPriors([...index,["zai","再"]]);
  assert.equal(selectionRows(raw,[{...rows[0],consume_end:raw.length-1},rows[1]],pinyinComplete)[0].text,rows[1].text);
  const ime = new NativePinyin("native:mixed",async frame=>{
    const {request,command}=JSON.parse(frame);
    const prefix=command.request.raw;
    const candidates=prefix === raw ? rows : prefix === raw.slice(0,-1) ?
      [{text:"等我搬完主if",id:"1",consume_end:prefix.length}] : [];
    const reply={generation:"1",revision:"1",status:null,candidates};
    return JSON.stringify({ok:true,response:JSON.stringify({request,events:[{event:"text_candidates",reply}]})});
  },false,pinyinComplete);
  const state=await ime.request("t9_encoding",raw);
  assert.equal(state.preedit,"deng wo ban wan z hui fu");
  assert.equal(state.candidates[0],rows[0].text);
  assert.equal((await ime.request("select_absolute","0@"+state.revision)).commit,rows[0].text);
  assert.equal((await ime.request("ack")).input,"");
  const key=c=>ime.request("key",String(c.charCodeAt(0)));
  for (const c of raw) await key(c);
  const full=await ime.request("state");
  assert.equal(full.preedit,state.preedit);
  assert.equal(full.candidates[0],rows[0].text);
  assert.equal((await ime.request("key","65288")).input,raw.slice(0,-1));
  const restored=await key("u");
  assert.equal(restored.preedit,full.preedit);
  assert.equal(restored.candidates[0],rows[0].text);
  assert.equal((await ime.request("select_absolute","0@"+restored.revision)).commit,rows[0].text);
  assert.equal((await ime.request("ack")).input,"");
  loadPinyinPriors([]);
}
// A run of initials must not hide later full syllables from the editing rail.
{
  const index = [['xie','写'],['zi','字'],['jian','间'],['deng','等'],['wo','我'],['ban','办'],['wan','完'],['zai','再'],['hui','回'],['fu','复']];
  index.push(['zhi','直'],['lian','连'],['xian','线'],['che','车'],['shou','手'],['ji','机'],['hao','号']);
  for (const [raw,expected,consume,label='等我办完再回复'] of [
    ['zhlianxian','zh lian xian',true,'直连线'],
    ['chjihao','ch ji hao',true,'车机号'],
    ['shjihao','sh ji hao',true,'手机号'],
    ['zhlianxian','zhlianxian',false,'直连线'],
    ['zhlianxian','zhlianxian',true,'字连线'],
    ['zhlianxian','zhlianxian',true,'直连号'],
    ['xzjian','x z jian',true,'写字间'],
    ['xzjian','xzjian',false,'写字间'],
    ['xzjian','xzjian',true,'写我间'],
    ['xzjian','xzjian',true,'写字回'],
    ['dwbwzhuifu','d w b w z hui fu',true],
    ['dengwobwanzaihuifu','deng wo b wan zai hui fu',true],
    ['dwbwzhuifu','dwbwzhuifu',false],
    ['dwbwqhuifu','dwbwqhuifu',true]
  ]) {
    loadPinyinPriors(index);
    const ime = new NativePinyin('native:initials',async frame=>{
      const {request,command}=JSON.parse(frame);const input=command.request.raw;
      const candidates=input===raw?[{id:'1',text:label,consume_end:raw.length-(consume?0:1)}]:[];
      const reply={generation:'1',revision:'1',status:null,candidates};
      return JSON.stringify({ok:true,response:JSON.stringify({request,events:[{event:'text_candidates',reply}]})});
    },false,pinyinComplete);
    let page;for(const c of raw) page=await ime.request('key',String(c.charCodeAt(0)));
    assert.equal(page.preedit,expected);assert.equal(page.input,raw);
    if (expected!==raw) {
      assert.equal(page.candidates[0],label);
      if (/^[zcs]h /.test(expected)) {
        const displayAt=n=>{
          let text=expected;
          for(let i=raw.length;i>n;i--) text=text.slice(0,-1).trimEnd();
          return text;
        };
        for(let n=raw.length-1;n>=2;n--) {
          page=await ime.request('key','65288');
          assert.equal(page.input,raw.slice(0,n));assert.equal(page.preedit,displayAt(n));
        }
        for(let n=2;n<raw.length;n++) {
          page=await ime.request('key',String(raw.charCodeAt(n)));
          assert.equal(page.preedit,displayAt(n+1));
        }
        const shorter=expected.split(' ').slice(0,-1).join(' ');
        page=await ime.request('key','65288');assert.equal(page.preedit,displayAt(raw.length-1));
        page=await ime.request('replace_encoding',page.revision+'@'+shorter.replaceAll(' ',''));
        assert.equal(page.preedit,shorter);
        page=await ime.request('key','113');assert.equal(page.preedit,shorter.replaceAll(' ','')+'q');
        page=await ime.request('clear');assert.equal(page.input,'');
        page=await ime.request('t9_encoding',raw.slice(0,-1));assert.equal(page.preedit,raw.slice(0,-1));
        page=await ime.request('t9_encoding',raw);assert.equal(page.preedit,expected);
      }
      assert.equal((await ime.request('select_absolute','0@'+page.revision)).commit,label);
      assert.equal((await ime.request('ack')).input,'');
    }
  }
  loadPinyinPriors([]);
}
// Longest-first segmentation must yield to a fully attested sentence reading.
{
  const chars = Array.from({length: 36}, (_, i) => String.fromCharCode(0x5200 + i));
  loadPinyinPriors([['xian', ...chars], ['xi', '西'], ['an', '安'], ['da', '大'], ['xue', '学']]);
  for (const raw of ['xiandaxue', "xi'andaxue"]) {
    const ime = new NativePinyin('native:split-ambiguity', async frame => {
      const {request,command} = JSON.parse(frame); const input = command.request.raw;
      const candidates = ['西安大学', ...chars.slice(0,8), input].map((text,i) => ({
        id:String(i+1), text, consume_end:i>0 && i<=8 ? 4 : input.length }));
      const reply = {generation:'1', revision:'1', status:null, candidates};
      return JSON.stringify({ok:true,response:JSON.stringify({request, events:[{event:'text_candidates',reply}]})});
    }, false, pinyinComplete);
    const page = await ime.request('t9_encoding',raw);
    assert.equal(page.candidates[0],'西安大学');
    assert.equal(page.candidates.includes(raw),false);
    const at = page.candidates.indexOf('西'); assert.ok(at>=0);
    assert.equal((await ime.request('select_absolute',at+'@'+page.revision)).commit,'西');
    assert.equal((await ime.request('ack')).input,'andaxue');
  }
  const session = readFileSync(new URL('../entry/src/main/ets/inputmethod/InputSession.ets', import.meta.url), 'utf8');
  const start = session.indexOf('  private draftSwipeTarget(');
  assert.ok(start >= 0);
  const method = session.slice(start, session.indexOf("\n  }", start) + 4);
  const { runInNewContext } = await import('node:vm');
  const view = {chinese:true, editorVerified:true};
  const Draft = runInNewContext(stripTypeScriptTypes(`class Draft {${method}}`) + "\nDraft", {imeStorage:{get:k=>view[k]}});
  {
    loadPinyinPriors([['xie','写'],['zi','字'],['jian','间']]);
    const ime = new NativePinyin('native:short-mixed',async frame=>{
      const {request,command}=JSON.parse(frame);const input=command.request.raw;
      const candidates=input==='xzjian'?[{id:'1',text:'写字间',consume_end:6}]:
        input==="xie'zi"?[{id:'2',text:'写字',consume_end:6}]:[];
      const reply={generation:'1',revision:'1',status:null,candidates};
      return JSON.stringify({ok:true,response:JSON.stringify({request,events:[{event:'text_candidates',reply}]})});
    },false,pinyinComplete);
    const draft=Object.assign(new Draft(),{rimeSession:'native:short-mixed',privacyRestricted:()=>false,preeditCursor:()=>-1});
    let page=await ime.request('t9_encoding','xzjian');
    for(const expected of ['x z jia','x z ji','x z j','x z']) {
      page=await ime.request('key','65288');assert.equal(page.preedit,expected);
      assert.equal(page.input,expected.replaceAll(' ',''));
      draft.encoding=page.input;view.preedit=page.preedit;
      assert.equal(draft.draftSwipeTarget(1),expected==='x z'?'x':'xz');
    }
    for(const tail of ['j','ji','jia','jian']) {
      page=await ime.request('key',String(tail.charCodeAt(tail.length-1)));
      assert.equal(page.preedit,'x z '+tail);
      draft.encoding=page.input;view.preedit=page.preedit;assert.equal(draft.draftSwipeTarget(1),'xz');
    }
    assert.equal(page.preedit,'x z jian');assert.equal(page.candidates[0],'写字间');
    draft.encoding=page.input;view.preedit=page.preedit;assert.equal(draft.draftSwipeTarget(1),'xz');
    page=await ime.request('replace_encoding',page.revision+'@xz');assert.equal(page.preedit,'x z');
    page=await ime.request('t9_encoding','xzjian');
    page=await ime.request('filter_spelling',page.revision+"@xie'zi");
    assert.equal(page.candidates[0],'写字');
    assert.equal((await ime.request('select_absolute','0@'+page.revision)).commit,'写字');
    assert.equal((await ime.request('ack')).input,'jian');
    page=await ime.request('t9_encoding','xzj');assert.equal(page.preedit,'xzj');
    page=await ime.request('t9_encoding','xzjian');
    page=await ime.request('replace_encoding',page.revision+'@xz');
    page=await ime.request('key','106');assert.equal(page.preedit,'x z j');
    page=await ime.request('key','117');assert.equal(page.preedit,'xzju');
  }
  // Successive swipes must not collapse a proven mixed path into a single raw tail.
  {
    loadPinyinPriors([['deng','等'],['wo','我'],['ban','办'],['wan','完'],['zai','再'],['hui','回'],['fu','复']]);
    const raw = 'dwbwzhuifu';
    const ime = new NativePinyin('native:swipe-mixed', async frame => {
      const {request,command}=JSON.parse(frame); const input=command.request.raw;
      const candidates=input===raw?[{id:'1',text:'等我办完再回复',consume_end:raw.length}]:[];
      const reply={generation:'1',revision:'1',status:null,candidates};
      return JSON.stringify({ok:true,response:JSON.stringify({request,events:[{event:'text_candidates',reply}]})});
    },false,pinyinComplete);
    const draft=Object.assign(new Draft(),{rimeSession:'native:swipe-mixed',privacyRestricted:()=>false,preeditCursor:()=>-1});
    let page=await ime.request('t9_encoding',raw);
    for(const expected of ['d w b w z hui','d w b w z','d w b w','d w b','d w','d','']) {
      draft.encoding=page.input; view.preedit=page.preedit;
      const target=draft.draftSwipeTarget(1);
      assert.equal(target,expected.replaceAll(' ',''));
      page=await ime.request('replace_encoding',page.revision+'@'+target);
      assert.equal(page.preedit,expected);
      if (expected==='d w b w z hui') {
        const stale=page.revision;
        for (const c of 'fu') page=await ime.request('key',String(c.charCodeAt(0)));
        assert.equal(page.preedit,'d w b w z hui fu');
        assert.equal(page.candidates[0],'等我办完再回复');
        await assert.rejects(ime.request('replace_encoding',stale+'@'+target),/已更新/);
        page=await ime.request('replace_encoding',page.revision+'@'+target);
        assert.equal(page.preedit,expected);
      }
    }
    loadPinyinPriors([['xian', ...chars], ['xi', '西'], ['an', '安'], ['da', '大'], ['xue', '学']]);
  }
  for (const raw of ["xiandaxue", "xi'andaxue"]) {
    const ime = new NativePinyin("native:swipe", async frame => {
      const {request, command} = JSON.parse(frame);
      const input = command.request.raw;
      const text = input.endsWith("xue") ? "西安大学" : input.endsWith("da") ? "西安大" : input === "xi" ? "西" : "先";
      const reply = {generation:"1", revision:"1", status:null, candidates:[{id:"1", text, consume_end:input.length}]};
      if (input === "xi'anj") {
        reply.candidates = [{id:"1",text:"西安交大",consume_end:6},
          {id:"2",text:"西安",consume_end:5},{id:"3",text:"西",consume_end:2}];
      } else if (text === "先") reply.candidates.push({id:"2",text:"西安",consume_end:input.length});
      return JSON.stringify({ok:true,response:JSON.stringify({request,events:[{event:"text_candidates",reply}]})});
    }, false, pinyinComplete);
    const draft = Object.assign(new Draft(), {rimeSession:"native:swipe", privacyRestricted:()=>false, preeditCursor:()=>-1});
    let state = await ime.request("t9_encoding", raw);
    for (const [steps, expected] of [[1,raw.slice(0,-3)],[1,raw.slice(0,-5)],[1,"xi"],[1,""]]) {
      draft.encoding = state.input; view.preedit = state.preedit;
      const target = draft.draftSwipeTarget(steps);
      assert.equal(target, expected);
      const arg = state.revision + "@" + target;
      state = await ime.request("replace_encoding", arg);
      assert.equal(state.input, expected);
      if (expected === "xian") {
        assert.equal(state.candidates[0], "西安");
        state = await ime.request("t9_encoding", state.input);
        assert.equal(state.preedit, "xi an");
        assert.equal(state.candidates[0], "西安");
        state = await ime.request("key", "106");
        assert.equal(state.input, "xi'anj");
        state = await ime.request("key", "65288");
        assert.equal(state.input, "xi'an");
      }
      assert.equal(state.commit, "");
      await assert.rejects(ime.request("replace_encoding", arg));
    }
    assert.deepEqual(state.candidates, []);
    for (const [word, tail] of [["西", "anj"], ["西安", "j"]]) {
      state = await ime.request("t9_encoding", raw);
      state = await ime.request("replace_encoding", state.revision + "@" + raw.slice(0, -5));
      state = await ime.request("key", "106");
      assert.equal(state.input, "xi'anj");
      const index = state.candidates.indexOf(word);
      assert.ok(index >= 0, word);
      const pick = await ime.request("select_absolute", index + "@" + state.revision);
      assert.equal(pick.commit, word);
      assert.equal((await ime.request("ack")).input, tail);
      await ime.request("clear");
    }
  }
  loadPinyinPriors([['ji','吉','积'],['an','安','案'],['shi','市']]);
  let cityMode = "normal";
  const city = new NativePinyin("native:city", async frame => {
    const {request,command} = JSON.parse(frame);
    const raw = command.request.raw;
    const candidates = (raw.endsWith("shi") ? ["吉安市"] : ["积案", "吉安"]).map((text,i) =>
      ({id:String(i+1), text, consume_end:raw.length}));
    if (cityMode === "removed") candidates.pop();
    if (cityMode === "partial") candidates[1].consume_end = 2;
    const reply = {generation:"1",revision:"1",status:null,candidates};
    return JSON.stringify({ok:true,response:JSON.stringify({request,events:[{event:"text_candidates",reply}]})});
  },false,pinyinComplete);
  assert.equal((await city.request("t9_encoding","ji'an")).candidates[0],"积案");
  const full = await city.request("t9_encoding","ji'anshi");
  const short = await city.request("replace_encoding",full.revision+"@ji'an");
  assert.equal(short.candidates[0],"吉安");
  const refreshed = await city.request("t9_encoding","ji'an");
  assert.equal(refreshed.candidates[0],"吉安");
  assert.equal((await city.request("select_absolute","0@"+refreshed.revision)).commit,"吉安");
  assert.equal((await city.request("ack")).input,"");
  await city.request("clear");
  assert.equal((await city.request("t9_encoding","ji'an")).candidates[0],"积案");
  for (const mode of ["removed", "partial"]) {
    const start = await city.request("t9_encoding","ji'anshi");
    const shortened = await city.request("replace_encoding",start.revision+"@ji'an");
    assert.equal(shortened.candidates[0],"吉安");
    cityMode = mode;
    const changed = await city.request("t9_encoding","ji'an");
    assert.equal(changed.candidates[0],"积案");
    assert.equal(changed.candidates.includes("吉安"),mode === "partial");
    cityMode = "normal";
    assert.equal((await city.request("t9_encoding","ji'an")).candidates[0],"积案");
  }
  loadPinyinPriors([]);
}
assert.deepEqual(pinyinBoundaries('bjhai',true).slice(0,6),['b','bu','ba','bei','bian','bing']);
assert.deepEqual(pinyinBoundaries("b'jhai",true),pinyinBoundaries('bjhai',true));
assert.deepEqual(pinyinBoundaries('jhai',true).slice(0,3),['j','jiu','jia']);
for(const head of [...'bpmfdtnlgkhjqxrzcsyw','zh','ch','sh']) {
  const exact=pinyinBoundaries(head+'b');
  const expanded=pinyinBoundaries(head+'b',true);
  assert.deepEqual(expanded.slice(0,exact.length),exact);
  assert.deepEqual(expanded.slice(exact.length).sort(),pinyinSyllables().filter(s=>s.startsWith(head)&&!exact.includes(s)).sort());
}
{
  let probes=0;
  const ime=new NativePinyin('native:page',async frame => {
    const {request,command}=JSON.parse(frame), raw=command.request.raw;
    const candidates=Array.from({length:80},(_,i)=>({id:String(i+1),text:'你'+String.fromCodePoint(0x5000+i),consume_end:i===0?2:raw.length}));
    const reply={generation:'1',revision:'1',status:null,candidates};
    return JSON.stringify({ok:true,response:JSON.stringify({request,events:[{event:'text_candidates',reply}]})});
  },false,part=>{probes++;return pinyinComplete(part);});
  const start=await ime.request('t9_encoding','nihao');
  assert.equal(start.preedit,'ni hao');
  probes=0;
  const next=await ime.request('candidates','32@'+start.revision);
  assert.equal(next.preedit,start.preedit); assert.notDeepEqual(next.candidates,start.candidates);
  assert.equal((await ime.request('state')).preedit,start.preedit);
  assert.equal(probes,0,'unchanged snapshots must not segment the draft again');
  await ime.request('select_absolute','0@'+start.revision);
  assert.equal((await ime.request('ack')).preedit,'hao');
  assert.equal((await ime.request('key','65288')).preedit,'ha');
  assert.equal((await ime.request('clear')).preedit,'');
}
{
  const pairs = Array.from({length:36},(_,i)=>'可'+String.fromCodePoint(0x5000+i));
  const ime = new NativePinyin('native:pair-pages', async frame => {
    const {request,command}=JSON.parse(frame), raw=command.request.raw;
    const texts=raw==='keyi'?[...pairs.slice(0,10),'可','科',...pairs.slice(10)]:['一'];
    const candidates=texts.map((text,i)=>({id:String(i+1),text,consume_end:text==='可'||text==='科'?2:raw.length}));
    const reply={generation:'1',revision:'1',status:null,candidates};
    return JSON.stringify({ok:true,response:JSON.stringify({request,events:[{event:'text_candidates',reply}]})});
  },false,pinyinComplete);
  let state; for(const c of 'keyi') state=await ime.request('key',String(c.charCodeAt(0)));
  const next=await ime.request('candidates','32@'+state.revision);
  const rows=state.candidates.concat(next.candidates);
  assert.deepEqual(rows.slice(0,36),pairs);
  assert.deepEqual(rows.slice(36,38),['可','科']);
  assert.equal((await ime.request('select_absolute','37@'+state.revision)).commit,'科');
  assert.equal((await ime.request('ack')).input,'yi');
}
{
  const { sentenceGroups } = await import('../entry/src/main/ets/inputmethod/NativePinyin.ts');
  const rows=['我想去北京','我想','我想去','我想去背景','wo','我','我想去北景'].map((text,id)=>({text,id}));
  const handles=new Map([[rows[1],'qubeijing'],[rows[2],'beijing']]);
  const grouped=sentenceGroups(rows,row=>row.text);
  assert.deepEqual(grouped.map(row=>row.id),[0,3,6,2,4,1,5]);
  assert.equal(handles.get(grouped[3]),'beijing');
  assert.equal(handles.get(grouped[5]),'qubeijing');
  assert.equal(sentenceGroups(grouped,row=>row.text),grouped);
  // Tablet: after choosing 我想, qubeijing still has single-character prefixes.
  const tail=['去北京','区北京','区','取北京','去','去背景','取','区背景','曲北京','曲'].map((text,id)=>({text,id}));
  const sorted=sentenceGroups(tail,row=>row.text,true);
  assert.deepEqual(sorted.map(row=>row.id),[0,1,3,5,7,8,2,4,6,9]);
  assert.equal(sorted[6],tail[2]);
  const short=['北京','北','背景','北京市'];
  assert.equal(sentenceGroups(short,text=>text),short);
}
{
  const raw='woxiangqubeijing';
  const sentences=Array.from({length:36},(_,i)=>'我想去北'+String.fromCodePoint(0x5000+i));
  const ime=new NativePinyin('native:sentence-pages',async frame=>{
    const {request,command}=JSON.parse(frame);
    const texts=command.request.raw===raw?[...sentences.slice(0,3),'我想','我',...sentences.slice(3)]:command.request.raw==='qubeijing'?['去北京','区北京','区','取北京','去','去背景']:[];
    const candidates=texts.map((text,i)=>({id:String(i+1),text,consume_end:text==='我想'?7:text==='我'?2:text.length===1?2:command.request.raw.length}));
    const reply={generation:'1',revision:'1',status:null,candidates};
    return JSON.stringify({ok:true,response:JSON.stringify({request,events:[{event:'text_candidates',reply}]})});
  },false,pinyinComplete);
  let state; for(const c of raw) state=await ime.request('key',String(c.charCodeAt(0)));
  const next=await ime.request('candidates','32@'+state.revision);
  const rows=state.candidates.concat(next.candidates);
  assert.deepEqual(rows.slice(0,36),sentences);
  assert.equal(rows[36],'我想');
  assert.equal((await ime.request('select_absolute','36@'+state.revision)).commit,'我想');
  const suffix=await ime.request('ack');
  assert.equal(suffix.input,'qubeijing');
  assert.deepEqual(suffix.candidates.slice(0,4),['去北京','区北京','取北京','去背景']);
}
// The rail offers zai for a verified z + hui, not for an ordinary zhui.
{
  const raw='dengwobanwanzhuifu', path="deng'wo'ban'wan'zai";
  loadPinyinPriors([['deng','等'],['wo','我'],['ban','办'],['wan','完'],['zai','再'],['hui','回'],['fu','复']]);
  const ime=new NativePinyin('native:connector',async frame=>{
    const {request,command}=JSON.parse(frame), input=command.request.raw;
    const text=input===raw?'等我办完再回复':input===path?'等我办完再':input==='huifu'?'回复':'追服';
    const reply={generation:'1',revision:'1',status:null,candidates:[{id:'1',text,consume_end:input.length}]};
    return JSON.stringify({ok:true,response:JSON.stringify({request,events:[{event:'text_candidates',reply}]})});
  },false,pinyinComplete);
  let page=await ime.request('t9_encoding',raw);
  assert.equal(pinyinRemainder(page.preedit.replaceAll(' ',"'"),path,true),"hui'fu");
  const src=readFileSync(new URL('../entry/src/main/ets/inputmethod/InputSession.ets',import.meta.url),'utf8');
  const methods=src.slice(src.indexOf('  nativeRail():'),src.indexOf('  expandedToggleMode():'));
  const storage=new Map([['preedit',page.preedit]]);storage.setOrCreate=storage.set.bind(storage);
  const {runInNewContext}=await import('node:vm');
  const Filter=runInNewContext(stripTypeScriptTypes(`class Filter {${methods}}`)+'\nFilter', {
    imeStorage:storage,pinyinRemainder,pinyinComplete,rimeRequest:(op,id,arg)=>ime.request(op,arg)
  });
  const filter=Object.assign(new Filter(),{queue:Promise.resolve(),rimeSession:'native:connector',encoding:raw,
    candidateRevision:page.revision,finishPublish(state){page=state;}});
  filter.expandedFilter(page.preedit,path);await filter.queue;
  assert.deepEqual(Array.from(storage.get('expandedFilterCandidates')),['等我办完再']);
  assert.equal(page.input,raw);
  assert.equal((await ime.request('confirm')).commit,'等我办完再');
  page=await ime.request('ack');assert.equal(page.input,'huifu');assert.equal(page.candidates[0],'回复');
  page=await ime.request('t9_encoding','zhuifu');
  await assert.rejects(ime.request('filter_spelling',page.revision+'@zai'),/音节边界/);
  loadPinyinPriors([]);
}
// Preserve the proven mixed reading across a partial commit, not just its Han text.
for (const [raw,head,end,shown,expected] of [
  ['dwbwzhuifu','等我',2,'b w z hui fu','办完再回复'],
  ['dengwobwanzaihuifu','等',4,'wo b wan zai hui fu','我办完再回复'],
  ['dengwobanwanzhuifu','等我',6,'ban wan z hui fu','办完再回复'],
  ['dwbwzhuifu','等我',3,'wzhuifu','误选'],
  ['dwbwzhuifu','等他',2,'bwzhuifu','误选']
]) {
  loadPinyinPriors([['deng','等'],['wo','我'],['ban','办'],['wan','完'],['zai','再'],['hui','回'],['fu','复']]);
  const ime=new NativePinyin('native:ack-mixed',async frame=>{
    const {request,command}=JSON.parse(frame),input=command.request.raw;
    const rows=input===raw?[['等我办完再回复',raw.length],[head,end]]:[['误选',input.length]];
    const candidates=rows.map(([text,consume_end],i)=>({text,consume_end,id:String(i+1)}));
    const reply={generation:'1',revision:'1',status:null,candidates};
    return JSON.stringify({ok:true,response:JSON.stringify({request,events:[{event:'text_candidates',reply}]})});
  },false,pinyinComplete);
  let page=await ime.request('t9_encoding',raw);
  const at=page.candidates.indexOf(head);assert.ok(at>=0);
  assert.equal((await ime.request('select_absolute',at+'@'+page.revision)).commit,head);
  page=await ime.request('ack');assert.equal(page.input,raw.slice(end));
  assert.equal(page.candidates[0],expected);assert.equal(page.preedit,shown);
  assert.equal((await ime.request('confirm')).commit,expected);
  assert.equal((await ime.request('ack')).input,'');
  loadPinyinPriors([]);
}
// A verified digraph consumes two keys, not one. Its context ends with this draft.
for(const [initial,reading,head,units,tail,other] of [
  ['zh','zhong','中',['guo','ren','min'],'国人民','果仁民'],
  ['ch','chu','出',['zu','che','zhan'],'租车站','组车站'],
  ['sh','shou','手',['ji','shu','ru'],'机输入','记输入']
]) {
  const rest=units.join(''),raw=initial+rest;
  loadPinyinPriors([[reading,head],...units.map((u,i)=>[u,tail[i],other[i]])]);
  let consumed=2;
  const ime=new NativePinyin('native:digraph-ack',async frame=>{
    const {request,command}=JSON.parse(frame),input=command.request.raw;
    const rows=input===raw?[[head+tail,raw.length],[head,consumed]]:[[other,input.length]];
    const candidates=rows.map(([text,consume_end],i)=>({text,consume_end,id:String(i+1)}));
    const reply={generation:'1',revision:'1',status:null,candidates};
    return JSON.stringify({ok:true,response:JSON.stringify({request,events:[{event:'text_candidates',reply}]})});
  },false,pinyinComplete);
  let page=await ime.request('t9_encoding',raw);
  assert.equal(page.preedit,[initial,...units].join(' '));
  const at=page.candidates.indexOf(head);assert.ok(at>=0);
  assert.equal((await ime.request('select_absolute',at+'@'+page.revision)).commit,head);
  page=await ime.request('ack');assert.equal(page.input,rest);assert.equal(page.preedit,units.join(' '));
  assert.equal(page.candidates[0],tail);
  assert.equal((await ime.request('confirm')).commit,tail);await ime.request('ack');
  assert.equal((await ime.request('t9_encoding',rest)).candidates[0],other);
  for(consumed of [1,3]) {
    page=await ime.request('t9_encoding',raw);
    const pos=page.candidates.indexOf(head);assert.ok(pos>=0);
    await ime.request('select_absolute',pos+'@'+page.revision);
    page=await ime.request('ack');assert.equal(page.input,raw.slice(consumed));
    assert.notEqual(page.candidates[0],tail);
  }
  loadPinyinPriors([]);
}
// A confirmed prefix can disambiguate the remainder, but never a new draft.
for (const mode of ['error','invalid','denied','empty-other','empty','edit','missing','ranked','other','unverified','partial']) {
  loadPinyinPriors([['bei','北','被'],['jing','京','惊'],['xi','西','喜'],['zhan',mode==='unverified'?'战':'站','展']]);
  let firstTail=true;
  const ime=new NativePinyin('native:continuation',async frame=>{
    const {request,command}=JSON.parse(frame),input=command.request.raw;
    if(input==='jingxizhan' && firstTail) {
      firstTail=false;
      if(mode==='error')throw Error('offline');
      if(['invalid','denied','empty','empty-other'].includes(mode)) {
        const reply={generation:'1',revision:'1',status:mode==='denied'?'unavailable':null,candidates:[]};
        return JSON.stringify({ok:true,response:JSON.stringify({request:mode==='invalid'?'stale':request,events:[{event:'text_candidates',reply}]})});
      }
    }
    const rows=input==='beijingxizhan' ? [['北京西站',input.length-(mode==='partial'?1:0)],['北',3],['被',3]] :
      input==='jing' ? [['京',4]] :
      [['惊喜展',input.length],...(mode==='ranked'?[['京西站',input.length]]:[])];
    const candidates=rows.map(([text,consume_end],i)=>({id:String(i+1),text,consume_end}));
    const reply={generation:'1',revision:'1',status:null,candidates};
    return JSON.stringify({ok:true,response:JSON.stringify({request,events:[{event:'text_candidates',reply}]})});
  },false,pinyinComplete);
  let page=await ime.request('t9_encoding','beijingxizhan');
  const selected=(mode==='other'||mode==='empty-other')?'被':'北';const at=page.candidates.indexOf(selected);assert.ok(at>=0);
  assert.equal((await ime.request('select_absolute',at+'@'+page.revision)).commit,selected);
  page=await ime.request('ack');assert.equal(page.input,'jingxizhan');
  assert.equal(page.commit,'');
  if(['error','invalid','denied','empty-other'].includes(mode)) {
    assert.deepEqual(page.candidates,[],mode);
    assert.equal((await ime.request('t9_encoding','jingxizhan')).candidates[0],'惊喜展');
    loadPinyinPriors([]);continue;
  }
  const expected=['edit','missing','ranked','empty'].includes(mode)?'京西站':'惊喜展';
  assert.equal(page.candidates[0],expected,mode);
  assert.equal(page.candidates.filter(x=>x===expected).length,1);
  page=await ime.request('filter_spelling',page.revision+'@jing');
  assert.equal(page.input,'jingxizhan');assert.equal(page.candidates[0],'京');assert.ok(page.candidates.every(x=>x.length===1));
  page=await ime.request('filter_spelling',page.revision+'@');
  assert.equal(page.input,'jingxizhan');assert.equal(page.commit,'');
  assert.equal(page.candidates[0],expected,mode+' after clearing filter');
  assert.equal(page.candidates.filter(x=>x===expected).length,1);
  if(mode==='edit') {
    await ime.request('key','65288');
    page=await ime.request('key','110');assert.equal(page.input,'jingxizhan');
    page=await ime.request('filter_spelling',page.revision+'@jing');
    page=await ime.request('filter_spelling',page.revision+'@');
    assert.equal(page.candidates[0],'惊喜展');assert.ok(!page.candidates.includes('京西站'));
    loadPinyinPriors([]);continue;
  }
  assert.equal((await ime.request('confirm')).commit,expected);
  assert.equal((await ime.request('ack')).input,'');
  assert.equal((await ime.request('t9_encoding','jingxizhan')).candidates[0],'惊喜展');
  loadPinyinPriors([]);
}
// Explicit initial expansion must consume the typed initial, not the completed spelling.
for (const [input, path, tail] of [['bjhai','bu','jhai'],["b'jhai",'bu','jhai'],['bjhai',"bu'jia",'hai'],['zhg','zhong','g']]) {
  const ime = new NativePinyin('native:initial', async frame => {
    const {request,command}=JSON.parse(frame), raw=command.request.raw;
    const candidates=[{id:'1',text:raw.includes("'")?'不假':'不',consume_end:raw.length}];
    const reply={generation:'1',revision:'1',status:null,candidates};
    return JSON.stringify({ok:true,response:JSON.stringify({request,events:[{event:'text_candidates',reply}]})});
  },false,pinyinComplete);
  let state; for(const c of input) state=await ime.request('key',String(c.charCodeAt(0)));
  assert.equal(pinyinRemainder(input,path,true),tail);
  assert.equal(pinyinRemainder(input,path),null);
  assert.ok(pinyinBoundaries(input,true).includes(path.split("'")[0]));
  state=await ime.request('filter_spelling',`${state.revision}@${path}`);
  assert.equal(state.input,input);
  await ime.request('confirm'); assert.equal((await ime.request('ack')).input,tail);
}
for(const input of ['ba','ban','bai']) assert.equal(pinyinRemainder(input,'bu',true),null);
// A phrase-only page must still offer a selectable initial without consuming the tail.
for (const [input, first, tail] of [['bjhai','不','jhai'],['zhg','这','g'],["b'jhai",'不','jhai']]) {
  const ime = new NativePinyin('native:single', async frame => {
    const {request,command}=JSON.parse(frame), raw=command.request.raw;
    const candidates=[{id:'1',text:'北京',consume_end:raw.length}];
    const reply={generation:'1',revision:'1',status:null,candidates};
    return JSON.stringify({ok:true,response:JSON.stringify({request,events:[{event:'text_candidates',reply}]})});
  },false,pinyinComplete);
  let state; for(const c of input) state=await ime.request('key',String(c.charCodeAt(0)));
  assert.equal(state.candidates[0],'北京');
  const idx=state.candidates.indexOf(first); assert.ok(idx>0,input);
  assert.equal((await ime.request('select_absolute',`${idx}@${state.revision}`)).commit,first);
  assert.equal((await ime.request('ack')).input,tail);
}
// Device-shaped full-spelling menus: preserve native consumption on partial picks.
for (const [raw, leader, other, prefixes] of [
  ['woxiangqubeijing', '我想去北京', '我想去背景', [['我想', 7]]],
  ['woxiangqubeijing', '我想去北京', '我想去背景', [['我想去', 9], ['我想', 7]]],
  ['jintiantianqihenhao', '今天天气很好', '今天天启很好', [['今天天气', 'jintiantianqi'.length], ['今天', 7]]]
]) {
  for (const [slot, [word, end]] of prefixes.entries()) {
    const ime = new NativePinyin('native:prefix', async frame => {
      const {request, command} = JSON.parse(frame);
      const candidates = command.request.raw === raw ? [[leader, raw.length], [other, raw.length], ...prefixes.slice().reverse()]
        .map(([text, consume_end], index) => ({text, consume_end, id: String(index + 1)})) : [];
      const reply = {generation: '1', revision: '1', status: null, candidates};
      return JSON.stringify({ok: true, response: JSON.stringify({request, events: [{event: 'text_candidates', reply}]})});
    }, false, pinyinComplete);
    let page;
    for (const ch of raw) page = await ime.request('key', String(ch.charCodeAt(0)));
    // Both complete sentences precede the descending partial choices.
    assert.deepEqual(page.candidates, [leader, other, ...prefixes.map(([text]) => text)]);
    const pick = await ime.request('select_absolute', `${slot + 2}@${page.revision}`);
    assert.equal(pick.commit, word); assert.equal(pick.input, raw);
    assert.equal((await ime.request('ack')).input, raw.slice(end));
  }
}

// Replay independent prefix hits without issuing extra decoder requests.
for (const [raw, prefix, word, tail, leader, alternate, clipped] of [
  ['woxiangqubeijing', 'woxiangqu', '我想去', 'beijing', '我想去北京', '我想去背景', '我想去北'],
  ['jintiantianqihenhao', 'jintiantianqi', '今天天气', 'henhao', '今天天气很好', '今天天启很好', '今天天气很']
]) {
  let calls = 0;
  const ime = new NativePinyin('native:previous', async frame => {
    const {request, command} = JSON.parse(frame); const input = command.request.raw; calls++;
    const values = input === prefix ? [[word, prefix.length]] : input === raw ?
      [[leader, raw.length], [alternate, raw.length], [clipped, raw.length - tail.slice(3).length]] : [];
    const candidates = values.map(([text, consume_end], i) => ({text, consume_end, id: String(i+1)}));
    const reply = {generation: '1', revision: '1', status: null, candidates};
    return JSON.stringify({ok:true, response:JSON.stringify({request, events:[{event:'text_candidates', reply}]})});
  }, false, pinyinComplete);
  let page;
  for (const ch of raw) page = await ime.request('key', String(ch.charCodeAt(0)));
  assert.equal(calls, raw.length);
  // A recalled prefix remains selectable after the longer native fragment.
  assert.deepEqual(page.candidates, [leader, alternate, clipped, word]);
  assert.equal((await ime.request('select_absolute', `3@${page.revision}`)).commit, word);
  assert.equal((await ime.request('ack')).input, tail);
  await ime.request('clear');
  assert.deepEqual((await ime.request('t9_encoding', raw)).candidates, [leader, alternate, clipped]);
}
// Leave an invalid boundary, a non-prefix and a literal alternative in place.
for (const [word, end] of [['今天天气', 12], ['金甜甜', 11], ['今天天气', 19]]) {
  const raw = 'jintiantianqihenhao';
  const texts = ['今天天气很好', '今天天启很好', word];
  const ime = new NativePinyin('native:guard', async frame => {
    const {request} = JSON.parse(frame);
    const candidates = texts.map((text, i) => ({text, consume_end: i === 2 ? end : raw.length, id: String(i + 1)}));
    const reply = {generation: '1', revision: '1', status: null, candidates};
    return JSON.stringify({ok: true, response: JSON.stringify({request, events: [{event: 'text_candidates', reply}]})});
  }, false, pinyinComplete);
  assert.deepEqual((await ime.request('t9_encoding', raw)).candidates, texts);
}
assert.equal(confirmedPinyinPrefix('nihaon', 'n'), 'nihao');
assert.equal(confirmedPinyinPrefix("ni'hao'n", 'n'), "ni'hao");
assert.equal(confirmedPinyinPrefix('nidehao', "d'e'hao"), 'ni');
assert.equal(confirmedPinyinPrefix('nihao', 'xiao'), '');
assert.equal(confirmedPinyinPrefix('nihao', "ni'hao"), '');
assert.equal(confirmedPinyinPrefix('nihao', ''), 'nihao');
for (const spelling of ['dehao', "d'e'hao"]) {
  const queries = [];
  const ime = new NativePinyin('native:fallback', async frame => {
    const { request, command } = JSON.parse(frame);
    const raw = command.request.raw;
    queries.push(raw);
    const candidates = raw === 'd' ? [{ id: '1', text: '大', consume_end: 1 }] :
      raw === "e'hao" ? [{ id: '2', text: '额', consume_end: 1 }] :
      [{ id: '3', text: '的', consume_end: raw.length }];
    const reply = { generation: '1', revision: '1', status: null, candidates };
    return JSON.stringify({ ok: true, response: JSON.stringify({ request, events: [{ event: 'text_candidates', reply }] }) });
  }, false, pinyinComplete);
  let state;
  for (const ch of spelling) state = await ime.request('key', String(ch.charCodeAt(0)));
  state = await ime.request('filter_spelling', `${state.revision}@d'e`);
  assert.deepEqual(queries.slice(-2), ["d'e", 'd']);
  assert.equal(state.candidates[0], '大');
  assert.ok(state.candidates.every(word => word.length === 1));
  const pending = await ime.request('select_absolute', `0@${state.revision}`);
  assert.equal(pending.input, spelling);
  assert.equal(pending.commit, '大');
  const acknowledged = await ime.request('ack');
  assert.equal(acknowledged.input, "e'hao");
  assert.equal(confirmedPinyinPrefix(pending.input, acknowledged.input), 'd');
  assert.equal((await ime.request('confirm')).commit, '额');
  assert.equal((await ime.request('ack')).input, 'hao');
}

for (const spelling of ['dehao', "d'e'hao"]) {
  const ime = new NativePinyin('native:rail', async frame => {
    const { request, command } = JSON.parse(frame);
    const raw = command.request.raw;
    const candidates = raw === "d'e" ? [
      { id: '1', text: '的', consume_end: 3 }, { id: '2', text: '大额', consume_end: 3 },
      { id: '3', text: '大鹅', consume_end: 1 }] : [{ id: '4', text: '好', consume_end: raw.length }];
    const reply = { generation: '1', revision: '1', status: null, candidates };
    return JSON.stringify({ ok: true, response: JSON.stringify({ request, events: [{ event: 'text_candidates', reply }] }) });
  }, false, pinyinComplete);
  let state;
  for (const ch of spelling) state = await ime.request('key', String(ch.charCodeAt(0)));
  const rev = state.revision;
  await assert.rejects(ime.request('filter_spelling', `${rev}@hao`));
  state = await ime.request('filter_spelling', `${rev}@d'e`);
  assert.equal(state.input, spelling);
  assert.deepEqual(state.candidates, ['大额']);
  await assert.rejects(ime.request('select_absolute', `0@${rev}`));
  assert.equal((await ime.request('confirm')).commit, '大额');
  assert.equal((await ime.request('ack')).input, 'hao');
}

for (const reversed of [false, true]) {
  const partial = [{ id: '19', text: '你好', consume_end: 3 }, { id: '14', text: '你好', consume_end: 5 }];
  if (reversed) partial.reverse();
  const native = [{ id: '1', text: '你好唔', consume_end: 6 }, { id: '5', text: '你哈on', consume_end: 6 },
    ...partial, { id: '21', text: '中文App', consume_end: 6 }];
  assert.deepEqual(selectionRows('nihaon', native, pinyinComplete).map(r => r.id), ['14', '1', '21']);
  const ime = new NativePinyin('native:1', async frame => {
    const { request, command } = JSON.parse(frame);
    const candidates = command.request.raw === 'nihaon' ? native : [];
    const reply = { generation: '1', revision: '1', status: null, candidates };
    return JSON.stringify({ ok: true, response: JSON.stringify({ request, events: [{ event: 'text_candidates', reply }] }) });
  }, false, pinyinComplete);
  for (const c of 'nihaon') await ime.request('key', String(c.charCodeAt(0)));
  assert.equal((await ime.request('key', '32')).commit, '你好');
  assert.equal((await ime.request('ack')).input, 'n');
}

for (const learning of [true, false]) {
  const queries = [];
  const ime = new NativePinyin('native:1', async frame => {
    const { request, command } = JSON.parse(frame);
    assert.equal(command.command, 'text_candidates');
    const { raw } = command.request;
    queries.push(command.request);
    const candidates = raw === 'nihao' ? [
      { id: '77', text: '你好', consume_end: 5 },
      { id: '88', text: '你', consume_end: 2 }
    ] : [{ id: '90', text: '好', consume_end: raw.length }];
    const reply = { generation: '1', revision: '1', status: null, candidates };
    return JSON.stringify({ok:true, response: JSON.stringify({request,events:[{event:'text_candidates',reply}]})});
  }, learning, pinyinComplete);
  let state;
  for (const c of 'nihao') state = await ime.request('key', String(c.charCodeAt(0)));
  assert.equal(state.input, 'nihao');
  assert.equal(state.preedit, 'ni hao');
  assert.equal(queries.at(-1).raw, 'nihao');
  assert.deepEqual(state.candidates, ['你好', '你']);
  await assert.rejects(ime.request('select_absolute', `1@${state.revision - 1}`));
  state = await ime.request('select_absolute', `1@${state.revision}`);
  assert.equal(state.commit, '你');
  assert.equal((await ime.request('state')).commit, '你');
  await assert.rejects(ime.request('key', '32'));
  assert.equal(queries.length, 5);
  state = await ime.request('ack');
  assert.equal(state.input, 'hao');
  assert.equal(queries.at(-1).context, learning ? '你' : '');
  assert.equal((await ime.request('key', '32')).commit, '好');
  assert.equal((await ime.request('ack')).input, '');
  await assert.rejects(ime.request('ack'));
  for (const [raw, preedit] of [["xi'an", "xi'an"], ["nihao'", "ni hao'"], ['nih', 'ni h'],
    ['zh', 'zh'], ['zhongguoren', 'zhong guo ren'], ['fangan', 'fang an'], ['xian', 'xian']]) {
    await ime.request('clear');
    for (const c of raw) state = await ime.request('key', String(c.charCodeAt(0)));
    assert.equal(state.input, raw);
    assert.equal(state.preedit, preedit);
    assert.equal(queries.at(-1).raw, raw);
  }
}
const broken = new NativePinyin('native:2', async () => '{"ok":false}', false, pinyinComplete);
await assert.rejects(broken.request('key', '110'));
assert.equal((await broken.request('state')).input, '');
// Regression: default simplified/common candidates lead, rare rows stay
// selectable, encoding/partial consumption and abbreviation order unchanged.
// Priors are the same group shape the shipped index loads (see stage script).
const rows = words => words.map((text, i) => ({ text, consume_end: 1, id: String(i) }));
loadPinyinPriors([
  ['l', '了', '来', '里', '两'],
  ['li', '里', '力', '理', '李', '丽'],
  ['ling', '令', '灵', '领'],
  [':nh', '你好']
]);
// Single initial previously returned ranked untouched: rare native leader
// kept the default away from space; the staged prior now leads instead.
assert.deepEqual(selectionRows('l', rows(['啦', '老', '两', '里', '来', '了']), pinyinComplete).map(r => r.text),
  ['两', '里', '来', '了', '啦', '老']);
// A native leader already inside the prior block keeps first place.
assert.deepEqual(selectionRows('l', rows(['两', '啦', '里', '了']), pinyinComplete).map(r => r.text),
  ['两', '里', '了', '来', '啦']);
// Missing prior singles are injected with full consumption, not dropped.
assert.deepEqual(selectionRows('l', rows(['啦']), pinyinComplete).map(r => r.text),
  ['了', '来', '里', '两', '啦']);
assert.ok(selectionRows('l', rows(['啦']), pinyinComplete).every(r => r.consume_end === 1));
// Exact syllable: common block leads, rare native rows remain selectable.
assert.deepEqual(selectionRows('li', rows(['丽', '䁖', '㑩', '俐']), pinyinComplete).map(r => r.text),
  ['里', '力', '理', '李', '丽', '䁖', '㑩', '俐']);
// Partial-consumption rows are never promoted over the full boundary:
// injected full-consumption priors lead, partial 里/冷 stay selectable.
const partial = [
  { text: '里', consume_end: 1 }, { text: '冷', consume_end: 1 }, { text: '丽', consume_end: 2 }
];
assert.deepEqual(selectionRows('li', partial, pinyinComplete).map(r => r.text),
  ['力', '理', '李', '丽', '里', '冷']);
// Same label at partial and full boundaries is displayed once with the full
// boundary, regardless of native order. A lone partial row stays partial.
for (const ordered of [
  [{ text: '里', consume_end: 1 }, { text: '里', consume_end: 2 }],
  [{ text: '里', consume_end: 2 }, { text: '里', consume_end: 1 }]
]) {
  const deduped = selectionRows('li', ordered, pinyinComplete).filter(r => r.text === '里');
  assert.deepEqual(deduped, [{ text: '里', consume_end: 2 }]);
}
assert.deepEqual(selectionRows('li', [{ text: '里', consume_end: 1 }], pinyinComplete)
  .filter(r => r.text === '里'), [{ text: '里', consume_end: 1 }]);
// An incomplete extra tail is never promoted to a full prior spelling.
assert.deepEqual(selectionRows('liq', [{ text: '里', consume_end: 2 }], pinyinComplete)
  .filter(r => r.text === '里'), [{ text: '里', consume_end: 2 }]);
// Abbreviation rescue keeps its first-page guard: pos < 6 is untouched.
assert.deepEqual(spellingRows('nh', rows(['你会', '内涵', '你好']), r => r.text, pinyinComplete).map(r => r.text),
  ['你会', '内涵', '你好']);
loadPinyinPriors([]);
// The release index does not include consonant-only keys.
const singles = selectionRows('l', rows(['裡', '䁖', '来']), pinyinComplete).map(r => r.text);
assert.equal(singles[0], '来');
assert.ok(singles.indexOf('里') < singles.indexOf('裡'));
assert.deepEqual(singles.slice(-2), ['裡', '䁖']);
// Whole-word homophones have no single-syllable prior, so exact-syllable
// correction never reordered them: common words sank behind rare native
// rows. Compositional per-syllable priors now rank the whole-spelling
// rows behind the native leader; partial rows keep their exact slots.
loadPinyinPriors([
  ['shi', '时', '是', '世', '事', '实', '什', '石', '市'],
  ['jian', '见', '间', '件', '建', '简', '检', '健', '肩'],
  ['ni', '你', '您', '泥', '逆', '尼', '拟', '昵', '溺'],
  ['hao', '好', '号', '耗', '毫', '嚎', '貉', '壕', '灏']
]);
{
  // A conflict in protected slot two must also veto reordering slots four and five.
  const words = ['您好时','你好时','泥好时','拟好时','逆好时'];
  const rank = rows => spellingRows('nihaoshi', rows, word => word, pinyinComplete);
  assert.deepEqual(rank(words),words);
  const consistent = ['你好时','您好时',...words.slice(2)];
  assert.deepEqual(rank(consistent),[...consistent.slice(0,3),'逆好时','拟好时']);
}
{
  const native = ['时间', '试讲', '石匠', '事件', '实践', '世间'].map((text, i) => ({ text, id: String(i) }));
  const ranked = spellingRows('shijian', native, r => r.text, pinyinComplete).map(r => r.text);
  assert.equal(ranked[0], '时间', 'native leader stays first');
  for (const common of ['事件', '实践', '世间']) {
    for (const rare of ['试讲', '石匠']) assert.ok(ranked.indexOf(common) < ranked.indexOf(rare), common + ' must precede ' + rare + ': ' + ranked.join(','));
  }
}
{
  const native = ['你好', '拟好', '泥好', '逆好'].map((text, i) => ({ text, consume_end: 5, id: String(i) }));
  assert.deepEqual(selectionRows('nihao', native, pinyinComplete).map(r => r.text),
    ['你好', '泥好', '逆好', '拟好']);
}
// A partial-consumption row is never displaced by the whole-word ranking.
{
  const native = [
    { text: '时间', consume_end: 7 }, { text: '实', consume_end: 3 },
    { text: '试讲', consume_end: 7 }, { text: '事件', consume_end: 7 }
  ];
  assert.deepEqual(spellingRows('shijian', native, r => r.text, pinyinComplete, r => r.consume_end).map(r => r.text),
    ['时间', '实', '事件', '试讲']);
}
{
  const input = Array.from({length:128}, (_,id) => ({id,text:'试讲',consume_end:id%5===1?3:7}));
  input[0].text='时间'; input[127].text='事件';
  const ranked = spellingRows('shijian',Object.freeze(input),r=>r.text,pinyinComplete,r=>r.consume_end);
  assert.equal(ranked[0],input[0]); assert.equal(ranked[2],input[127]);
  for(let i=1;i<input.length;i+=5) assert.equal(ranked[i],input[i]);
  assert.deepEqual(ranked.filter(r=>r.text==='试讲' && r.consume_end===7),input.filter(r=>r.text==='试讲' && r.consume_end===7));
}
// A staged whole-spelling prior outranks the compositional fallback and
// never leaks into the single-syllable injection path.
loadPinyinPriors([
  ['shi', '时', '是', '世', '事', '实', '什', '石', '市'],
  ['jian', '见', '间', '件', '建', '简', '检', '健', '肩'],
  ['shijian', '时间', '世间']
]);
{
  const native = ['时间', '事件', '试讲', '世间'].map((text, i) => ({ text, id: String(i) }));
  assert.deepEqual(spellingRows('shijian', native, r => r.text, pinyinComplete).map(r => r.text),
    ['时间', '世间', '事件', '试讲']);
  assert.ok(!selectionRows('shi', rows(['是']), pinyinComplete).some(r => r.text === '时间'));
}
loadPinyinPriors([]);
// Real frontend path (key -> selectionRows -> select by displayed index ->
// ack) against a simulated native backend. Intermediates use a harmless
// single-char fallback; complete raws/remainders come from the table.
// Invariants are generic, not per-case branches in production logic:
// native rows that fit the spelling keep their order and boundaries,
// oversized rows for an exact syllable sink but stay selectable, and
// selecting a displayed index commits exactly that row's text, leaving
// raw minus its consume_end (never the display split) as the remainder.
function frontend(candidatesByRaw) {
  const queries = [];
  const ime = new NativePinyin('native:frontend', async frame => {
    const { request, command } = JSON.parse(frame);
    assert.equal(command.command, 'text_candidates');
    const { raw } = command.request;
    queries.push(raw);
    const source = candidatesByRaw[raw] || [['一', raw.length]];
    const candidates = source.map(([text, consume_end], i) => ({ id: String(i + 1), text, consume_end }));
    const reply = { generation: '1', revision: '1', status: null, candidates };
    return JSON.stringify({ ok: true, response: JSON.stringify({ request, events: [{ event: 'text_candidates', reply }] }) });
  }, false, pinyinComplete);
  return { ime, queries };
}
async function typeRaw(ime, raw) {
  let state;
  for (const c of raw) state = await ime.request('key', String(c.charCodeAt(0)));
  assert.equal(state.input, raw);
  return state;
}
async function selectText(ime, state, text, remainder) {
  const index = state.candidates.indexOf(text);
  assert.ok(index >= 0, text + ' missing from displayed: ' + state.candidates.join(','));
  const picked = await ime.request('select_absolute', `${index}@${state.revision}`);
  assert.equal(picked.commit, text);
  assert.deepEqual(picked.candidates, []);
  const next = await ime.request('ack');
  assert.equal(next.commit, '');
  assert.equal(next.input, remainder);
  return next;
}
// Abbreviation cross-word: tm+lg, jt+hj, sy+wm. Full phrases keep every
// partial row; the partial pick re-queries exactly the unconsumed tail.
for (const c of [
  { raw: 'tmlg', full: '他们两个', head: '他', part: '他们', rest: 'lg', restFull: '两个', restHead: '两' },
  { raw: 'jthj', full: '今天回家', head: '今', part: '今天', rest: 'hj', restFull: '回家', restHead: '回' },
  { raw: 'sywm', full: '所以我们', head: '所', part: '所以', rest: 'wm', restFull: '我们', restHead: '我' }
]) {
  const table = {
    [c.raw]: [[c.full, c.raw.length], [c.head, 1], [c.part, 2]],
    [c.rest]: [[c.restFull, c.rest.length], [c.restHead, 1]]
  };
  let f = frontend(table);
  let s = await typeRaw(f.ime, c.raw);
  assert.equal(f.queries.at(-1), c.raw);
  assert.deepEqual(s.candidates, [c.full, c.head, c.part]);
  s = await selectText(f.ime, s, c.part, c.rest);
  assert.equal(f.queries.at(-1), c.rest);
  assert.deepEqual(s.candidates, [c.restFull, c.restHead]);
  s = await selectText(f.ime, s, c.restFull, '');
  f = frontend(table);
  s = await typeRaw(f.ime, c.raw);
  s = await selectText(f.ime, s, c.full, '');
}
// Multi-syllable: a mid boundary (中国, consume 8 of 11) leaves 'ren'.
{
  const table = {
    zhongguoren: [['中', 5], ['中国', 8], ['中国人', 11]],
    ren: [['人', 3], ['仁', 3]]
  };
  let f = frontend(table);
  let s = await typeRaw(f.ime, 'zhongguoren');
  assert.deepEqual(s.candidates, ['中', '中国', '中国人']);
  s = await selectText(f.ime, s, '中国', 'ren');
  assert.deepEqual(s.candidates, ['人', '仁']);
  s = await selectText(f.ime, s, '人', '');
  f = frontend(table);
  s = await typeRaw(f.ime, 'zhongguoren');
  s = await selectText(f.ime, s, '中国人', '');
}
// Ambiguous split: display is fang an, but 饭 consumes fan (3). The
// remainder must follow consume_end, not the display split ('gan').
{
  const table = {
    fangan: [['方案', 6], ['饭', 3], ['方', 4]],
    gan: [['干', 3], ['感', 3]]
  };
  let f = frontend(table);
  let s = await typeRaw(f.ime, 'fangan');
  assert.equal(s.preedit, 'fang an');
  assert.deepEqual(s.candidates, ['方案', '饭', '方']);
  s = await selectText(f.ime, s, '饭', 'gan');
  assert.deepEqual(s.candidates, ['干', '感']);
  s = await selectText(f.ime, s, '干', '');
  f = frontend(table);
  s = await typeRaw(f.ime, 'fangan');
  s = await selectText(f.ime, s, '方案', '');
}
// Exact-syllable ambiguity (xian vs xi+an): the two-char 西安 row sinks
// behind single-char rows but is still committed by its displayed index,
// while 西 keeps its partial boundary and leaves 'an'.
{
  const table = {
    xian: [['西安', 4], ['先', 4], ['西', 2]],
    an: [['安', 2], ['按', 2]]
  };
  let f = frontend(table);
  let s = await typeRaw(f.ime, 'xian');
  assert.deepEqual(s.candidates, ['先', '西', '西安']);
  s = await selectText(f.ime, s, '西安', '');
  f = frontend(table);
  s = await typeRaw(f.ime, 'xian');
  s = await selectText(f.ime, s, '西', 'an');
  assert.deepEqual(s.candidates, ['安', '按']);
  s = await selectText(f.ime, s, '安', '');
}
// Exact syllable with a multi-char native row: 上海 sinks behind the
// single-char shai rows yet commits fully from its displayed slot.
{
  const f = frontend({ shai: [['上海', 4], ['晒', 4], ['筛', 4]] });
  let s = await typeRaw(f.ime, 'shai');
  assert.deepEqual(s.candidates, ['晒', '筛', '上海']);
  s = await selectText(f.ime, s, '上海', '');
}
// Expand only decoder-attested first syllables, including alternate cuts.
loadPinyinPriors([['fan', '饭', '反'], ['fang', '方', '放'], ['ni', '你', '拟']]);
const cuts = selectionRows('fangan', [
  { text: '方案', consume_end: 6 }, { text: '饭', consume_end: 3 }, { text: '方', consume_end: 4 }
], pinyinComplete);
assert.deepEqual(cuts.slice(3), [{ text: '放', consume_end: 4 }, { text: '反', consume_end: 3 }]);
assert.deepEqual(selectionRows('nih', [{ text: '你', consume_end: 2 }], pinyinComplete).at(-1),
  { text: '拟', consume_end: 2 });
assert.equal(selectionRows('fangan', [{ text: '方', consume_end: 4 }], pinyinComplete).some(r => r.text === '反'), false);
assert.deepEqual(spellingRows('nihm', ['你好吗吗', '你好吗'], x => x, pinyinComplete), ['你好吗', '你好吗吗']);
for (const [pick, rest] of [['反', 'gan'], ['放', 'an']]) {
  const { ime } = frontend({ fangan: [['方案', 6], ['饭', 3], ['方', 4]] });
  await selectText(ime, await typeRaw(ime, 'fangan'), pick, rest);
}
loadPinyinPriors([]);
console.log('Native pinyin selection, pending write, context and partial consumption PASS');
console.log('Default simplified/common pinyin candidate regression PASS');
console.log('Cross-word and ambiguous-syllable frontend boundary PASS');

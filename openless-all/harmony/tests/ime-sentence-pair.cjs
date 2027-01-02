const assert = require("node:assert/strict");
const { sentenceGroups } = require("../entry/src/main/ets/inputmethod/NativePinyin.ts");
const text = row => row.text;
const raw = "wzaibmendengni";
const rows = ["我在部门等你", "我在北门等你", "我在", "我在部门等你们", "我", raw].map((text, id) =>
  ({ text, id, consume_end: id === 2 ? 4 : id === 4 ? 1 : raw.length }));
const order = (list, n) => sentenceGroups(list, text, false, n, row => row.consume_end);
const sorted = order(rows, raw.length);
assert.deepEqual(sorted.map(x => x.id), [0, 1, 3, 2, 4, 5]);
for (const row of rows) assert.equal(sorted.find(x => x.id === row.id), row);
assert.equal(raw.slice(sorted[3].consume_end), "bmendengni");
assert.deepEqual(order(sorted, raw.length), sorted);
assert.equal(sentenceGroups(rows, text)[1], rows[3]);
for (const index of [0, 1]) for (const end of [undefined, 4]) {
  const copy = rows.slice(); copy[index] = { ...copy[index], consume_end: end };
  assert.equal(order(copy, raw.length)[1], rows[3]);
}
console.log("PASS sentence pair, partial selection, missing boundaries and stable identities");
const { sentencePage } = require("../entry/src/main/ets/inputmethod/NativePinyin.ts");
const draft = "woxiangqubeijing";
const menu = [["我想去北京",16],["我想去",9],["我想",7],["我向",7],["我想去背景",16],
  ["我向去北京",16],["我想去被禁",15],["我想去北进",15],["我想去呗",12],[draft,16]].map(([text,consume_end],id)=>({text,consume_end,id}));
const group = order(menu, draft.length);
const page = sentencePage(menu, group, text, draft.length, x=>x.consume_end);
assert.deepEqual(page.slice(0,6).map(text), ["我想去北京","我想去背景","我向去北京","我想去","我想","我向"]);
assert.deepEqual(page.slice(6,8).map(text), ["我想去被禁","我想去北进"]);
assert.equal(draft.slice(page[3].consume_end), "beijing");
assert.equal(draft.slice(page[4].consume_end), "qubeijing");
assert.equal(page[9],menu[9]);
assert.equal(new Set(page).size,menu.length);
for (const row of menu) assert.ok(page.includes(row));
assert.equal(sentencePage(menu,group,text,draft.length,x=>x.id===6?undefined:x.consume_end),group);
assert.equal(sentencePage(menu,group,text,draft.length,()=>draft.length),group);
console.log("PASS actor page full grants, prefix tails, overflow and missing spans");
// A shorter homophone is a valid correction, not an unfinished long row.
const correction = group.slice();
correction[4] = { text: "我想去北", consume_end: 12, id: 17 };
correction[3] = { text: "我想去背", consume_end: 12, id: 18 };
const withCorrection = correction.slice().sort((a,b)=>a.id-b.id);
assert.equal(sentencePage(withCorrection, correction, text, draft.length, x=>x.consume_end), correction);
const meal = "wfxiangcniurmian";
const pairs = ["晚饭想吃牛肉面","午饭想吃牛肉面","晚饭","午饭","违法","无法",
  "违法乡村牛肉米啊","违法相处牛肉米啊","违法相册牛肉米啊","违法相差牛肉米啊",meal]
  .map((text,id)=>({text,id,consume_end:id<2||id===10?16:id<6?2:15}));
const sortedPair = order(pairs,meal.length);
const showPair = end => sentencePage(pairs,sortedPair,text,meal.length,end);
const displayed = showPair(x=>x.consume_end);
assert.deepEqual(displayed.slice(0,6),pairs.slice(0,6));
assert.equal(meal.slice(displayed[3].consume_end),"xiangcniurmian");
assert.equal(new Set(displayed).size,pairs.length);
for(const row of pairs) assert.ok(displayed.includes(row));
assert.equal(displayed[10],pairs[10]);
for(const end of [undefined,3]) assert.equal(showPair(x=>x.id===3?end:x.consume_end),sortedPair);
assert.equal(showPair(x=>x.id===6?16:x.consume_end),sortedPair);
const buy = "ndanmyiggaizma";
const verbs = ["能单买一个盖子吗","能单买","男单","女单","内丹","能",
  "男单每一个该怎么","女单每一个该怎么","内丹每一个该怎么","内胆每一个该怎么","浓淡每一个该怎么",buy]
  .map((text,id)=>({text,id,consume_end:id===0||id===11?14:id===1?5:id===5?1:id<6?4:13}));
const vg = order(verbs,buy.length);
const vp = sentencePage(verbs,vg,text,buy.length,x=>x.consume_end);
assert.deepEqual(vp.slice(0,6),verbs.slice(0,6));
assert.equal(buy.slice(vp[1].consume_end),"yiggaizma");
assert.equal(buy.slice(vp[5].consume_end),"danmyiggaizma");
assert.equal(new Set(vp).size,verbs.length);
assert.equal(vp[11],verbs[11]);
assert.equal(sentencePage(verbs,vg,text,buy.length,x=>x.id===1?undefined:x.consume_end),vg);
const navRaw = "dhxshyshifzhong";
const navRows = ["导航显示还要十分钟","导航显示","导航","动画","大会","动画宣誓仪式发展hon",
  "电话线属于十分钟后哦","动画巡视员十分钟后哦","大会巡视员十分钟后哦","电话巡视员十分钟后哦",navRaw]
  .map((text,id)=>({text,id,consume_end:[15,4,2,2,2,14,13,13,13,13,15][id]}));
const ng = order(navRows,15);
const navPage = consume => sentencePage(navRows,ng,text,15,consume);
const np = navPage(x=>x.consume_end);
assert.deepEqual(np.slice(0,6),navRows.slice(0,6));
assert.equal(np[5],ng[5]);
assert.equal(new Set(np).size,navRows.length);
assert.equal(navRaw.slice(np[1].consume_end),"hyshifzhong");
assert.equal(navRaw.slice(np[2].consume_end),"xshyshifzhong");
for(const end of [undefined,15]) assert.equal(navPage(x=>x.id===5?end:x.consume_end),ng);
assert.equal(navPage(x=>x.id===6?15:x.consume_end),ng);
// The fifth row is complete; retain it ahead of the short corrections.
const navAlt = navRows.map(x=>x.id===9?{...x,text:"动画显示还有十分钟",consume_end:15}:x);
const ag = order(navAlt,15);
assert.equal(ag[4],navAlt[9]);
const ap = sentencePage(navAlt,ag,text,15,x=>x.consume_end);
assert.deepEqual(ap.slice(0,6),[0,9,1,2,3,5].map(i=>navAlt[i]));
assert.equal(new Set(ap).size,navAlt.length);
assert.ok(navAlt.every(row=>ap.includes(row)));
assert.equal(ap[5],ag[5]);
assert.equal(ap[10],ag[10]);
assert.equal(sentencePage(navAlt,ag,text,15,x=>x.id===9?undefined:x.consume_end),ag);
assert.equal(sentencePage(navAlt,ag,text,15,x=>x.id===1?undefined:x.consume_end),ag);
const pot = ["锅里还剩点粥","锅里还剩","锅里","公里","管理","公里毫升嗲你最好哦",
  "管理毫升嗲你最好哦","鼓励毫升嗲你最好哦","更厉害省电州","更厉害省电周","glihshengdianzhou"]
  .map((text,id)=>({text,id,consume_end:[17,9,3,3,3,16,16,16,17,17,17][id]}));
const pg = order(pot,17);
const pp = sentencePage(pot,pg,text,17,x=>x.consume_end);
assert.deepEqual(pp.slice(0,6),[0,8,9,1,2,3].map(i=>pot[i]));
assert.equal(new Set(pp).size,pot.length);
assert.equal(pp[10],pot[10]);
assert.equal(pot[10].text.slice(pp[3].consume_end),"dianzhou");
assert.equal(pot[10].text.slice(pp[4].consume_end),"hshengdianzhou");
assert.equal(sentencePage(pot,pg,text,17,x=>x.id===5?undefined:x.consume_end),pg);
assert.equal(sentencePage(pot,pg,text,17,x=>x.id===5?17:x.consume_end),pg);
const near = ["附近有药店吗","附近","放进","罚金","奋进","附近也要嗲你们","附近也要嗲那么",
  "附近也要嗲农民","附近医药嗲你们","附近医药嗲那么","附","fjinyyaodianma"]
  .map((text,id)=>({text,id,consume_end:id===0||id===11?14:id<5?4:id===10?1:13}));
const gn=order(near,14);
const pn=sentencePage(near,gn,text,14,x=>x.consume_end);
assert.deepEqual(pn.slice(0,6),[0,1,2,3,4,10].map(i=>near[i]));
assert.equal(new Set(pn).size,near.length);
assert.equal(near[11].text.slice(pn[1].consume_end),"yyaodianma");
assert.equal(sentencePage(near,gn,text,14,x=>x.id===3?3:x.consume_end),gn);

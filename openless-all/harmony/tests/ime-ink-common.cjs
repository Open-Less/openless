const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { stripTypeScriptTypes } = require('node:module');
const base = __dirname + '/../entry/src/main/ets/';
const src = readFileSync(base + 'inputmethod/ImeInkTemplates.ets', 'utf8');
const pad = readFileSync(base + 'components/ime/ImeInk.ets', 'utf8');
const traces = {
  中: ['22 26 21 69','21 27 79 24 78 66','22 67 78 65','53 9 48 92'],
  天: ['24 21 73 17','12 48 87 45','51 19 46 61 33 79 11 91','49 46 65 70 87 88'],
  夫: ['23 32 73 28','12 52 89 47','50 9 46 61 29 80 10 91','47 51 65 74 88 89'],
  开: ['20 18 81 15','10 47 91 43','38 18 34 69 20 87','66 17 65 91'],
  井: ['19 32 80 29','9 59 89 55','39 11 34 70 19 90','68 9 65 89'],
  丰: ['20 25 77 22','22 45 74 42','9 65 87 61','51 7 49 92'],
  山: ['51 8 49 79','16 34 15 83 84 80','86 31 84 85'],
  小: ['51 8 50 86 39 80','29 37 18 61 10 68','69 34 89 62'],
  不: ['14 17 85 13','58 16 42 44 11 67','49 38 48 89','61 43 87 65'],
  午: ['34 9 15 41','30 25 76 22','11 54 91 50','51 25 49 90'],
};
(async () => {
  const { templateInkCandidates: match } = await import('data:text/javascript;base64,' + Buffer.from(stripTypeScriptTypes(src)).toString('base64'));
  let hits = 0, count = 0;
  for (const [glyph, paths] of Object.entries(traces)) {
    const rows = match(paths.map(path => path.match(/\d+ \d+/g).map(pair => {
      const [x,y] = pair.split(' ').map(Number); return {x:x/100,y:y/100};
    })));
    if (rows[0] === glyph) hits++; else console.log(glyph, rows);
    count += new Set(rows).size;
    assert.equal(new Set(rows).size, rows.length);
  }
  console.log({hits, count});
  assert.equal(hits, Object.keys(traces).length);
  const ms = key => Number(pad.match(new RegExp('const INK_SETTLE_' + key + 'MS = (\\d+)'))[1]);
  assert.ok(ms('') >= 1000 && ms('') <= 1100);
  assert.ok(ms('BASE_') + ms('STEP_') <= 700);
  const session = readFileSync(base + 'inputmethod/InputSession.ets', 'utf8');
  const region = (from, to) => session.slice(session.indexOf(from), session.indexOf(to, session.indexOf(from)));
  const readerSource = [region('function isInkPunctuation', 'interface LiveCapability'),
    'export class Reader {', region('private async inkReader', 'private canWriteInk'),
    region('private async inkCandidates', '/** HM-W3'), '}', src].join('\n');
  const { Reader } = await import('data:text/javascript;base64,' + Buffer.from(stripTypeScriptTypes(readerSource)).toString('base64'));
  const reader = new Reader();
  const strokes = [[{x:.2,y:.3},{x:.2,y:.7}],[{x:.2,y:.3},{x:.8,y:.3},{x:.8,y:.7}],
    [{x:.2,y:.7},{x:.8,y:.7}],[{x:.5,y:.1},{x:.5,y:.9}]];
  reader.nativeInkRows = async () => ['申','由'];
  reader.localLane = () => reader.localInference;
  reader.observedText = '前';
  let reordered;
  reader.localInference = { handwriting: async () => ['甲','申'],
    rerank: async (_, rows) => { reordered = rows.slice(); return rows.toReversed(); } };
  const live = await reader.inkReader(strokes);
  assert.deepEqual(live.slice(0,4), ['甲','申','由','中']);
  assert.ok(live.length <= 8);
  const offline = await reader.inkCandidates({strokes});
  assert.deepEqual(reordered, ['甲','申','由']);
  assert.deepEqual(offline.slice(0,4), ['由','申','甲','中']);
  const pool = Array.from('甲乙丙丁戊己庚辛壬癸子丑寅卯辰巳午未');
  reader.localInference.handwriting = async (_,limit) => pool.slice(0,limit);
  const more = await reader.inkCandidates({strokes});
  assert.deepEqual(reordered,pool.slice(0,8));
  assert.deepEqual(more.slice(0,8),pool.slice(0,8).reverse());
  assert.deepEqual(more.slice(8),pool.slice(8,16));
  assert.deepEqual(await reader.inkReader(strokes),pool.slice(0,8));
  reader.nativeInkRows = async () => [];
  reader.localInference = undefined;
  assert.equal((await reader.inkReader(strokes))[0], '中');
  assert.deepEqual(await reader.inkReader([]), []);
  const ui = readFileSync(base+'pages/InputMethodPanel.ets','utf8');
  const picker = ui.slice(ui.indexOf('  private inkBatch:'),ui.indexOf("  @LocalStorageProp('letterGestureMode')"));
  const impl=region('  replaceInk(text:', '  actorLiteral(');
  const env={}; const vm=require('node:vm');
  const keyboard=vm.runInNewContext(stripTypeScriptTypes(`class Keyboard { ${impl} } new Keyboard()`),env);
  const panel=vm.runInNewContext(stripTypeScriptTypes(`class Panel { ${picker} } new Panel()`),{session:keyboard});
  let apply, value='十'; panel.inkWords=['十','中'];panel.resetInkChoice();
  Object.assign(keyboard,{generation:1,inkAnchor:{generation:1,end:1,text:value,choices:panel.inkWords},canWriteInk:()=>true,perform:(_,fn)=>{apply=fn;}});
  const client={getTextIndexAtCursorSync:()=>1,getForwardSync:()=>value,selectByRangeSync(){},insertTextSync:t=>{value=t;}};
  panel.pickInk('中',1);assert.equal(panel.selectedInk,0);
  await apply({...client,getTextIndexAtCursorSync:()=>2});assert.equal(panel.selectedInk,0);
  await apply(client);assert.equal(panel.selectedInk,1);assert.equal(value,'中');
  panel.pickInk('十',0);await apply(client);panel.pickInk('中',1);panel.resetInkChoice();await apply(client);assert.equal(panel.selectedInk,0);
})();

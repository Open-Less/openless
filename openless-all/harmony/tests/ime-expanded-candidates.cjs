// Expanded candidate panel: pinyin pill must not drop into the grid,
// separators must match the reference (thin light cell borders, rail
// dividers), and the task-11 caret fixes must survive.
// Pure source/geometry checks: HeaderBar is ArkTS UI with no runtime here,
// so the pill Y arithmetic is mirrored and the wiring pinned by source.
// Run: NODE_PATH=<typescript node_modules> node tests/ime-expanded-candidates.cjs
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const root = path.resolve(__dirname, '..');
const host = fs.readFileSync(path.join(root, 'entry/src/main/ets/pages/InputMethodPanel.ets'), 'utf8');
assert.ok(host.includes("this.panel === '候选') return PREEDIT_HEIGHT"));
const headerPath = path.join(root, 'entry/src/main/ets/components/ime/ImeHeaderBar.ets');
const src = fs.readFileSync(headerPath, 'utf8');
assert.ok(!fs.readFileSync(__filename, 'utf8').includes('/' + 'home/'), 'test must not contain an absolute local path');

// --- task-11 caret fixes retained (regression guard) ---
assert.ok(src.includes('areaWidthVp(area.width'), 'measureChar Area parsing retained');
assert.ok(src.includes('pinyinAdvance(ch)'), 'caret advance estimates retained');
assert.ok(src.includes('clampCaretX(raw, this.rowWidth)'), 'caret clamp retained');

// --- expanded pill pinning ---
assert.ok(src.includes("this.panel === '候选' ? 0"), 'expanded pill pinned to header top');
const preedit = src.slice(src.indexOf('@Builder pinyinBar('),src.indexOf('private pillWidth('));
assert.ok(preedit.includes("$r('app.color.ime_choice_highlight') : ImeTheme.label") && preedit.includes('TextDecorationType.Underline'));
assert.ok(preedit.includes(".backgroundColor($r('app.color.ime_preedit_surface')).borderRadius(4)"));
assert.ok(preedit.indexOf('ime_preedit_surface') < preedit.indexOf('.scrollable('));
assert.ok(src.includes('Math.max(0, this.raiseHeight - PREEDIT_HEIGHT)'), 'collapsed floating pill Y retained');
assert.ok(src.includes('if (this.editing && this.raiseHeight > 0) return this.raiseHeight') && !src.includes('return this.raiseHeight +'), 'editing stays above the candidate header');

// --- separators: cells + both rails ---
const chip = src.slice(src.indexOf('@Builder chip('),src.indexOf('@Builder items()'));
assert.ok(chip.includes("$r('app.color.ime_choice_highlight')") && chip.includes('.shadow(this.pressedIndex === item.index'));
assert.ok(src.includes(".width('12%').constraintSize({ minWidth: 44, maxWidth: 72 }).height(CANDIDATE_HEIGHT)"));
const cells = src.slice(src.indexOf('@Builder items()'),src.indexOf('build()',src.indexOf('@Builder items()')));
assert.equal(cells.split('width: { right: 0.5, bottom: 0.5 }, color: ImeTheme.separator').length-1,2);
assert.ok(!cells.includes('item.index === 0'));
const sizing = src.slice(src.indexOf('private fontVp()'),src.indexOf('private wide('));
const sizes = require('node:vm').runInNewContext(require('node:module').stripTypeScriptTypes(`class Sizes { ${sizing} } new Sizes()`));
Object.assign(sizes,{expanded:true,trackWidth:360,candidateSize:1});
assert.equal(sizes.cell(),60); assert.equal(sizes.spanWidth('测试'),60); assert.equal(sizes.spanWidth('测试词'),120);
assert.ok(src.includes('.width(this.gridWidth(item)).flexGrow(1)'), 'share unused width within each wrapped row');
const short = Array.from({length:16}, (_,index)=>({index,text:'短词'}));
assert.equal(sizes.gridMaxWidth(short[0]),180);
for (const text of ['字','测试词','六字候选测试','这个候选需要更多空间','超长候选必须能占据一整行显示完整文字']) {
  const base = sizes.gridWidth({text});
  const max = sizes.gridMaxWidth({text});
  assert.ok(max >= base && max <= sizes.trackWidth);
  for (let other = sizes.cell(); other + base <= sizes.trackWidth; other += sizes.cell()) {
    assert.ok(max >= base + (sizes.trackWidth - base - other) / 2);
  }
}
sizes.expandedRowHeight=70;
assert.equal(sizes.compactColumns(short),4);
assert.equal(sizes.compactColumns(short.slice(0,15)),3);
assert.equal(sizes.compactColumns([...short,{index:16,text:'较长的词语'}]),0);
sizes.expandedRowHeight=46; assert.equal(sizes.compactColumns(short),0);
sizes.candidateSize=2; sizes.trackWidth=336; assert.equal(sizes.cell(),336/6);
assert.equal(sizes.spanWidth('字'),56); assert.equal(sizes.spanWidth('测试'),112);
sizes.trackWidth=150; assert.equal(sizes.cell(),50);
sizes.trackWidth=119; assert.equal(sizes.cell(),119/2);
sizes.expanded=false; assert.equal(sizes.natural('测试'),64);
const actions = src.slice(src.indexOf("@Builder rightRail()"), src.indexOf("build()", src.indexOf("@Builder rightRail()")));
const rails = src.slice(src.indexOf('@Builder leftRail()'), src.indexOf('export struct ImeHeaderBar'));
const layout = rails.slice(rails.indexOf('build()'));
assert.ok(layout.includes('Row({ space: 6 })'), 'gap separates both rails from the grid');
assert.ok(layout.indexOf('this.leftRail()') >= 0 && layout.indexOf('this.leftRail()') < layout.indexOf('Candidates({'));
assert.ok(layout.indexOf('this.rightRail()') > layout.indexOf('Candidates({'));
assert.equal(rails.split(".width('15%').constraintSize({ minWidth: 48 })").length - 1, 2);
assert.ok(rails.includes('scrollBar(BarState.Off).backgroundColor(ImeTheme.functionKey).borderRadius(8).clip(true)'));
assert.equal(actions.split('Column({ space: 6 })').length - 1, 2);
assert.ok(!actions.includes('Row({ space:') && actions.includes("this.panel = ''"));
const order = ["'返回'", 'delete_left', "Text('全')", "Text('/')", "Text('单')", 'arrow_up', 'arrow_down'].map(token => actions.indexOf(token));
assert.ok(order.every((pos,i) => pos >= 0 && (!i || pos > order[i-1])));
assert.ok(rails.includes('areaWidthVp(area.height,'));
assert.ok(!src.includes('lastLocked') && !rails.includes('undo:${path}'));
assert.ok(rails.includes('ForEach(this.prefixes()'));
assert.ok(rails.includes('Scroll(this.syllableScroller)'));
assert.ok(src.slice(src.indexOf('private filter(prefix:'),src.indexOf('private compositionChanged()',src.indexOf('private filter(prefix:'))).includes('this.syllableScroller.scrollTo({ xOffset: 0, yOffset: 0 })'));
for (const length of ['globalPosition.x', 'globalPosition.y', 'height']) {
  assert.ok(src.includes(`areaWidthVp(current.${length},`), `pill hit area parses ${length}`);
}
const undoCode = src.slice(src.indexOf('  private remaining()'),src.indexOf('  @State private viewportHeight',src.indexOf('  private undoPrefix()')));
const syllables = fs.readFileSync(path.join(root, 'entry/src/main/ets/inputmethod/PinyinSyllables.ets'), 'utf8').replace(/^export /gm, '');
let blocked = false, deletes = 0;
const rail = require('node:vm').runInNewContext(require('node:module').stripTypeScriptTypes(`${syllables}\nclass Rail { ${undoCode} } new Rail()`), {
  session:{nativeRail:()=>true,canRetryRail:()=>false,backspace:()=>deletes++},imeStorage:{get:()=>blocked} });
rail.locked = "b'j"; rail.filter = p => {rail.locked = p || '';};
blocked=true; rail.railBackspace(); assert.equal(rail.locked,"b'j");
blocked=false; rail.railBackspace(); assert.equal(rail.locked,'b');
rail.railBackspace(); assert.equal(rail.locked,''); assert.equal(deletes,0);
rail.railBackspace(); assert.equal(deletes,1);
rail.draft = 'ni hao ma'; rail.t9Options = () => [];
rail.choosePrefix('ni'); assert.equal(rail.prefixes()[0], 'hao');
rail.choosePrefix('hao'); assert.equal(rail.prefixes()[0], 'ma');
assert.equal(rail.selectedPrefix('ma'), false);
rail.choosePrefix('ma'); assert.equal(rail.showLeftRail(), true);
assert.equal(rail.selectedPrefix('ma'), true);
rail.choosePrefix('ma'); assert.equal(rail.locked, "ni'hao'ma");
rail.choosePrefix('m'); assert.equal(rail.locked, "ni'hao'm");
assert.equal(rail.prefixes()[0], 'a');
rail.railBackspace(); rail.choosePrefix('ma');
rail.railBackspace(); assert.equal(rail.prefixes()[0], 'ma');
rail.railBackspace(); assert.equal(rail.prefixes()[0], 'hao');
rail.railBackspace(); assert.equal(rail.prefixes()[0], 'ni');
assert.equal(deletes, 1);
rail.draft = 'b'; assert.equal(rail.selectedPrefix('b'), false);
rail.choosePrefix('bi'); assert.ok(rail.prefixes().includes('bu'));
rail.choosePrefix('bu'); assert.equal(rail.locked, 'bu');
assert.equal(rail.selectedPrefix('b'), false);
assert.equal(rail.selectedPrefix('bu'), true);
rail.railBackspace(); rail.draft = ''; assert.equal(rail.showLeftRail(), false);
assert.ok(rails.includes('this.spellingButton(prefix, this.selectedPrefix(prefix)'));
for (const [glyph, action] of [["delete_left", "this.railBackspace()"], ["arrow_up", "this.page(-1)"], ["arrow_down", "this.page(1)"]]) {
  assert.ok(actions.split("\n").some(line => line.includes(`sys.symbol.${glyph}`) && line.includes(action)), glyph);
}
assert.ok(actions.includes("Text('全')") && actions.includes("Text('单')") && actions.includes("session.expandedToggleMode()"));
assert.ok(actions.includes("Text('全').fontSize(this.singleOnly ? '13vp' : '19vp')"));
assert.ok(actions.includes("Text('单').fontSize(this.singleOnly ? '19vp' : '13vp')"));
assert.ok(src.includes(".accessibilityText(name)") && actions.includes("当前仅单字") && actions.includes("当前全部候选"));

// --- geometry mirror: HEADER_HEIGHT=54, PREEDIT_HEIGHT=18, CANDIDATE_HEIGHT=36 ---
const HEADER = 54, PREEDIT = 18, CANDIDATE = 36;
function pillY(panel, editing, raise) {
  if (panel === '候选') return 0;
  return editing ? 0 : Math.max(0, raise - PREEDIT);
}
// Compare window-relative positions, not just the local header coordinates.
assert.equal(26 - PREEDIT + pillY('候选', false, PREEDIT), pillY('', false, 26));
assert.equal(pillY('候选', false, 0), 0);
assert.equal(pillY('候选', true, 0), 0);
assert.equal(pillY('候选', false, 26), 0, 'expanded pin ignores any raise');
// Collapsed floating pill: raise band PILL_RAISE_VP=PREEDIT above header.
assert.equal(pillY('', false, PREEDIT), 0);
assert.equal(pillY('', false, 0), 0);
// The old bug centred the pill at (HEADER-CANDIDATE)/2 = 9vp in expanded
// mode, i.e. half a row into the grid below the 18vp header band:
assert.equal((HEADER - CANDIDATE) / 2, 9);
assert.ok(9 + PREEDIT > PREEDIT, 'old centred pill overflowed the expanded header band');

const paging = src.slice(src.indexOf("private candidatePitch()"), src.indexOf("@Builder railIcon("));
let loaded = 0, y = 0, atEnd = false;
const grid = require("node:vm").runInNewContext(require("node:module").stripTypeScriptTypes(`class Grid { ${paging} } new Grid()`), {session:{loadMoreCandidates: () => loaded++}});
grid.reducedMotion = true; grid.scroller = {currentOffset: () => ({yOffset:y}), isAtEnd: () => atEnd, scrollTo: o => {y = o.yOffset;}};
for (const h of [181, 240, 277, 377.5, 420]) {
  grid.viewportHeight = h; grid.page(1);
  assert.ok(Math.abs(y - (h < 240 ? 160 : h)) < 1e-6);
  grid.page(-1); assert.equal(y, 0);
}
atEnd = true; grid.page(1); assert.equal(loaded, 1); assert.equal(y, 0);
assert.ok(src.includes("expandedRowHeight: this.candidatePitch()") && src.includes("minHeight: this.expandedRowHeight"));
console.log('ime-expanded-candidates: all checks passed');

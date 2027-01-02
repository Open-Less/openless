// task-58 符号两级入口专项（实机 xysym543 / xymore543 / xyclose543）：
// 首屏保留数字行/空格/退格/回车，「更多」在第三行左侧；× 只把快捷条换回
// 正常工具栏、首屏保留；更多页无顶栏、6 列白板 + 右轨，右轨返回直接退出；
// 过渡为短淡入，无大幅横移。纯源码断言：读生产 .ets 文件做结构校验。
// Run: node tests/ime-symbol-two-level.cjs
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const root = path.resolve(__dirname, '..');
const symbol = fs.readFileSync(path.join(root, 'entry/src/main/ets/components/ime/ImeSymbolKeyboard.ets'), 'utf8');
const panel = fs.readFileSync(path.join(root, 'entry/src/main/ets/pages/InputMethodPanel.ets'), 'utf8');

// --- 两级入口状态与复位 ---
assert.ok(symbol.includes("@LocalStorageLink('symbolMore') more: boolean = false"), '正文与顶栏共享更多页状态');
assert.ok(symbol.includes("@Link @Watch('panelChanged') panel: string"));
const transitions = symbol.slice(symbol.indexOf('private panelChanged('), symbol.indexOf('private symbolRowH('));
for (const reducedMotion of [true, false]) {
  const state = { symbolStripHidden: true };
  const page = require('node:vm').runInNewContext(require('node:module').stripTypeScriptTypes(`class Page { ${transitions} } new Page()`), {
    imeStorage: { setOrCreate: (k, v) => { state[k] = v; } }, Curve: { EaseOut: 1 }
  });
  const durations = [];
  Object.assign(page, { panel: '符号', more: false, reducedMotion,
    getUIContext: () => ({ animateTo: ({ duration }, change) => { durations.push(duration); change(); } }) });
  page.openMore();
  assert.equal(page.more, true, '单击进入更多页');
  page.panelChanged();
  assert.equal(page.more, true, '符号面板内更新不闪回');
  page.openMore();
  assert.deepEqual(durations, reducedMotion ? [] : [160]);
  page.panel = ''; page.panelChanged();
  assert.equal(page.more, false, '退出后复位到首屏');
  assert.equal(state.symbolStripHidden, false, '退出后恢复快捷条');
}

// --- 过渡：短淡入，无大幅横移 ---
assert.ok(!/translate\(\{ x: (-?2[0-9]) \}\)/.test(symbol), '过渡不得带大幅横移');
assert.ok(symbol.includes("@LocalStorageProp('imeReducedMotion') reducedMotion"));
assert.ok(symbol.includes('if (this.reducedMotion) {\n      this.more = true\n    } else {'));
const trans = symbol.split('\n').filter(line => line.includes('.transition(this.reducedMotion ? TransitionEffect.IDENTITY :'));
assert.equal(trans.length, 2, '首屏与更多页各一个过渡');
for (const t of trans) assert.match(t, /OPACITY\.animation\(\{ duration: 160 \}\)/, '过渡为 160ms 纯淡入');

// Navigation must never use the character-only helper, even from the numeric layer.
assert.doesNotMatch(symbol, /this\.numericKey\('(?:符号|更多|返回)'/);
const commands = [...symbol.matchAll(/ImeKey\(\{ label: '(返回|更多|符号)'([\s\S]*?)tap:/g)];
assert.equal(commands.filter(m=>m[1]==='返回').length,3);
assert.equal(commands.filter(m=>m[1]==='更多').length,1);
assert.equal(commands.filter(m=>m[1]==='符号').length,1);
for (const [,label,props] of commands) assert.doesNotMatch(props,/preview:\s*true/,label);
assert.match(symbol, /@Builder numericKey\([\s\S]{0,280}preview: true/);
assert.ok(symbol.includes("this.numericKey('@'") && symbol.includes("this.numericKey('.'"));

// --- 首屏（quickFirst）：数字行 / 标点行 / 更多行 / 底行，按键均有动作 ---
const quickFirst = symbol.slice(symbol.indexOf('@Builder quickFirst()'), symbol.indexOf('@Builder morePage()'));
assert.match(quickFirst, /\['1', '2', '3', '4', '5', '6', '7', '8', '9', '0'\][\s\S]{0,120}session\.actorLiteral\(d\)/, '首屏保留数字行');
assert.ok(quickFirst.includes("['-', '/', ':', ';', '(', ')', '—', '“', '”']"), '第二行缩进标点 9 键');
assert.match(quickFirst, /label: '更多', weight: 1\.37[\s\S]{0,220}tap: \(\) => this\.openMore\(\)/);
assert.match(quickFirst, /label: '⌫'[\s\S]{0,120}session\.backspace\(\)/, '首屏保留退格');
assert.match(quickFirst, /label: '空格'[\s\S]{0,400}session\.space\(\)/, '首屏保留空格');
assert.match(quickFirst, /label: '↵'[\s\S]{0,400}session\.enter\(\)/, '首屏保留回车');
assert.match(quickFirst, /label: '返回', weight: 1\.72[\s\S]{0,220}tap: \(\) => \{ this\.panel = '' \}/);
for (const label of ['返回', '更多']) {
  const key = quickFirst.split(`label: '${label}'`)[1].split('tap:')[0];
  assert.ok(!key.includes('preview: true'), `${label}不显示字符预览`);
}
assert.match(quickFirst, /weight: 1\.37, label: '⌫'/);
assert.ok(quickFirst.includes('weight: 6.25, micSpace: true'));
assert.ok(quickFirst.includes("weight: 1.72, color: '#BEC1C6', enterGlyph: true"));
for (const v of ["pickSymbol(v)", "pickSymbol(',')", "pickSymbol('。')"]) assert.ok(quickFirst.includes(v), '符号键有效动作 ' + v);

// --- 更多页：白板 + 右轨（返回直接退出）+ 分类栏 ---
const morePage = symbol.slice(symbol.indexOf('@Builder morePage()'), symbol.indexOf('@Builder emoji()'));
assert.match(morePage, /this\.symbolBoard\(\)[\s\S]*?this\.symbolRail\(\)/, '更多页 = 白板 + 右轨');
assert.ok(morePage.includes('this.categories()'), '更多页含底部分类栏');
assert.ok(!morePage.includes("panel = '"), '更多页自身不切面板');
const rail = symbol.slice(symbol.indexOf('@Builder symbolRail()'), symbol.indexOf('@Builder categories()'));
const railRet = rail.indexOf("label: '返回'");
assert.ok(railRet >= 0 && rail.slice(railRet, railRet + 220).includes("this.panel = ''"), '右轨返回直接退出');


// --- × 只换工具栏，不退出；退出只走「返回」 ---
const bar = symbol.slice(symbol.indexOf('export struct ImeSymbolBar'), symbol.indexOf('export struct ImeSymbolKeyboard'));
assert.ok(!bar.includes("this.panel = ''"), 'ImeSymbolBar 的 × 不得退出符号面板');
assert.match(bar, /imeStorage\.setOrCreate\('symbolStripHidden', true\)/, '× 写 stripHidden 让页面换回正常工具栏');
assert.match(bar, /borderRadius\(14\)\.border\(\{ width: 1\.5/, '× 为圆圈样式（实机 ⓧ）');
assert.match(bar, /width\(1\)\.height\(26\)\.backgroundColor\(ImeTheme\.separator\)/, '快捷条与 × 之间有发丝分隔线');
assert.ok(!bar.includes('top: 16') && bar.includes('.width(44).height(44)'));

// --- 顶栏协作（InputMethodPanel 仅符号分支） ---
assert.match(panel, /@LocalStorageProp\('symbolMore'\) symbolMore: boolean = false/, '页面监听 symbolMore');
assert.match(panel, /@LocalStorageProp\('symbolStripHidden'\) symbolStripHidden: boolean = false/, '页面监听 symbolStripHidden');
const symTop = panel.slice(panel.indexOf("} else if (this.panel === '符号') {"), panel.indexOf("} else if (this.keyboard === '手写'", panel.indexOf("} else if (this.panel === '符号') {")));
assert.match(symTop, /if \(this\.symbolMore\) \{[\s\S]{0,160}if \(this\.symbolStripHidden\) \{[\s\S]{0,200}ImeHeaderBar\([\s\S]{0,200}ImeSymbolBar\(/, '更多页无顶栏；首屏默认快捷条、× 后正常工具栏');
const symbolHost = panel.slice(panel.indexOf('ImeSymbolKeyboard({ panel:'), panel.indexOf('if (this.bottomBand() > 0)', panel.indexOf('ImeSymbolKeyboard({ panel:')));
assert.ok(symbolHost.includes("}.height('100%').width('100%').justifyContent("), '正文跟随外层高度');
assert.ok(symbolHost.slice(symbolHost.indexOf('ImeKeyboardResizeOverlay({')).includes("}.height(this.contentHeight() + (!this.computerTarget && this.panel === '符号' && this.symbolMore ? HEADER_HEIGHT : 0)).width('100%')"), '更多页外层触控区域覆盖底部分类');

assert.ok(symbol.includes("session.actorLiteral('@')") && symbol.includes("value === '@' && this.symbolLocked && !this.more"));
assert.ok(symbol.includes('TouchType.Down) this.onMailHint(false)'));
const mail = panel.slice(panel.indexOf('@Builder mailBar()'), panel.indexOf('@Builder inkHeader()'));
assert.ok(mail.includes('session.actorLiteral(domain)') && !mail.includes('@qq.com'));
assert.ok(mail.includes('.height(HEADER_HEIGHT).backgroundColor(ImeTheme.keyboard)\n      .margin({ top: this.raiseHeight() })'), '邮箱后缀条保留普通顶栏的拼音空间，防止按键上移');
assert.ok(mail.includes('this.mailPassword || !this.mailVerified || !this.mailConnected'));
assert.equal(panel.split("@Watch('clearMailHint')").length - 1, 3);
assert.ok(panel.includes('private panelChanged(): void {\n    this.mailHint = false'));
const imeSource = name => fs.readFileSync(path.join(root, `entry/src/main/ets/components/ime/${name}.ets`), "utf8");
const qwerty = imeSource("ImeQwertyKeyboard");
assert.ok(panel.includes("@LocalStorageLink('imeMailHint') mailHint"));
assert.ok(imeSource('ImeKey').includes("imeStorage.setOrCreate('imeMailHint', false)"), '按键阻止冒泡前清除邮箱后缀');
assert.ok(imeSource("ImeKey").includes("this.slideChoices && this.swipe && this.hint === '@') this.onChoice(this.hint)"));
assert.ok(mail.includes("['qq.com', 'gmail.com', '163.com', 'huawei.com', 'outlook.com'"));
assert.ok(panel.includes("onMailAt: () => { this.mailHint = this.mailVerified && this.mailConnected && !this.mailPassword"));
assert.ok(panel.includes("event.type === TouchType.Down && this.mailHint"));
const input = fs.readFileSync(path.join(root, 'entry/src/main/ets/inputmethod/InputSession.ets'), 'utf8');
const callbacks = input.slice(input.indexOf('  observeSelection(begin:'), input.indexOf('  private observeLive():'));
const meta = { editorVerified: true, chinese: true, imeMailHint: true };
const observer = require('node:vm').runInNewContext(require('node:module').stripTypeScriptTypes(`class Observer { ${callbacks} } new Observer()`), {
  imeStorage: { get: k => meta[k], setOrCreate: (k, v) => { meta[k] = v; } }
});
Object.assign(observer, { client: {}, invalidateVoiceTarget() {}, observeLive() {}, maybeStartLive() {} });
observer.observeText('@'); observer.observeSelection(1, 1); assert.equal(meta.imeMailHint, true);
observer.observeText(''); assert.equal(meta.imeMailHint, false);
observer.observeText('1234'); meta.imeMailHint = true;
observer.observeSelection(5, 5); observer.observeText('1234@');
observer.observeSelection(5, 5); assert.equal(meta.imeMailHint, true);
observer.observeSelection(2, 2); assert.equal(meta.imeMailHint, false);
observer.observeText('1234'); meta.imeMailHint = true;
observer.observeSelection(3, 3); observer.observeText('12@34');
assert.equal(meta.imeMailHint, true);
for (const range of [[0, 0], [3, 1]]) {
  meta.imeMailHint = true; observer.observeSelection(...range); assert.equal(meta.imeMailHint, false);
}
const method = qwerty.slice(qwerty.indexOf("private inputChoice("), qwerty.indexOf("@Builder letters("));
const writes = [];
const js = require("node:module").stripTypeScriptTypes(`class Keyboard { ${method.replace("private ", "")} }
new Keyboard()`);
const keyboard = require("node:vm").runInNewContext(js, {session: {insertSymbol: s => writes.push(s)}});
keyboard.onMailAt = () => writes.push("show");
keyboard.draft = ""; keyboard.inputChoice("@"); keyboard.inputChoice("%");
keyboard.draft = "ni"; keyboard.inputChoice("@");
assert.deepEqual(writes, ["@", "show", "%", "@"]);
const paging = symbol.slice(symbol.indexOf("private visibleRowCount"), symbol.indexOf("@Builder symbolBoard"));
const body = paging.slice(0, paging.indexOf("private resetSymbolScroll"));
const board = require("node:vm").runInNewContext(require("node:module").stripTypeScriptTypes(`class Board { ${body} } new Board()`), { SYMBOL_LINE: 0.5 });
board.symbolBoardH = 252; board.symbolRowH = () => 50; board.rowCount = () => 11;
board.symbolScrollY = 0; const offsets = [];
board.symbolScroller = {currentOffset: () => ({yOffset: board.symbolScrollY}), scrollTo: a => offsets.push(a.yOffset)};
assert.equal(board.canPage(-1), false); assert.equal(board.canPage(1), true);
board.scrollSymbols(1); board.scrollSymbols(1);
assert.equal(board.canPage(1), false); assert.equal(board.canPage(-1), true);
board.scrollSymbols(-1); board.scrollSymbols(-1);
assert.deepEqual(offsets, [202, 303, 101, 0]);
assert.ok(symbol.includes('.onDidScroll(() => this.syncSymbolOffset())'));
board.rowCount = () => 19;
let actual = board.maxSymbolOffset();
board.symbolScroller = { currentOffset: () => ({ yOffset: actual }), scrollTo: a => { actual = a.yOffset; } };
for (let i = 0; i < 4; i++) {
  board.syncSymbolOffset(); assert.equal(board.canPage(-1), true);
  board.scrollSymbols(-1);
}
board.syncSymbolOffset(); assert.equal(board.canPage(-1), false); assert.equal(actual, 0);
for (const rows of [3, 5]) {
  board.rowCount = () => rows;
  assert.equal(board.canPage(1), false); assert.equal(board.canPage(-1), false);
}
console.log('ime-symbol-two-level: OK');

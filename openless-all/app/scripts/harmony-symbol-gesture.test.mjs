import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';

const source = readFileSync(
  new URL('../../harmony/entry/src/main/ets/inputmethod/SymbolGesture.ets', import.meta.url),
  'utf8',
);
const exports = {};
vm.runInNewContext(
  ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText,
  { exports },
);
const { SymbolGesture, letterSymbol, digitSymbol, symbolRows, localizedSymbol, liveSymbolHint } =
  exports;
const gesture = new SymbolGesture();
const field = 'editor1:zh:standard';
gesture.begin('a', field);
assert.equal(gesture.tap('a', field), true);
assert.equal(
  gesture.tap('a', field),
  false,
  'native click and tap callbacks must not double-insert',
);
gesture.begin('a', field);
gesture.arm('a', '~', field, 'hold');
assert.equal(gesture.finish('a', field, 'hold'), '~');
assert.equal(gesture.finish('a', field, 'hold'), '', 'release must commit at most once');
assert.equal(gesture.tap('a', field), false, 'a completed long press must not emit its letter');
gesture.begin('a', field);
gesture.arm('a', '~', field, 'swipe');
assert.equal(
  gesture.cancel('a', 'hold'),
  false,
  'losing long-press recognizer must not cancel the winning swipe',
);
assert.equal(gesture.move('a', 2, -20, 13), true);
assert.equal(gesture.finish('a', field, 'swipe'), '~');
gesture.begin('a', field);
gesture.arm('a', '~', field, 'swipe');
assert.equal(gesture.move('a', 40, -20, 13), false, 'horizontal drift must not insert a symbol');
assert.equal(gesture.finish('a', field, 'swipe'), '');
gesture.begin('a', field);
gesture.arm('a', '~', field, 'swipe');
assert.equal(
  gesture.move('a', 0, -18, 25),
  false,
  'a small movement must not arm the default swipe',
);
assert.equal(gesture.move('a', 18, -28, 25), false, 'diagonal movement must not arm the swipe');
assert.equal(gesture.move('a', 5, -28, 25), true);
assert.equal(gesture.finish('a', field, 'swipe'), '~');
gesture.begin('a', field);
gesture.arm('a', '~', field, 'swipe');
gesture.move('a', 0, -25, 13);
assert.equal(gesture.move('a', 0, -3, 13), false, 'moving back cancels an armed swipe');
assert.equal(gesture.finish('a', field, 'swipe'), '');
gesture.begin('a', field);
gesture.arm('a', '~', field, 'hold');
assert.equal(
  gesture.finish('a', 'editor2:zh:standard', 'hold'),
  '',
  'held keys cannot cross editors',
);
gesture.begin('a', field);
gesture.arm('a', '~', field, 'hold');
assert.equal(
  gesture.finish('a', 'editor1:en:standard', 'hold'),
  '',
  'held keys cannot cross languages',
);
gesture.begin('a', field);
gesture.arm('a', '~', field, 'hold');
gesture.cancel('a');
assert.equal(gesture.finish('a', field, 'hold'), '');
assert.equal(gesture.tap('a', field), false);
gesture.begin('a', field);
assert.equal(gesture.tap('a', field), true, 'the next physical press is independent');
gesture.begin('left', field);
gesture.begin('right', field);
gesture.arm('left', '，', field, 'hold');
gesture.arm('right', '。', field, 'hold');
assert.equal(gesture.finish('left', field, 'hold'), '，');
assert.equal(gesture.finish('right', field, 'hold'), '。');
assert.equal(letterSymbol(1, 4, true, true), '%');
assert.equal(letterSymbol(1, 5, true, true), '%', 'duplicated split G has the same symbol');
assert.equal(letterSymbol(2, 3, true, true), '_');
assert.equal(letterSymbol(2, 4, true, true), '_', 'duplicated split V has the same symbol');
for (const [row, expected] of ['1234567890', '~@#!%&*()', "'/-_:;?"].entries()) {
  assert.equal([...expected].map((_, i) => letterSymbol(row, i, false, false)).join(''), expected);
}
assert.equal(letterSymbol(1, 3, false, true), '！');
assert.equal(letterSymbol(2, 6, false, true), '？');
assert.equal(digitSymbol('6', true), '……', 'multi-character punctuation must not be truncated');
assert.equal(digitSymbol('6', false), '^');
assert.equal(symbolRows(0, true)[0].join(''), '，。？！：；、…—·');
assert.equal(symbolRows(0, false)[0].join(''), ',.?!:;\'"-_');
for (const [index, first] of ['，', ',', '（', '¥', '+', 'ā', 'あ'].entries()) {
  const rows = symbolRows(index + 1, true);
  assert.deepEqual(rows, symbolRows(index + 1, false), 'explicit symbol categories preserve the selected script');
  assert.equal(rows[0][0], first);
  assert.deepEqual(Array.from(rows, row => row.length), [10, 10, 6]);
}
for (const [en, zh] of [
  [',', '，'],
  ['.', '。'],
  ['?', '？'],
  ['!', '！'],
  ['(', '（'],
  [')', '）'],
  ['$', '￥'],
]) {
  assert.equal(
    localizedSymbol(zh, false),
    en,
    'old Chinese builder argument must follow the live English mode',
  );
  assert.equal(
    localizedSymbol(en, true),
    zh,
    'old English builder argument must follow the live Chinese mode',
  );
  assert.equal(localizedSymbol(en, false), en);
  assert.equal(localizedSymbol(zh, true), zh);
}
assert.equal(localizedSymbol("'", true), "'", 'Rime syllable delimiter remains ASCII');
assert.equal(liveSymbolHint('digit:6', '……', false), '^');
assert.equal(liveSymbolHint('digit:6', '^', true), '……');
gesture.begin('z', field);
assert.equal(
  gesture.arm('z', '，', field, 'swipe', false),
  false,
  'disabled swipe cannot arm a symbol',
);
assert.equal(gesture.finish('z', field, 'swipe', false), '');
gesture.begin('z', field);
gesture.arm('z', '，', field, 'swipe', true);
gesture.move('z', 0, -40, 25);
assert.equal(
  gesture.finish('z', field, 'swipe', false),
  '',
  'turning off swipe before release prevents a late commit',
);
gesture.begin('z', field, 20, 50);
gesture.moveTouch('z', 20, 20);
assert.equal(
  gesture.arm('z', '，', field, 'hold', false),
  false,
  'a slow swipe must not fall through to long press',
);
gesture.begin('z', field, 20, 50);
gesture.arm('z', '，', field, 'hold', false);
assert.equal(gesture.moveTouch('z', 20, 20), true);
assert.equal(gesture.finish('z', field, 'hold', false), '', 'moving a held key cancels its symbol');
gesture.begin('z', field);
gesture.arm('z', '，', field, 'hold', false);
assert.equal(
  gesture.finish('z', field, 'hold', false),
  '，',
  'stationary long press remains independent of the swipe switch',
);
// --- ImeSymbolKeyboard 专项：关闭入口、真实偏移翻页、末行列宽、锁文字 ---
const keyboardSource = readFileSync(
  new URL('../../harmony/entry/src/main/ets/components/ime/ImeSymbolKeyboard.ets', import.meta.url),
  'utf8',
);
const barSlice = keyboardSource.slice(
  keyboardSource.indexOf('export struct ImeSymbolBar'),
  keyboardSource.indexOf('export struct ImeSymbolKeyboard'),
);
assert.ok(barSlice.includes("accessibilityText('关闭符号键盘').onClick(() => { this.panel = '' })"), '顶部 × 关闭符号页');
assert.ok(!barSlice.includes('session.actorClearField()') && !barSlice.includes('session.clearPreedit('), '顶部 × 不再只清候选而滞留符号页');
assert.ok(keyboardSource.includes("this.symbolLocked ? '锁定' : '解锁'"), '锁键显示明确锁定/解锁文字');
assert.ok(!keyboardSource.includes('🔒') && !keyboardSource.includes('🔓'), '锁键不再用 emoji');
assert.ok(keyboardSource.includes('this.symbolScroller.currentOffset()?.yOffset ?? this.symbolScrollY'), '翻页以真实滚动偏移为基准');
assert.ok(keyboardSource.includes('Math.max(0, Math.min(maxOffset, current + direction * step))'), '翻页偏移钳在可滚范围');
assert.ok(keyboardSource.includes('rowPitch * Math.max(1, this.visibleRowCount() - 1)'), '翻页步长按可见整行数计算');
// 数据与翻页行为实测模拟：原 28 前缀保留、>=60 且无重复、末页明显翻动
const pagesLiteral = keyboardSource.slice(keyboardSource.indexOf('const PAGES: string[] = ['), keyboardSource.indexOf('const QUICK:'));
const pageRows = pagesLiteral.split('\n').filter(l => l.trim().startsWith('"')).map(l => JSON.parse(l.trim().replace(/,$/, '')).split(' '));
assert.equal(pageRows.length, 12, '12 个符号分类');
for (const row of pageRows) {
  assert.ok(row.length >= 28, '每类按语义收录而非凑 62');
  assert.equal(new Set(row).size, row.length, '页内无重复符号');
}
// 各类语义纯净性：货币无希腊字母、括号无上标、拼音无无关外文字母、序号/假名完整、英文含 <>
assert.ok(!/[\u0370-\u03ff]/.test(pageRows[6].join('')), '货币类不含希腊字母');
assert.ok(!pageRows[5].some(g => /[⁰¹²³⁴⁵⁶⁷⁸⁹]/.test(g)), '括号类不含上标数字');
assert.ok(pageRows[9].every(g => 'āáǎàēéěèīíǐìōóǒòūúǔùǖǘǚǜüêâǹńňĀÁǍÀĒÉĚÈĪÍǏÌŌÓǑÒŪÚǓÙǕǗǙǛÜ'.includes(g)), '拼音类只含拼音声调字母');
for (const g of '<>') assert.ok(pageRows[2].includes(g), '英文类含 ' + g);
for (let n = 1; n <= 20; n++) assert.ok(pageRows[8].includes(String.fromCodePoint(0x245f + n)), '序号含圈码 ' + n);
assert.ok(pageRows[10].includes('ふ') && pageRows[10].includes('ほ') && pageRows[10].includes('フ') && pageRows[10].includes('ン'), '假名补全平假名与片假名');
// 模拟横屏 5 行可视、62 符号(11 行)时 ↑↓ 的翻页轨迹，验证每次跨多行且末次仍有明显位移。
{
  const rowPitch = 45, boardH = rowPitch * 5, contentH = Math.ceil(pageRows[0].length / 6) * rowPitch;
  const maxOffset = Math.max(0, contentH - boardH);
  const step = rowPitch * (5 - 1);
  let y = 0;
  y = Math.max(0, Math.min(maxOffset, y + step));
  const afterFirst = y;
  y = Math.max(0, Math.min(maxOffset, y + step));
  assert.ok(afterFirst >= rowPitch * 4, '首次翻页至少翻 4 整行而非十几像素');
  assert.ok(y > afterFirst + rowPitch * 2 || y === maxOffset, '末次翻页仍有明显位移或到达底部');
  assert.equal(y, maxOffset, '末页最终精确对齐到底部最大偏移');
}
assert.ok(keyboardSource.includes('.onScroll((_x: number, yOffset: number) => { this.symbolScrollY = yOffset })'), '手动滑动同步 symbolScrollY');
const boardSlice = keyboardSource.slice(keyboardSource.indexOf('@Builder symbolBoard()'), keyboardSource.indexOf('@Builder symbolRail()'));
assert.ok(boardSlice.includes("}.layoutWeight(1).height('100%')"), '符号格保持等宽');
assert.ok(boardSlice.includes('.layoutWeight(SYMBOL_COLS - this.rowValues(row).length)'), '末行不足 6 列用等权空白补齐而非拉伸符号');
console.log('Harmony symbol keyboard: close button, real-offset paging, last-row grid and lock label passed');
console.log(
  'Harmony symbol gestures: one-shot release, arbitration, cancellation, editor/language changes and split mapping passed',
);

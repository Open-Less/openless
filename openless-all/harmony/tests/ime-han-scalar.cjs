// Offline scalar tests for Candidates.isHanText in ImeHeaderBar.ets.
// The method is extracted verbatim from the production .ets source and run
// for real (only ArkTS type annotations are stripped); no copy of its logic
// is re-implemented here. Run:
//   node tests/ime-han-scalar.cjs
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const root = path.resolve(__dirname, '..');
const srcPath = path.join(root, 'entry/src/main/ets/components/ime/ImeHeaderBar.ets');
const source = fs.readFileSync(srcPath, 'utf8');

// --- load the real production method ---------------------------------------
const start = source.indexOf('private isHanText(');
assert.ok(start >= 0, 'isHanText method not found in ' + srcPath);
const end = source.indexOf('// 单字 mode', start);
assert.ok(end > start, 'isHanText end marker not found');
const raw = source.slice(start, end).trim();
assert.ok(raw.includes('\\p{Unified_Ideograph}'), 'production isHanText must use the Unified_Ideograph property');
assert.ok(!raw.includes('charCodeAt'), 'production isHanText must not use UTF-16 charCodeAt ranges');
const js = raw
  .replace(/^private\s+/, '')
  .replace(/:\s*string/g, '')
  .replace(/:\s*boolean/g, '');
const isHanText = eval(`({ ${js} }).isHanText`);
assert.equal(typeof isHanText, 'function', 'extracted isHanText must be callable');

const cp = (n) => String.fromCodePoint(n);
let passed = 0;
let failed = 0;
function check(name, input, expected) {
  let got;
  try {
    got = isHanText(input);
    assert.equal(got, expected);
    passed++;
    console.log(`PASS ${name} -> ${got}`);
  } catch (e) {
    failed++;
    console.log(`FAIL ${name}: input=${JSON.stringify(input)} expected=${expected} got=${got} (${e.message})`);
  }
}

// --- positive: common Han, Extension B (𠀀), Extension G -------------------
// 常用汉字
check('common-han-single', '中', true);
check('common-han-word', '中国人', true);
check('common-han-boundary-4e00', cp(0x4E00), true);
check('common-han-boundary-9fff', cp(0x9FFF), true);
// 扩展 A 首尾
check('ext-a-first-3400', cp(0x3400), true);
check('ext-a-last-4dbf', cp(0x4DBF), true);
// 扩展 B: 𠀀 U+20000 (surrogate pair in UTF-16)
check('ext-b-20000', '𠀀', true);
check('ext-b-last-2a6df', cp(0x2A6DF), true);
// 扩展 G: U+30000 起
check('ext-g-30000', cp(0x30000), true);
check('ext-g-mid-3134a', cp(0x3134A), true);
// 扩展 H 起点与双字（含扩展字）
check('ext-h-first-31350', cp(0x31350), true);
check('double-han', '中文', true);
check('double-han-with-ext-b', '中𠀀', true);
check('double-han-with-ext-g', '文' + cp(0x30000), true);

// --- negative: 卦符、空洞、表情、组合、孤代理、混排 -------------------------
// U+4DC0 卦符 (in the old 0x3400-0x9FFF contiguous range)
check('hexagram-4dc0', '䷀', false);
check('hexagram-4dc1', cp(0x4DC1), false);
// 空洞: U+2EE60 (after Extension I end 2EE5D), Ext-G tail hole, between B/C
check('hole-2ee60', cp(0x2EE60), false);
check('hole-2ee5e', cp(0x2EE5E), false);
check('hole-3134b', cp(0x3134B), false);
check('hole-between-ext-b-c-2a6e0', cp(0x2A6E0), false);
check('below-ext-a-33ff', cp(0x33FF), false);
// 表情 / 符号
check('emoji-1f600', '😀', false);
check('emoji-with-variation-selector', '😀️', false);
check('han-plus-emoji', '中😀', false);
// 组合序列: combining mark / ZWJ sequence is not a plain Han scalar string
check('han-plus-combining-acute', '中́', false);
check('han-plus-zwj', '中‍文', false);
// 孤代理 (lone surrogates)
check('lone-high-surrogate', '\uD800', false);
check('lone-low-surrogate', '\uDC00', false);
check('han-plus-lone-surrogate', '中\uD800', false);
// 其它负例: 空、拉丁、混排
check('empty', '', false);
check('latin', 'abc', false);
check('mixed-han-latin', '中A', false);
check('digit', '1', false);

console.log(`\n被测生产方法: ${srcPath.replace(root + path.sep, '')} :: Candidates.isHanText`);
if (failed === 0) {
  console.log(`ALL PASS (${passed}/${passed})`);
} else {
  console.log(`FAIL (${passed}/${passed + failed} passed)`);
}
process.exit(failed === 0 ? 0 : 1);

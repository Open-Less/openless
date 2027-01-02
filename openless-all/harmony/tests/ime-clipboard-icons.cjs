// Regression: clipboard header icons must align with ImeHeaderBar brand-slot
// geometry (38vp slot, centred 30x30vp back chevron, same ink/weight) and
// use drawn Paths instead of font glyphs, which drift in their line box.
// Also guards: pm back/clear/phrase-add behaviours and the header-height row
// stay intact. Reads the real source files; no device, no package build.
// Run: node tests/ime-clipboard-icons.cjs
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const root = path.resolve(__dirname, '..');
const clip = fs.readFileSync(path.join(root, 'entry/src/main/ets/components/ime/ImeClipboard.ets'), 'utf8');
const header = fs.readFileSync(path.join(root, 'entry/src/main/ets/components/ime/ImeHeaderBar.ets'), 'utf8');
const metrics = fs.readFileSync(path.join(root, 'entry/src/main/ets/inputmethod/KeyboardMetrics.ts'), 'utf8');

function between(text, start, end) {
  const from = text.indexOf(start);
  assert.ok(from >= 0, `marker not found: ${start}`);
  const to = end === undefined ? text.length : text.indexOf(end, from + start.length);
  assert.ok(to > from, `end marker not found after: ${start}`);
  return text.slice(from, to);
}

function assertEqualPair(actual, expected, what) {
  assert.deepEqual(actual, expected, what);
}

// --- Header brand-slot geometry (the reference being mirrored) ---
const brand = between(header, "if (this.panel === '剪贴板')", "Image($r('app.media.openless_icon'))");
const brandPath = between(brand, 'Path().width(', '.fill(Color.Transparent)');
assert.ok(brandPath.includes('.width(30).height(30)'), 'header back chevron is 30x30vp');
assert.ok(brandPath.includes('M19.7 5.8 L10.5 15 L19.7 24.2'), 'header back chevron path ink');
assert.ok(brandPath.includes('.stroke(ImeTheme.label)'), 'header back chevron uses label colour');
assert.ok(brandPath.includes('.strokeWidth(3)'), 'header back chevron strokeWidth 3');
assert.ok(brandPath.includes('strokeLineCap(LineCapStyle.Round)'), 'header chevron round cap');
assert.ok(brandPath.includes('strokeLineJoin(LineJoinStyle.Round)'), 'header chevron round join');
const slot = between(header, '@Builder brandSlot(size: number)', '.onClick(() => {');
assert.ok(slot.includes('.width(size).height(38)'), 'brand slot height 38vp');
assert.ok(slot.includes('borderRadius(8)'), 'brand slot radius 8');
const toolButton = between(header, "Image($r('app.media.openless_icon'))", '@Builder brandSlot');
assert.ok(toolButton.includes('Circle().width(34).height(34)'));
assert.ok(toolButton.includes('M5 15.5 L12 8.5 L19 15.5'));
assert.ok(slot.includes("this.panel === '剪贴板' ? ImeTheme.key : Color.Transparent"));
assert.ok(header.includes('this.collapseMark(ImeTheme.secondary, this.toolbarSize())'));

// --- Clipboard back button mirrors the same geometry ---
assert.ok(!clip.includes("Text('‹')"), 'font back glyph must be gone');
assert.ok(!clip.includes("Text('＋')"), 'font plus glyph must be gone');
const backSlot = between(clip, "accessibilityText('返回键盘')", undefined); // anchor exists
assert.ok(backSlot.length > 0, 'back slot anchor');
const backBlock = between(clip, 'Path().width(30).height(30)', '.fill(Color.Transparent)');
assert.ok(backBlock.includes('M19.7 5.8 L10.5 15 L19.7 24.2'), 'clipboard back chevron path matches header ink');
assert.ok(backBlock.includes('.stroke(ImeTheme.label)'), 'clipboard back chevron label colour');
assert.ok(backBlock.includes('.strokeWidth(3)'), 'clipboard back chevron strokeWidth 3');
assert.ok(backBlock.includes('strokeLineCap(LineCapStyle.Round)'), 'clipboard back chevron round cap');
assert.ok(backBlock.includes('strokeLineJoin(LineJoinStyle.Round)'), 'clipboard back chevron round join');
assert.ok(backBlock.includes('scaleClipboardPathCommands'), 'clipboard chevron commands scaled px like header');
assert.ok(clip.includes('vp2px(1)'), 'path scaling uses vp2px(1)');
// Same 38x38 slot box and accessible label / behaviour as before.
assert.ok(clip.includes("accessibilityText('返回键盘').onClick(() => { this.panel = '' })"), 'back label/panel preserved');
assert.ok(/\}\.width\(38\)\.height\(38\)\.accessibilityText\('返回键盘'\)/.test(clip), 'back slot is 38x38');

// --- Plus icon: drawn path in the same 38x38 slot, behaviour preserved ---
const plusBlock = between(clip, 'Path().width(24).height(24)', '新增常用语');
assert.ok(plusBlock.includes('Path().width(24).height(24)'), 'plus drawn in a 24vp box');
assert.ok(plusBlock.includes('.stroke(ImeTheme.label)'), 'plus label colour');
assert.ok(plusBlock.includes('strokeLineCap(LineCapStyle.Round)'), 'plus round caps');
assert.ok(clip.includes("accessibilityText('新增常用语').onClick(() => session.settings())"), 'plus behaviour/label preserved');

// --- Row geometry unchanged: header-height row, centred tabs ---
assert.ok(clip.includes('import { HEADER_HEIGHT } from \'../../inputmethod/KeyboardMetrics\''), 'header height import preserved');
assert.ok(clip.includes(".width('100%').height(HEADER_HEIGHT).alignItems(VerticalAlign.Center)"), 'header row height/align preserved');
assert.ok(/HEADER_HEIGHT[^\n]*=\s*54/.test(metrics), 'HEADER_HEIGHT remains 54');
assert.ok(clip.includes("Stack({ alignContent: Alignment.Start })"), 'tab capsule stack preserved');
assert.ok(clip.includes("ForEach(['剪贴板', '常用语']"), 'tabs preserved');
assert.ok(clip.includes('this.phrases = e.offsetX < 0'));

// --- Neighbouring behaviours untouched ---
assert.ok(clip.includes('confirmClipboardRemoval()'), 'clear still asks first');
assert.ok(clip.includes("visibility(this.entries.length ? Visibility.Visible : Visibility.Hidden)"), 'clear visibility preserved');
assert.ok(clip.includes('session.pasteClipboardItem(item.id)'), 'paste path preserved');

console.log('ime-clipboard-icons: all assertions passed');

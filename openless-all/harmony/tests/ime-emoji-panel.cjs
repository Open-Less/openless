// Regression tests for ImeEmojiPanel (task-54): return-key fix, panel height
// cap, enlarged glyphs, expanded emoji/kaomoji data, and the tab-switch
// animation. Reads the real source file; no device, no package build.
// Run: node tests/ime-emoji-panel.cjs
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const root = path.resolve(__dirname, '..');
const src = fs.readFileSync(path.join(root, 'entry/src/main/ets/components/ime/ImeEmojiPanel.ets'), 'utf8');
const header = fs.readFileSync(path.join(root, 'entry/src/main/ets/components/ime/ImeHeaderBar.ets'), 'utf8');
const panel = fs.readFileSync(path.join(root, 'entry/src/main/ets/pages/InputMethodPanel.ets'), 'utf8');

function between(text, start, end) {
  const from = text.indexOf(start);
  assert.ok(from >= 0, `marker not found: ${start}`);
  const to = end === undefined ? text.length : text.indexOf(end, from + start.length);
  assert.ok(to > from, `end marker not found after: ${start}`);
  return text.slice(from, to);
}

// Match the dedicated return cell and omit the normal keyboard header.
const tab = between(src, 'export struct EmojiTab', 'export struct ImeEmojiPanel');
assert.ok(tab.includes("Text('返回')") && tab.includes('this.back ? ImeTheme.functionKey'));
assert.ok(!tab.includes('ImeTheme.accent') && tab.includes('.height(44)'));
assert.ok(panel.includes("this.panel !== '剪贴板' && this.panel !== '表情'"));
assert.ok(panel.includes("['剪贴板', '表情'].includes(this.panel) ? HEADER_HEIGHT"));
assert.ok(src.includes("EmojiTab({ label: '返回', glyph: '←', back: true, onTap: () => { this.panel = '' } })"),
  'return key still closes the panel (this.panel = \'\')');
assert.ok(tab.includes(".accessibilityText(this.label)"), 'return key keeps accessibility label');
assert.ok(tab.includes("this.label === '最近'") && tab.includes('Circle().width(19)') && tab.includes('Polyline().width(19)'));
assert.ok(src.includes("SymbolGlyph($r('sys.symbol.delete_left'))") && src.includes('.onClick(() => this.editEmoji())'));

// --- 2. Panel height cap ---
assert.ok(/EMOJI_PANEL_MAX_HEIGHT[^\n]*=\s*\d+/.test(src), 'height cap constant exists');
assert.ok(src.includes(".constraintSize({ maxHeight: EMOJI_PANEL_MAX_HEIGHT })"), 'root column clamps height');

// --- 3. Separate emoji and kaomoji grids, including filtered recents ---
const catalogSource = between(src, 'const RECENT_DEFAULT', 'const EMOJI_PANEL_MAX_HEIGHT');
const methods = between(src, 'private isKaomojiCategory()', '@State private gridWidth') +
  between(src, 'private columns()', 'private gridKey');
const { catalog, sizing, faces, tabs } = require('node:vm').runInNewContext(require('node:module').stripTypeScriptTypes(
  `${catalogSource} class Grid { ${methods} }
  ({ catalog: GROUPS, sizing: new Grid(), faces: FACE_GROUPS, tabs: FACE_TABS })`));
const face = faces.at(-1)[0];
Object.assign(sizing, {category:'最近', gridWidth:320, faceIndex:-1, recent:['🌦️', '[笑]', face, face, '❤️‍🩹']});
assert.deepEqual(Array.from(sizing.items().slice(0, 2)), ['🌦️', '❤️‍🩹']);
assert.ok(!sizing.items().includes(face) && !sizing.items().includes('[笑]'));
assert.equal(sizing.columns(), 7); assert.equal(sizing.glyphSizeFor(), 28);
sizing.category = '颜文字';
assert.equal(sizing.items()[0], face); assert.equal(sizing.items().filter(x => x === face).length, 1);
assert.ok(!sizing.items().includes('❤️‍🩹') && !sizing.items().includes('[笑]'));
assert.equal(sizing.columns(), 4); assert.equal(sizing.glyphSizeFor(), 14);
assert.ok(src.includes('.height(this.isKaomojiCategory() ? 48 : 44).maxLines(2)'));
assert.ok(src.includes('Text(value).fontSize(`${this.glyphSizeFor()}vp`)'));
for (const [width, expected] of [[240,[2,5]],[320,[4,7]],[443,[5,8]],[444,[5,8]],[459,[5,8]],[460,[6,8]],[640,[8,10]],[1024,[8,17]],[1600,[8,18]]]) {
  sizing.gridWidth = width;
  assert.deepEqual(['颜文字','常用'].map(category => { sizing.category = category; return sizing.columns(); }), expected);
}

// --- 4. Expanded data: extras present, merged without duplicates ---
const segmenter = new Intl.Segmenter('zh', {granularity:'grapheme'});
for (const [name, example] of [['爱心情感','❤️‍🩹'],['天气星空','🌦️'],['标记符号','1️⃣']]) {
  const entries = catalog.find(([label]) => label === name)[1];
  assert.ok(entries.includes(example));
  assert.equal(new Set(entries).size, entries.length);
  for (const entry of entries) assert.equal([...segmenter.segment(entry)].length, 1, entry);
}
assert.ok(src.includes('const EMOJI_EXTRA'), 'emoji extras block exists');
assert.equal(src.match(/const KAOMOJI_EXTRA\b/g)?.length, 1, 'only one kaomoji extension table');
assert.ok(!catalog.some(([name]) => name === '微信表情'));
assert.equal(tabs.length, faces.length); assert.equal(tabs.at(-1), '全部');
assert.ok(src.includes("EMOJI_EXTRA[entry[0]] ?? []"), 'extras merged into groups');
assert.ok(src.includes("e[0] === '颜文字'"), 'kaomoji extras appended to kaomoji group');

// Parse the string literals out of the data section and check counts + dedupe.
// Per-group dedupe check: split each group block and ensure no duplicates
// WITHIN a group (cross-group repeats like a glyph in both 常用 and 笑脸 are
// the pre-existing design; the merge only dedupes inside each group).
const dataSection = between(src, 'const GROUPS', 'const KNOWN');
const groupBlocks = dataSection.split(']],').slice(0, -1);
assert.ok(groupBlocks.length >= 8, `all group blocks found (got ${groupBlocks.length})`);
for (const block of groupBlocks) {
  const strings = block.match(/"[^"\n]+"|'[^'\n]+'/g) || [];
  const values = strings.map((s) => s.slice(1, -1));
  const seen = new Set();
  let dupes = 0;
  for (const value of values) {
    if (seen.has(value)) dupes++;
    seen.add(value);
  }
  assert.equal(dupes, 0, `no duplicates within a group (found ${dupes} in: ${block.slice(0, 40)})`);
}
const values = groupBlocks.flatMap((b) => (b.match(/"[^"\n]+"|'[^'\n]+'/g) || []).map((s) => s.slice(1, -1)));
assert.ok(values.length >= 500, `data volume expanded (got ${values.length} string literals >= 500)`);
// Kaomoji class: plenty of long kaomoji strings in the merged data.
const kaomojiCount = values.filter((v) => /^[\x20-\x7e\u0080-\uffff\u0300-\u036f\u1f300-\u1f9ff\u2000-\u206f]+$/.test(v) && /[(\[｛]/.test(v) && v.length >= 3 && !/^[\ud83c-\udbff][\udc00-\udfff]/.test(v)).length;
assert.ok(kaomojiCount >= 150, `kaomoji-class items plentiful (got ${kaomojiCount} >= 150)`);

// --- 5. Tab-switch animation ---
assert.ok(src.includes('@State pageEnter'), 'pageEnter state exists');
assert.ok(src.includes('this.pageEnter++'), 'pageEnter bumps per switch');
assert.ok(src.includes('TransitionEffect.OPACITY'), 'opacity transition present');
assert.ok(src.includes('TransitionEffect.translate'), 'translate transition present');
assert.ok(src.includes("@LocalStorageProp('imeReducedMotion') reducedMotion"));
assert.ok(src.includes('this.reducedMotion ? TransitionEffect.IDENTITY :'));
assert.ok(src.includes('duration: this.reducedMotion ? 0 : 180'));
assert.ok(src.includes('this.pageEnter}'), 'grid key includes pageEnter so transition replays');

// --- 6. Both modes have their own tabs ---
assert.ok(src.includes("['颜文字', ["), 'kaomoji class group intact');
assert.ok(faces.length > 6 && faces.every(group => group.length > 0));
assert.ok(src.includes(".columnsTemplate('1fr '.repeat(this.columns()).trim())"), 'grid uses measured column count');

const show = between(src, 'private show(category:', '  build()');
const reveal = show.indexOf('tabScroller.scrollToIndex(tabIndex, false, ScrollAlign.CENTER)');
assert.ok(reveal >= 0 && reveal < show.indexOf('if (category !== this.category) this.selectCategory(category)'));
assert.ok(src.includes("this.show('最近', 0)") && src.includes('this.show(label, index + 1)'));
assert.ok(src.includes("ForEach(['Emoji', '颜文字']") && src.includes('this.switchMode(index === 1)'));
assert.ok(src.includes('this.showFace(-1)') && src.includes('this.showFace(index)'));
assert.ok(src.includes("this.selectCategory(faces ? '颜文字' : EMOJI_TABS[0])"));
assert.ok(src.includes('List({ space: 4, scroller: this.tabScroller })'));
// The bottom band is outside the hit-testable Stack.
assert.ok(!panel.includes('emojiExtend()'), 'emoji tabs cannot extend into the bottom band');
assert.ok(panel.includes(".backgroundColor(this.panel === '表情' ? ImeTheme.keyboard : Color.Transparent)"),
  'reserved band paints the emoji background separately');
assert.ok(panel.includes("ImeEmojiPanel({ panel: $panel"), 'host wiring preserved');

console.log('ime-emoji-panel: all assertions passed');

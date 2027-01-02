// node scripts/test-ime-candidate-scroll.cjs [path to TypeScript]
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { stripTypeScriptTypes } = require('node:module');
const source = fs.readFileSync(path.join(__dirname, '../entry/src/main/ets/components/ime/ImeHeaderBar.ets'), 'utf8');
function between(text, start, end) {
  const from = text.indexOf(start), to = text.indexOf(end, from + start.length);
  assert.ok(from >= 0 && to > from, `${start} ... ${end}`);
  return text.slice(from, to);
}
const candidate = between(source, 'struct Candidates {', '\n@Component\nexport struct ImeExpandedCandidates');
const paging = between(source, '  private candidatePitch()', '  @Builder railIcon(');
let loads = 0;
const Pager = Function('session', stripTypeScriptTypes(`const Curve = { EaseOut: 'ease-out' }; class Pager { ${paging} }`) + '; return Pager;')({
  loadMoreCandidates() { loads++; }
});
const pager = new Pager();
pager.viewportHeight = 207;
let offset = 276; // Finger drag, independent of the last button tap.
pager.scroller = {
  isAtEnd: () => offset >= 506,
  currentOffset: () => ({ yOffset: offset }),
  scrollTo: ({ yOffset, animation }) => {
    assert.deepEqual(animation, pager.reducedMotion ? false : { duration: 160, curve: 'ease-out' });
    offset = Math.min(506, Math.max(0, yOffset));
  },
};
pager.page(1);
assert.equal(offset, 276 + 5 * 40, 'next page starts from the finger scroll position');
for (let i = 0; i < 5; i++) pager.page(1);
pager.page(-1);
assert.equal(offset, 506 - 5 * 40, 'one Up always moves away from the lower edge');
pager.viewportHeight = 145;
pager.reducedMotion = true;
pager.page(-1);
assert.equal(offset, 306 - 3 * 40, 'compact keyboard moves only three complete rows');
pager.viewportHeight = 317;
offset = 0;
pager.page(1);
assert.ok(Math.abs(offset - 317) < 1e-6, 'six fractional rows fill the tall viewport');
pager.page(-1);
assert.ok(offset < 1e-6);
offset = 20;
pager.page(-1);
assert.equal(offset, 0);
loads = 0;
pager.scroller.isAtEnd = () => true; // Filtered grid shorter than its viewport.
pager.page(-1);
assert.equal(loads, 0);
pager.page(1);
assert.equal(loads, 1, 'Down requests a continuation even without a new reach-end event');
const methods = between(candidate, '  private baseLabels()', '  private choose(') +
  between(candidate, '  private removeActive', '  private touch(') +
  between(candidate, '  private touch(', '  private fontVp()') +
  between(candidate, '  private fontVp()', '  @Builder chip(');
const js = stripTypeScriptTypes(`
function createRail() {
interface CandidateItem { text: string; index: number }
interface LiveRow { id: string; text: string }
class Rail {
  stripScroller = { offset: 0, scrollTo({xOffset}: {xOffset: number}) { this.offset = xOffset }, currentOffset() { return { xOffset: this.offset, yOffset: 0 } } };
  scroller = undefined;
  previousStripLabels: CandidateItem[] = [];
  lastComposition = '';
  live = false; rows: LiveRow[] = []; candidateSize = 1; words: string[] = [];
  english: string[] = []; chinese = true; expanded = false; lockedPrefix = '';
  lockedRows: string[] = []; singleOnly = false; trackWidth = 100; pressedIndex = -1;
  reducedMotion = false; composition = ''; downId = -1; downX = 0; downY = 0;
  dragged = false; downAt = 0; chosenAt = 0; suppressedClickAt = 0;
  activeIds: number[] = []; roundCancelled = false; downScrollX = 0; downScrollY = 0;
  selected: Array<[number, string]> = [];
  ${methods}
  private choose(index: number, text: string): void { this.selected.push([index, text]); }
}
return new Rail();
}`);
const rail = Function('TouchType', 'session', 'imeStorage', `${js}; return createRail();`)(
  { Down: 0, Move: 1, Up: 2, Cancel: 3 }, { actorCandidateLabel: (row) => row.text },
  { get: key => key === 'touchEpoch' ? 1 : undefined });
// Isolate display filtering from decoder limits; preserve source indices across T9 controls.
const grid = new rail.constructor();
grid.expanded = true;
grid.words = Array.from({ length: 72 }, (_, i) => String.fromCodePoint(0x4e00 + i));
assert.equal(grid.visibleLabels().length, 72);
grid.live = true;
grid.rows = grid.words.map((text, i) => ({ id: String(i + 1), text }));
grid.rows.splice(16, 0, { id: 't9:ni', text: 'ni' });
grid.rows.push({ id: 'segment:0', text: '你' });
assert.equal(grid.visibleLabels().length, 73);
assert.deepEqual(grid.visibleLabels().at(-1), { index: 73, text: '你' });
grid.singleOnly = true;
assert.equal(grid.visibleLabels().length, 73);
rail.words = ['你', '你好世界', 'longword'];
rail.candidateSourceChanged();
assert.deepEqual(rail.visibleLabels().map((item) => item.index), [0, 1, 2]);
const widths = rail.visibleLabels().map((item) => rail.chipWidth(item));
assert.ok(widths[0] !== widths[1], 'candidate chips keep label-dependent widths');
rail.trackWidth = 480;
assert.equal(rail.spanWidth('你好'), 80);
assert.equal(rail.spanWidth('你好世界'), 160);
assert.ok(rail.wide('长'.repeat(30)));
rail.trackWidth = 200;
assert.equal(rail.cell(), 200 / 3);
rail.trackWidth = 100;
assert.ok(widths.reduce((sum, width) => sum + width, 0) > rail.trackWidth,
  'candidate content extends beyond one viewport');

rail.stripScroller.offset = 73;
rail.words = ['新', '会话'];
rail.candidateSourceChanged();
assert.equal(rail.stripScroller.offset, 0, 'replacement candidates reset to the leading edge');
rail.stripScroller.offset = 41;
rail.words = ['新', '会话', '追加'];
rail.candidateSourceChanged();
assert.equal(rail.stripScroller.offset, 41, 'appending a fetched page preserves the current position');
rail.composition = 'xin';
rail.compositionChanged();
assert.equal(rail.stripScroller.offset, 0, 'a new composition resets the strip');

function touch(type, x, y = 0, id = 1, index = 1, text = '会话') {
  rail.touch({ type, changedTouches: [{ id, x, y }] }, index, text);
}
touch(0, 20);
assert.equal(rail.pressedIndex, 1);
assert.deepEqual(rail.selected, [], 'a held press does not select before release');
touch(2, 24);
assert.deepEqual(rail.selected, [[1, '会话']], 'a small finger drift remains a tap');
touch(0, 20);
touch(1, 40);
touch(1, 20);
touch(2, 20);
assert.deepEqual(rail.selected, [[1, '会话']], 'a drag that returns to its origin cannot activate a candidate');
assert.ok(rail.suppressedClickAt > 0, 'a drag arms click suppression for the synthesized touch-up click');
touch(0, 20);
touch(3, 20);
assert.equal(rail.pressedIndex, -1, 'cancel clears the pressed state');
// A second finger covering the first cancels the whole round: neither
// finger's release may select, and the next fresh press taps normally.
touch(0, 20);
touch(0, 60, 0, 2, 2, '追加');
assert.equal(rail.pressedIndex, -1, 'second finger clears the pressed state');
assert.equal(rail.roundCancelled, true, 'second finger cancels the round');
touch(2, 24);
assert.deepEqual(rail.selected, [[1, '会话']], 'first finger release after multi-touch does not select');
touch(2, 60, 0, 2, 2, '追加');
assert.deepEqual(rail.selected, [[1, '会话']], 'second finger release after multi-touch does not select');
assert.equal(rail.roundCancelled, false, 'round ends once every tracked finger lifts');
touch(0, 20);
touch(2, 22);
assert.deepEqual(rail.selected, [[1, '会话'], [1, '会话']], 'a fresh press after multi-touch selects normally');
// A second finger landing mid-drag (first finger still down) also cancels.
touch(0, 20);
touch(1, 60);
rail.trackTouch({ type: 0, changedTouches: [{ id: 1, x: 20, y: 0 }] });
touch(0, 80, 0, 2, 2, '追加');
assert.equal(rail.roundCancelled, true, 'second finger during a drag cancels the round');
touch(2, 26);
touch(2, 80, 0, 2, 2, '追加');
assert.deepEqual(rail.selected, [[1, '会话'], [1, '会话']], 'neither finger selects after a mid-drag second finger');
// Scroll takeover: the strip moved under a held finger, and the pressed
// chip never receives its Up; the scrolled flag alone blocks the click
// synthesized under the finger, but a fresh tap still selects.
touch(0, 20);
rail.stripScroller.offset = 200;
rail.scrollMoved();
assert.equal(rail.dragged, true, 'content scrolling under a held finger marks the press dragged');
assert.equal(rail.pressedIndex, -1);
rail.chooseFromClick(1, '会话');
assert.deepEqual(rail.selected, [[1, '会话'], [1, '会话']], 'scroll-takeover click under the finger does not select');
rail.trackTouch({ type: 2, changedTouches: [{ id: 1, x: 20, y: 0 }] });
rail.stripScroller.offset = 0;
touch(0, 20);
touch(2, 22);
assert.deepEqual(rail.selected, [[1, '会话'], [1, '会话'], [1, '会话']], 'a fresh tap after scroll takeover selects normally');
// Accessibility (non-touch) activation outside the suppression window
// still selects through the click path.
rail.suppressedClickAt = 0;
rail.chooseFromClick(1, '会话');
assert.deepEqual(rail.selected.at(-1), [1, '会话'], 'accessibility click still selects');

assert.doesNotMatch(candidate, /stripPages|enablePaging\(!this\.expanded\)/);
assert.match(candidate, /Scroll\(this\.expanded \? this\.scroller : this\.stripScroller\)/);
assert.match(candidate, /Row\(\{ space: 2 \}\)[\s\S]*ForEach\(this\.visibleLabels\(\)/);
assert.match(candidate, /\.enablePaging\(false\)/);
assert.match(candidate, /\.edgeEffect\(EdgeEffect\.Spring\)/);
assert.match(candidate, /onReachEnd\(\(\) => \{ if \(!this\.live\) session\.loadMoreCandidates\(\) \}\)/);
assert.equal(candidate.split('.onClick((e: ClickEvent) => this.chooseFromClick(item.index, item.text, e.source))').length - 1, 3);
assert.match(candidate, /\.onTouch\(\(e: TouchEvent\) => this\.touch/);
assert.match(candidate, /if \(Date\.now\(\) - this\.suppressedClickAt < 400\) return/);
assert.doesNotMatch(candidate, /stripScroller\.isScrolling\(\)/, 'Scroller has no scrolling-state API; drag suppression covers its synthesized click');
assert.match(candidate, /Blank\(\)\.width\(Math\.max\(0, this\.trackWidth \/ 2 - 4\)\)/, 'half-viewport tail lets the last candidate reach the left-hand resting position');
assert.match(candidate, /@LocalStorageProp\('imeReducedMotion'\) reducedMotion/);
assert.match(candidate, /\.scale\(\{ x: this\.pressedIndex === item\.index && !this\.reducedMotion/);
assert.ok(candidate.includes('.backgroundColor(item.index === 0 || this.pressedIndex === item.index ? ImeTheme.key : Color.Transparent)'));
assert.match(candidate, /\.shadow\(this\.pressedIndex === item\.index\s+\? \{ radius: 5,[^\n]+\s+: \{ radius: 0, color: Color\.Transparent/);
console.log('IME candidate rail PASS: continuous variable-width scroll, append/replacement reset, tap/drag arbitration, edge fetch and reduced-motion press feedback');

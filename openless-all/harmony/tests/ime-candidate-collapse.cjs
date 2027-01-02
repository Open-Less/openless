// Regression: expanded candidate panel ('候选') must collapse only when the
// *active* candidate source is truly cleared, and scroll residue must be
// reset. Extracts the real Candidates methods (baseLabels .. compositionChanged)
// from ImeHeaderBar.ets and runs them; no logic is re-implemented here.
// Run: node tests/ime-candidate-collapse.cjs
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { stripTypeScriptTypes } = require('node:module');

const root = path.resolve(__dirname, '..');
const srcPath = path.join(root, 'entry/src/main/ets/components/ime/ImeHeaderBar.ets');
const src = fs.readFileSync(srcPath, 'utf8');

function between(text, start, end) {
  const from = text.indexOf(start);
  assert.ok(from >= 0, `marker not found: ${start}`);
  const to = text.indexOf(end, from + start.length);
  assert.ok(to > from, `end marker not found after: ${start}`);
  return text.slice(from, to);
}

const methods = between(src, '  private baseLabels()', '  private choose(');
assert.ok(methods.includes('candidateSourceChanged'), 'candidateSourceChanged must be in extracted region');
assert.ok(methods.includes('compositionChanged'), 'compositionChanged must be in extracted region');
assert.ok(methods.includes('visibleLabels'), 'visibleLabels must be in extracted region');

const js = stripTypeScriptTypes(`
function createRail() {
interface CandidateItem { text: string; index: number }
interface LiveRow { id: string; text: string }
function fakeScroller() {
  return {
    xOffset: 0, yOffset: 0,
    scrollTo(o: { xOffset: number; yOffset: number }) { this.xOffset = o.xOffset; this.yOffset = o.yOffset; },
    currentOffset() { return { xOffset: this.xOffset, yOffset: this.yOffset }; }
  };
}
class Rail {
  stripScroller = fakeScroller();
  scroller: any = fakeScroller();
  previousStripLabels: CandidateItem[] = [];
  previousBaseCount = 0;
  lastComposition = '';
  live = false; rows: LiveRow[] = []; words: string[] = [];
  english: string[] = []; chinese = true; expanded = true; panel = '候选';
  lockedPrefix = ''; lockedRows: string[] = []; singleOnly = false;
  composition = ''; loading = false;
  pressedIndex = -1; downId = -1; activeIds: number[] = []; roundCancelled = false;
  dragged = false; suppressedClickAt = 0;
  ${methods}
}
return new Rail();
}
`);

const sessionStub = { actorCandidateLabel: (row) => row.text, nativeRail: () => false };
function evalRail() {
  return Function('session', `${js}; return createRail();`)(sessionStub);
}

let passed = 0, failed = 0;
function check(name, fn) {
  try { fn(); passed++; console.log(`PASS ${name}`); }
  catch (e) { failed++; console.log(`FAIL ${name}: ${e.message}`); }
}

// 1. Real clear of active source (legacy Chinese words) collapses + resets scroll.
check('real-clear-collapses-and-resets-scroll', () => {
  const r = evalRail();
  r.words = ['你好', '世界'];
  r.candidateSourceChanged();
  r.stripScroller.scrollTo({ xOffset: 50, yOffset: 0 });
  r.scroller.scrollTo({ xOffset: 0, yOffset: 120 });
  r.words = [];
  r.candidateSourceChanged();
  assert.equal(r.panel, '', 'expanded panel must collapse when active source fully cleared');
  assert.equal(r.stripScroller.xOffset, 0, 'strip scroll residue cleared');
  assert.equal(r.scroller.yOffset, 0, 'expanded grid scroll residue cleared');
});

// 2. Loading guards: temp empty while loading must not collapse, and the
// settled snapshot must survive the blank window untouched.
check('loading-temp-empty-does-not-collapse', () => {
  const r = evalRail();
  r.words = ['你好', '世界'];
  r.candidateSourceChanged();
  r.loading = true;
  r.words = [];
  r.candidateSourceChanged();
  assert.equal(r.panel, '候选', 'loading window must not collapse the panel');
  assert.deepEqual(r.previousStripLabels.map((i) => i.text), ['你好', '世界'],
    'loading blank must not overwrite the settled snapshot');
  assert.equal(r.previousBaseCount, 2, 'loading blank must not overwrite settled base count');
  r.words = ['新词'];
  r.loading = false;
  r.loadingChanged();
  assert.equal(r.panel, '候选', 'refilled source keeps panel open');
  assert.deepEqual(r.previousStripLabels.map((i) => i.text), ['新词'],
    'loading end settles the refilled snapshot');
});

// 2b. Loading blank window must not reset scroll: resetStrip is deferred
// to the settled re-evaluation, not run against the transient empty list.
check('loading-blank-preserves-scroll', () => {
  const r = evalRail();
  r.words = ['你好', '世界'];
  r.candidateSourceChanged();
  r.stripScroller.scrollTo({ xOffset: 40, yOffset: 0 });
  r.scroller.scrollTo({ xOffset: 0, yOffset: 110 });
  r.loading = true;
  r.words = [];
  r.candidateSourceChanged();
  assert.equal(r.stripScroller.xOffset, 40, 'loading blank must not reset strip scroll');
  assert.equal(r.scroller.yOffset, 110, 'loading blank must not reset expanded scroll');
  assert.equal(r.panel, '候选');
});

// 2c. Loading ends still empty: the loading-end watch re-evaluates against
// the preserved snapshot and must collapse (and reset scroll residue).
check('loading-end-still-empty-collapses', () => {
  const r = evalRail();
  r.words = ['你好', '世界'];
  r.candidateSourceChanged();
  r.stripScroller.scrollTo({ xOffset: 50, yOffset: 0 });
  r.scroller.scrollTo({ xOffset: 0, yOffset: 120 });
  r.loading = true;
  r.words = [];
  r.candidateSourceChanged();
  assert.equal(r.panel, '候选', 'still loading: no collapse yet');
  r.loading = false;
  r.loadingChanged();
  assert.equal(r.panel, '', 'loading finished empty must collapse the expanded panel');
  assert.equal(r.stripScroller.xOffset, 0, 'settled clear resets strip scroll');
  assert.equal(r.scroller.yOffset, 0, 'settled clear resets expanded scroll');
});

// 2d. Mounted already-expanded with candidates present: aboutToAppear must
// seed the snapshot, so a later clear after the first expansion collapses.
check('initial-mount-with-candidates-then-clear-collapses', () => {
  const r = evalRail();
  r.words = ['你好', '世界'];
  r.aboutToAppear();
  assert.deepEqual(r.previousStripLabels.map((i) => i.text), ['你好', '世界'],
    'aboutToAppear seeds previousStripLabels from already-present candidates');
  assert.equal(r.previousBaseCount, 2, 'aboutToAppear seeds previousBaseCount');
  r.scroller.scrollTo({ xOffset: 0, yOffset: 70 });
  r.words = [];
  r.candidateSourceChanged();
  assert.equal(r.panel, '', 'first clear after mount-time seeding must collapse');
  assert.equal(r.scroller.yOffset, 0);
});

// 3. Pagination append: growing source keeps panel + scroll position.
check('pagination-append-keeps-panel-and-scroll', () => {
  const r = evalRail();
  r.words = ['甲', '乙'];
  r.candidateSourceChanged();
  r.scroller.scrollTo({ xOffset: 0, yOffset: 90 });
  r.words = ['甲', '乙', '丙', '丁'];
  r.candidateSourceChanged();
  assert.equal(r.panel, '候选');
  assert.equal(r.scroller.yOffset, 90, 'append preserves expanded scroll');
});

// 4. English active source: english cleared collapses (words is not active source fallback here since words empty).
check('english-active-source-clear-collapses', () => {
  const r = evalRail();
  r.chinese = false;
  r.english = ['hello', 'world'];
  r.words = [];
  r.candidateSourceChanged();
  r.english = [];
  r.candidateSourceChanged();
  assert.equal(r.panel, '', 'english source fully cleared must collapse');
});

// 5. Live actor source: rows cleared collapses.
check('live-rows-clear-collapses', () => {
  const r = evalRail();
  r.live = true;
  r.rows = [{ id: '1', text: '你好' }, { id: '2', text: '世界' }];
  r.candidateSourceChanged();
  r.rows = [];
  r.candidateSourceChanged();
  assert.equal(r.panel, '', 'live rows fully cleared must collapse');
});

// 6. Filter temp window: visible empty (locked probe pending / length filter) but base non-empty => no collapse.
check('filter-empty-window-does-not-collapse', () => {
  const r = evalRail();
  r.words = ['你好世界'];
  r.candidateSourceChanged();
  assert.equal(r.visibleLabels().length, 1);
  r.lockedPrefix = 'ni';
  r.lockedRows = [];
  r.candidateSourceChanged();
  assert.equal(r.visibleLabels().length, 0, 'locked filter empties visible list');
  assert.equal(r.baseLabels().length, 1, 'base source still present');
  assert.equal(r.panel, '候选', 'filtered-empty temp window must not collapse');
});

// 6b. Filter-then-true-clear: once the visible snapshot has emptied under
// a filter (base still non-empty), clearing the *base* source afterwards
// must still collapse — the settled base count, not the emptied visible
// snapshot, is what makes this detectable.
check('filter-then-base-clear-collapses', () => {
  const r = evalRail();
  r.words = ['你好世界'];
  r.candidateSourceChanged();
  r.lockedPrefix = 'ni';
  r.lockedRows = [];
  r.candidateSourceChanged();
  assert.equal(r.visibleLabels().length, 0);
  assert.equal(r.baseLabels().length, 1, 'base still present under filter');
  assert.equal(r.panel, '候选', 'filter-empty with base present must not collapse');
  r.words = [];
  r.candidateSourceChanged();
  assert.equal(r.baseLabels().length, 0);
  assert.equal(r.panel, '', 'base truly cleared after filtering must collapse');
});

// 6c. Single-Han filter empties the visible list but the base is non-empty:
// no collapse; clearing the base afterwards collapses.
check('single-han-filter-empty-then-base-clear', () => {
  const r = evalRail();
  r.words = ['中国', '人民'];
  r.candidateSourceChanged();
  r.singleOnly = true;
  r.candidateSourceChanged();
  assert.equal(r.visibleLabels().length, 0, 'singleOnly filters multi-Han candidates out');
  assert.equal(r.baseLabels().length, 2, 'base source still present');
  assert.equal(r.panel, '候选', 'filter-empty with base present must not collapse');
  r.words = [];
  r.candidateSourceChanged();
  assert.equal(r.panel, '', 'base cleared after single-Han filtering must collapse');
});

// 7. Non-candidate panels untouched, including across a loading-end event.
check('non-candidate-panel-not-cleared', () => {
  const r = evalRail();
  r.panel = '工具';
  r.words = ['你好'];
  r.candidateSourceChanged();
  r.words = [];
  r.candidateSourceChanged();
  assert.equal(r.panel, '工具', 'non-candidate panel must be preserved');
  const r2 = evalRail();
  r2.panel = '工具';
  r2.words = ['你好'];
  r2.candidateSourceChanged();
  r2.loading = true;
  r2.words = [];
  r2.candidateSourceChanged();
  r2.loading = false;
  r2.loadingChanged();
  assert.equal(r2.panel, '工具', 'loading-end re-evaluation must not touch non-candidate panels');
});

// 8. Replacement (new composition candidates) resets expanded grid scroll residue.
check('replacement-resets-expanded-scroll', () => {
  const r = evalRail();
  r.words = ['旧', '词'];
  r.candidateSourceChanged();
  r.scroller.scrollTo({ xOffset: 0, yOffset: 200 });
  r.stripScroller.scrollTo({ xOffset: 33, yOffset: 0 });
  r.words = ['新', '词组'];
  r.candidateSourceChanged();
  assert.equal(r.panel, '候选', 'replacement is not a clear');
  assert.equal(r.scroller.yOffset, 0, 'expanded scroll reset on replacement');
  assert.equal(r.stripScroller.xOffset, 0, 'strip scroll reset on replacement');
});

// 9. compositionChanged on expanded instance resets expanded scroller (new composition).
check('composition-change-resets-expanded-scroll', () => {
  const r = evalRail();
  r.words = ['你好'];
  r.composition = 'ni';
  r.lastComposition = '';
  r.scroller.scrollTo({ xOffset: 0, yOffset: 80 });
  r.compositionChanged();
  assert.equal(r.scroller.yOffset, 0, 'composition change resets expanded scroll residue');
});

// 10. R55 Han retained: source uses Unified_Ideograph; singleOnly keeps single Han only (real methods).
check('single-toggle-resets-position-and-press-not-source-index', () => {
  const r = evalRail();
  r.words = ['你好', '你', '你们', '尼']; r.composition = 'ni'; r.aboutToAppear();
  r.scroller.yOffset = 184; r.pressedIndex = 2; r.downId = 5; r.activeIds = [5];
  r.singleOnly = true; r.singleModeChanged();
  assert.equal(r.scroller.yOffset, 0); assert.equal(r.pressedIndex, -1); assert.equal(r.downId, -1);
  assert.deepEqual(r.previousStripLabels.map(item => item.index), [1, 3]);
  assert.equal(r.composition, 'ni'); assert.equal(r.panel, '候选');
  r.scroller.yOffset = 46; r.words.push('泥'); r.candidateSourceChanged();
  assert.equal(r.scroller.yOffset, 46);
  r.singleOnly = false; r.singleModeChanged();
  assert.equal(r.scroller.yOffset, 0); assert.equal(r.previousStripLabels.length, 5);
});
check('empty-single-filter-keeps-base-through-loading', () => {
  const r = evalRail();
  r.words = ['你好']; r.aboutToAppear(); r.singleOnly = true; r.singleModeChanged();
  assert.equal(r.panel, '候选'); assert.equal(r.previousStripLabels.length, 0);
  r.loading = true; r.words = []; r.singleOnly = false; r.singleModeChanged();
  assert.equal(r.previousBaseCount, 1);
  r.loading = false; r.loadingChanged(); assert.equal(r.panel, '');
  assert.ok(src.includes("@LocalStorageProp('expandedSingleOnly') @Watch('singleModeChanged')"));
});
check('r55-han-single-filter-retained', () => {
  assert.ok(src.includes('\\p{Unified_Ideograph}'), 'R55 Unified_Ideograph check must remain');
  const r = evalRail();
  r.expanded = true;
  r.singleOnly = true;
  r.chinese = true;
  r.words = ['中', '中国', '文'];
  const texts = r.visibleLabels().map((i) => i.text);
  assert.deepEqual(texts, ['中', '文'], 'singleOnly keeps single Han scalars only');
});

// 11. R54 redaction retained: otpChip generic copy, no otp value reference.
check('r54-otp-redaction-retained', () => {
  const region = between(src, 'otpChip()', 'build()');
  assert.ok(region.includes('验证码已就绪，点按填入'), 'generic OTP copy retained');
  assert.ok(!region.includes('this.otp'), 'otpChip must not reference the verification value');
  assert.ok(!/\d{4,}/.test(region.match(/Text\('[^']*'\)/)?.[0] || ''), 'no digit code plaintext in chip text');
});

// 13. Loading watch + mount seeding are wired in the real source (the
// behavioral checks above exercise the extracted methods; this pins the
// decorator/lifecycle wiring that extraction cannot show).
check('loading-watch-and-mount-seeding-wired', () => {
  assert.ok(src.includes("@LocalStorageProp('candidatesLoading') @Watch('loadingChanged') loading"),
    'loading prop must watch loadingChanged');
  assert.ok(methods.includes('loadingChanged'), 'extracted region must include loadingChanged');
  assert.ok(methods.includes('aboutToAppear'), 'extracted region must include aboutToAppear');
  const appear = between(src, '  aboutToAppear()', '  private loadingChanged()');
  assert.ok(appear.includes('previousStripLabels'), 'aboutToAppear must seed previousStripLabels');
  assert.ok(appear.includes('previousBaseCount'), 'aboutToAppear must seed previousBaseCount');
  const loadingFn = between(src, '  private loadingChanged()', '  private candidateSourceChanged()');
  assert.ok(loadingFn.includes('if (this.loading) return'), 'loadingChanged ignores the loading=true edge');
  assert.ok(loadingFn.includes('this.candidateSourceChanged()'), 'loading end re-evaluates the source');
  const sourceFn = between(src, '  private candidateSourceChanged()', '  private compositionChanged()');
  assert.ok(sourceFn.indexOf('if (this.loading) return') < sourceFn.indexOf('visibleLabels()'),
    'candidateSourceChanged must bail out during loading before touching the snapshot');
});

// 12. Header draft-empty collapse rule retained (only 候选 panel).
check('header-draft-empty-rule-retained', () => {
  assert.ok(src.includes("if (!this.draft && this.panel === '候选') this.panel = ''"),
    'header collapses only the candidate panel when draft empties');
});

console.log(`\nIME candidate collapse: ${passed} passed, ${failed} failed`);
process.exit(failed === 0 ? 0 : 1);

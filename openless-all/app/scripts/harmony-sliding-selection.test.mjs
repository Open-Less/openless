import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';
const read = (file) => readFileSync(new URL('../../harmony/entry/src/main/ets/' + file, import.meta.url), 'utf8');
function compile(source, globals = {}) {
  const exports = {};
  const clean = source.replace(/^@Component\n/gm, '')
    .replace(/@(StorageLink|Watch)\('[^']*'\)\s*/g, '').replace(/@(State|Prop)\s+/g, '');
  vm.runInNewContext(ts.transpileModule(clean, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText, { exports, ...globals });
  return exports;
}

test('Dock retains one sliding thumb; source filters delegate selection to official ChipGroup', () => {
  const kit = read('components/Kit.ets');
  const thumb = kit.slice(kit.indexOf('export struct SlidingSelection'), kit.indexOf('export struct CapsuleTrack'));
  assert.equal((thumb.match(/\.id\('single-selection-thumb'\)/g) ?? []).length, 1);
  assert.equal((thumb.match(/\.shadow\(/g) ?? []).length, 1);
  assert.match(thumb, /\.translate\(\{ x: this\.thumbX \}\)/);
  assert.match(thumb, /animateTo\(\{ duration: Motion\.indicator/);
  assert.doesNotMatch(thumb, /\.animation\(/, 'no implicit animation can replay from x=0');
  assert.match(thumb, /hitTestBehavior\(HitTestMode\.None\)/);
  const start = kit.indexOf('export struct CapsuleTrack');
  const track = kit.slice(start, kit.indexOf('\n}', start) + 2);
  assert.equal((track.match(/ChipGroup\(/g) ?? []).length, 1);
  assert.match(track, /selectedIndexes: \[this\.selected\], multiple: false/);
  assert.doesNotMatch(track, /SlidingSelection\(|ForEach\(|Button\(/);
  assert.doesNotMatch(track, /\.shadow\(|\.animation\(|backgroundColor\(index === this\.selected/);
  const dock = read('components/ProductNavigation.ets');
  assert.equal((dock.match(/SlidingSelection\(/g) ?? []).length, 1);
  const item = dock.slice(dock.indexOf('  item('), dock.indexOf('export struct DockMoreMenu'));
  assert.match(item, /backgroundColor\(Color\.Transparent\)/);
  assert.doesNotMatch(item, /\.shadow\(|\.animation\(/, 'old and new buttons can never cast selected shadows');
});

test('thumb geometry stays bounded for arbitrary window widths, rapid selection changes and hidden routes', () => {
  const source = read('components/Kit.ets');
  const start = source.indexOf('export struct SlidingSelection');
  const head = source.slice(start, source.indexOf('  build()', start)).replace('export struct SlidingSelection', 'export class SlidingSelection') + '\n}';
  const { SlidingSelection } = compile(head);
  const thumb = new SlidingSelection();
  for (const count of [3, 4]) {
    thumb.count = count;
    for (const width of [0, 180, 248, 365, 1024]) {
      thumb.trackWidth = width;
      assert.equal(thumb.slotWidth(), width / count);
      for (const index of [0, count - 1, 1, 0, 2, -1, 99]) {
        thumb.selected = index;
        const offset = thumb.targetX();
        assert.ok(offset >= 0 && offset + thumb.slotWidth() <= width + 1e-9);
      }
    }
  }
});

test('secondary route return snaps, while only direct primary switches animate; zero-width layout resets measurement', () => {
  const source = read('components/Kit.ets');
  const start = source.indexOf('export struct SlidingSelection');
  const head = source.slice(start, source.indexOf('  build()', start)).replace('export struct SlidingSelection', 'export class SlidingSelection') + '\n}';
  const Nav = { DOCK_MAIN: ['overview', 'vocab', 'style', 'settings'], dockSwitchRoute: 'settings' };
  const { SlidingSelection } = compile(head, {
    Nav,
    Motion: { indicator: 240 }, Curve: { Friction: 1 },
  });
  const thumb = new SlidingSelection();
  thumb.count = 4; thumb.selectionKey = 'overview'; thumb.aboutToAppear();
  let animations = 0;
  thumb.getUIContext = () => ({ animateTo(options, action) { animations++; action(); } });
  thumb.measureTrack(400);
  thumb.selectionKey = 'settings'; thumb.onSelectionKeyChange();
  assert.equal(animations, 1); assert.equal(thumb.thumbX, 300);
  Nav.dockSwitchRoute = '';
  thumb.selectionKey = 'vocab'; thumb.onSelectionKeyChange();
  assert.equal(animations, 1, 'programmatic root-to-root navigation must also snap');
  assert.equal(thumb.thumbX, 100);
  for (const secondary of ['translation', 'market', 'history', 'credentials']) {
    thumb.selectionKey = secondary; thumb.onSelectionKeyChange();
    // Reproduce prop watcher ordering: route arrives before selected.
    thumb.selected = 3;
    thumb.selectionKey = 'overview'; thumb.onSelectionKeyChange();
    assert.equal(thumb.thumbX, 0, 'return must never start at the secondary owner');
    thumb.selected = 0; thumb.onSelectedChange();
    assert.equal(animations, 1);
  }
  for (const [index, primary] of ['overview', 'vocab', 'style', 'settings'].entries()) {
    for (const routeFirst of [true, false]) {
      thumb.selectionKey = 'translation'; thumb.onSelectionKeyChange();
      thumb.selected = (index + 1) % 4;
      if (!routeFirst) { thumb.selected = index; thumb.onSelectedChange(); }
      thumb.selectionKey = primary; thumb.onSelectionKeyChange();
      if (routeFirst) { thumb.selected = index; thumb.onSelectedChange(); }
      assert.equal(thumb.thumbX, index * 100);
      assert.equal(animations, 1, 'every primary return snaps in either prop watcher order');
    }
  }
  thumb.measureTrack(0); assert.equal(thumb.measured, false);
  thumb.selectionKey = 'settings'; thumb.onSelectionKeyChange();
  assert.equal(animations, 1);
  thumb.selected = 3; thumb.measureTrack(320); assert.equal(thumb.thumbX, 240);
  thumb.measureTrack(Number.NaN); assert.equal(thumb.trackWidth, 320);
  thumb.reduceMotion = true; thumb.selectionKey = 'vocab'; thumb.onSelectionKeyChange();
  assert.equal(thumb.thumbX, 80); assert.equal(animations, 1);
});

test('deletion retains stable IDs through fade, then collapses height before pruning and exiting task mode', async () => {
  const source = read('pages/LibraryPages.ets');
  const methods = source.slice(source.indexOf('  private finishRemoval('), source.indexOf('  private rowTransition('));
  const storage = new Map();
  const { Page } = compile('export class Page { ' + methods + '\n}', {
    Store: { put: (key, value) => storage.set(key, value) },
    Motion: { quick: 160, base: 340 }, Curve: { EaseOut: 1, EaseInOut: 2 },
  });
  const page = new Page();
  page.viewActive = true;
  page.entries = [{ id: 'a' }, { id: 'b' }, { id: 'c' }];
  page.selectedIds = ['a', 'c']; page.fadingIds = []; page.collapsingIds = [];
  const steps = [];
  page.getUIContext = () => ({ animateTo(options, action) { action(); steps.push(options); } });
  const pending = page.applyConfirmedRemoval(['a', 'c']);
  assert.deepEqual(Array.from(page.entries, (row) => row.id), ['a', 'b', 'c'], 'never replace the list during fade');
  assert.deepEqual(Array.from(page.fadingIds), ['a', 'c']);
  assert.equal(page.collapsingIds.length, 0);
  assert.equal(steps[0].duration, 160);
  steps[0].onFinish();
  assert.deepEqual(Array.from(page.collapsingIds), ['a', 'c']);
  assert.equal(page.entries.length, 3, 'zero-height animation still owns the same mounted rows');
  assert.equal(steps[1].duration, 340);
  steps[1].onFinish(); await pending;
  assert.deepEqual(Array.from(page.entries, (row) => row.id), ['b']);
  assert.equal(page.selectedIds.length, 0);
  assert.equal(page.fadingIds.length, 0);
  assert.equal(storage.get('vocabSelecting'), false);
  const body = source.slice(source.indexOf('  narrowBody()'), source.indexOf('  wordRow('));
  assert.match(body, /height\(this\.collapsingIds\.indexOf\(entry\.id\) >= 0 \? 0 : 54\.5\)/);
  assert.match(body, /opacity\(this\.fadingIds\.indexOf\(entry\.id\) >= 0 \? 0 : 1\)/);
  assert.match(body, /\(entry: DictionaryEntry\) => entry\.id/);
  const single = source.slice(source.indexOf('  private async removeSelected('), source.indexOf('  private enterSelection('));
  assert.match(single, /await this\.applyConfirmedRemoval\(\[id\]\)/);
  assert.doesNotMatch(single, /this\.reload\(/);
});

test('zero-confirmation and destroyed-page removal do not mutate UI or strand completion', async () => {
  const source = read('pages/LibraryPages.ets');
  const methods = source.slice(source.indexOf('  private finishRemoval('), source.indexOf('  private rowTransition('));
  const { Page } = compile('export class Page { ' + methods + '\n}', {
    Store: { put() {} }, Motion: { quick: 160, base: 340 }, Curve: { EaseOut: 1, EaseInOut: 2 },
  });
  const page = new Page(); page.entries = [{ id: 'a' }]; page.selectedIds = ['a']; page.viewActive = true;
  let finish;
  page.getUIContext = () => ({ animateTo(options, action) { action(); finish = options.onFinish; } });
  await page.applyConfirmedRemoval([]);
  assert.equal(finish, undefined);
  const pending = page.applyConfirmedRemoval(['a']);
  page.viewActive = false; finish(); await pending;
  assert.equal(page.entries.length, 1, 'unmounted lifecycle never prunes UI state');
});

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';

const read = (file) => readFileSync(new URL('../../harmony/entry/src/main/ets/' + file, import.meta.url), 'utf8');
function compile(source, globals = {}) {
  const exports = {};
  const clean = source.replace(/^import .*;\n/gm, '').replace(/^@Component\n/gm, '')
    .replace(/@(StorageLink|Watch)\('[^']*'\)\s*/g, '').replace(/@(State|Prop)\s+/g, '');
  vm.runInNewContext(ts.transpileModule(clean, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText, { exports, ...globals });
  return exports;
}
function thumbClass(globals) {
  const source = read('components/Kit.ets');
  const start = source.indexOf('export struct SlidingSelection');
  return compile(source.slice(start, source.indexOf('  build()', start))
    .replace('export struct SlidingSelection', 'export class SlidingSelection') + '\n}', globals).SlidingSelection;
}

test('hidden Dock retains native host geometry and shadow nodes rather than collapsing or remounting', () => {
  const shell = read('components/AppShell.ets');
  assert.match(shell, /Stack\(\{ alignContent: Alignment\.BottomEnd \}\)/, 'a retained dock overlays content without consuming secondary-page space');
  assert.doesNotMatch(shell, /\.tabBar\(/, 'the native menu anchor must not be rebuilt by TabBar route updates');
  assert.doesNotMatch(shell, /barHeight\([^\n]*(?:dockHidden|usesRail|\?)/, 'visibility is not a geometry change');
  const builder = shell.slice(shell.indexOf('  floatingDock()'), shell.indexOf('  private handleKey('));
  assert.equal((builder.match(/ProductDock\(/g) ?? []).length, 1);
  assert.doesNotMatch(builder, /\bif\s*\(/, 'the shadow-bearing component must survive route and breakpoint changes');
  assert.match(builder, /\.visibility\(this\.dockHidden\(\) \? Visibility\.Hidden : Visibility\.Visible\)/);
  assert.match(builder, /\.enabled\(!this\.dockHidden\(\)\)/);
  for (const file of ['AppShell', 'ProductNavigation', 'Nav']) {
    const source = read('components/' + file + '.ets');
    assert.doesNotMatch(source, /setTimeout|setInterval|onAreaChange/);
    // TransitionEffect.animation configures insertion/removal; it is not a
    // component/AttributeModifier implicit animation of the retained dock.
    assert.doesNotMatch(builder, /\.animation\(/);
    if (file !== 'AppShell') assert.doesNotMatch(source, /\.animation\(/);
  }
  assert.match(shell, /\.transition\(TransitionEffect\.OPACITY\.combine\([\s\S]*?this\.reduceMotion \? 0 : 10[\s\S]*?duration: this\.reduceMotion \? 0 : 200, curve: Curve\.Friction/);
  const kit = read('components/Kit.ets');
  const thumb = kit.slice(kit.indexOf('export struct SlidingSelection'), kit.indexOf('export struct CapsuleTrack'));
  assert.match(thumb, /\.onSizeChange\(/);
  assert.doesNotMatch(thumb, /setTimeout|setInterval|onAreaChange/);
});

test('position-only/duplicate layout callbacks cannot reset an active Tab animation or cause state writes', () => {
  const Nav = { DOCK_MAIN: ['overview', 'vocab', 'style', 'settings'], dockSwitchRoute: 'style' };
  const Thumb = thumbClass({ Nav, Motion: { indicator: 340 }, Curve: { Friction: 1 } });
  const thumb = new Thumb();
  thumb.count = 4; thumb.selectionKey = 'overview'; thumb.aboutToAppear(); thumb.measureTrack(400);
  let writes = 0;
  let x = thumb.thumbX;
  Object.defineProperty(thumb, 'thumbX', { get: () => x, set: value => { writes++; x = value; } });
  let animations = 0;
  thumb.getUIContext = () => ({ animateTo(options, action) {
    assert.equal(options.duration, 340); animations++; action();
  } });
  // Route watcher runs before the selected prop: a duplicate layout callback
  // used to overwrite the animated target with the old selected index (zero).
  thumb.selectionKey = 'style'; thumb.onSelectionKeyChange();
  assert.equal(x, 200); assert.equal(animations, 1);
  const before = writes;
  for (const width of [400, 400, NaN, Infinity, -1]) thumb.measureTrack(width);
  assert.equal(writes, before); assert.equal(x, 200);
  thumb.selected = 2;
  thumb.measureTrack(320); assert.equal(x, 160, 'real resize snaps to the correct new geometry');
  thumb.measureTrack(0); assert.equal(thumb.measured, false);
  thumb.measureTrack(320); assert.equal(thumb.measured, true); assert.equal(x, 160);
  assert.equal(animations, 1, 'resize never introduces another animation');
});

test('market search debounce is cancelled both on retained Style return and page destruction', () => {
  const source = read('pages/LibraryPages.ets');
  const start = source.indexOf('export struct StylePage');
  const disappear = source.indexOf('  aboutToDisappear()', start);
  const section = source.indexOf('  private onStyleSection()', start);
  const methods = source.slice(disappear, source.indexOf('  private isWide()', disappear)) +
    source.slice(section, source.indexOf('  /** iOS `PinnedSearchBar`', section));
  for (const retained of [true, false]) {
    const timers = new Map([[7, () => assert.fail('debounce must not survive exit')]]);
    const { Page } = compile('export class Page { ' + methods + ' }', {
      clearTimeout: id => timers.delete(id), SHEET_MARKET: 'market',
    });
    const page = new Page();
    Object.assign(page, { viewActive: true, readGeneration: 1, marketGeneration: 2,
      marketDetailGeneration: 3, marketSearchTimer: 7, segment: 0, marketLoading: true });
    if (retained) page.onStyleSection();
    else page.aboutToDisappear();
    assert.equal(timers.size, 0);
    assert.equal(page.marketSearchTimer, -1);
    assert.equal(page.marketGeneration, 3, 'invalidate stale network completion too');
    assert.equal(page.marketDetailGeneration, 4);
    assert.equal(page.marketLoading, false);
  }
});

test('real Nav round trips from every root through market/translation/history return without replaying animation', () => {
  const state = new Map([['route', 'overview']]);
  const { Nav } = compile(read('components/Nav.ets'), {
    AppStorage: { get: key => state.get(key) }, Store: { put: (key, value) => state.set(key, value) },
  });
  const Thumb = thumbClass({ Nav, Motion: { indicator: 340 }, Curve: { Friction: 1 } });
  const thumb = new Thumb();
  thumb.count = 4; thumb.selectionKey = 'overview'; thumb.aboutToAppear(); thumb.measureTrack(400);
  let animations = 0;
  thumb.getUIContext = () => ({ animateTo(options, action) { animations++; action(); } });
  const sync = () => {
    thumb.selectionKey = state.get('route'); thumb.onSelectionKeyChange();
    const route = state.get('route');
    thumb.selected = Nav.DOCK_MAIN.indexOf(Nav.rootOf(Nav.isSecondary(route) ? Nav.backTarget(route) : route));
    thumb.onSelectedChange(); thumb.measureTrack(400);
  };
  for (const root of Nav.DOCK_MAIN) {
    Nav.openPrimary(root); sync();
    for (const secondary of [Nav.MARKET, Nav.TRANSLATION, Nav.HISTORY]) {
      const before = animations;
      Nav.go(secondary); sync();
      assert.equal(Nav.isSecondary(state.get('route')), true);
      if (secondary === Nav.MARKET) {
        state.set('marketView', 'content');
        assert.equal(Nav.back(), true); assert.equal(state.get('marketView'), 'detail'); sync();
        assert.equal(Nav.back(), true); assert.equal(state.get('marketView'), 'list'); sync();
      }
      assert.equal(Nav.back(), true); sync();
      assert.equal(state.get('route'), root);
      assert.equal(thumb.thumbX, Nav.DOCK_MAIN.indexOf(root) * 100);
      assert.equal(animations, before, root + ' / ' + secondary + ' return must snap');
      assert.equal(Nav.dockSwitchRoute, '');
    }
  }
  assert.equal(animations, 3, 'only the three actual primary switches animate');
});

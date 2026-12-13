import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { test } from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';
const read = (name) => readFileSync(new URL('../../harmony/entry/src/main/ets/' + name, import.meta.url), 'utf8');
function compile(source, globals) {
  const exports = {};
  const js = ts.transpileModule(source.replace(/^import .*;\n/gm, ''), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;
  vm.runInNewContext(js, { exports, console: { warn() {}, info() {}, error() {} }, ...globals });
  return exports;
}
const tick = () => new Promise((resolve) => setImmediate(resolve));

test('fullscreen configuration uses transparent bars, real insets, and drops late stage results', async () => {
  const state = new Map();
  const { default: EntryAbility } = compile(read('entryability/EntryAbility.ets'), {
    UIAbility: class { context = { resourceManager: { getColorByNameSync: () => 0xff202124 } }; }, Boot: {}, Store: { put: (key, value) => state.set(key, value) },
    window: { AvoidAreaType: { TYPE_SYSTEM: 0, TYPE_NAVIGATION_INDICATOR: 4 } },
  });
  const ability = new EntryAbility();
  const bars = [];
  const target = {
    getUIContext: () => ({ px2vp: (value) => value / 2 }),
    getWindowAvoidArea: (type) => type === 0 ? { topRect: { height: 60 }, bottomRect: { height: 24 } } : { bottomRect: { height: 40 } },
    setWindowLayoutFullScreen: async (value) => { assert.equal(value, true); },
    setWindowSystemBarProperties: async (options) => bars.push(options),
  };
  ability.navWindow = target;
  await ability.configureImmersion(target);
  assert.equal(state.get('immersiveLayout'), true);
  assert.equal(state.get('systemTopVp'), 30);
  assert.equal(state.get('systemBottomVp'), 12);
  assert.equal(state.get('navBarBottomVp'), 20);
  assert.equal(bars[0].statusBarColor, '#00000000');
  assert.equal(bars[0].statusBarContentColor, '#202124');
  assert.equal(bars[0].navigationBarColor, '#00000000');
  assert.equal(bars[0].enableStatusBarAnimation, false, 'bar colors must not animate through a stale light frame');
  assert.equal(bars[0].enableNavigationBarAnimation, false);
  let finish;
  const late = { ...target, setWindowLayoutFullScreen: () => new Promise((resolve) => { finish = resolve; }) };
  ability.navWindow = late;
  const pending = ability.configureImmersion(late);
  ability.navWindow = undefined;
  state.set('immersiveLayout', false);
  finish(); await pending;
  assert.equal(state.get('immersiveLayout'), false);
  const failed = { ...target, setWindowLayoutFullScreen: async () => { throw new Error('unsupported'); } };
  ability.navWindow = failed;
  await ability.configureImmersion(failed);
  assert.equal(state.get('immersiveLayout'), false, 'fallback must not pad nonimmersive content');
  const index = read('pages/Index.ets');
  assert.match(index, /Math\.max\(this\.systemBottomVp, this\.navBarBottomVp\)/, 'overlapping bottom areas are maxed, never summed');
  assert.match(index, /immersiveLayout && !this\.keyboardVisible/);
  assert.match(index, /expandSafeArea\(\[SafeAreaType\.SYSTEM\], \[SafeAreaEdge\.TOP, SafeAreaEdge\.BOTTOM\]\)/);
});

test('first page waits for both bar settings and updates the window backing with the live theme', async () => {
  const events = [];
  let color = 0xfff0f2f6;
  const { default: EntryAbility } = compile(read('entryability/EntryAbility.ets'), {
    UIAbility: class { context = { resourceManager: { getColorByNameSync: (name) => {
      assert.ok(name === 'c_bg' || name === 'c_text_1');
      return name === 'c_bg' ? color : (color === 0xff000000 ? 0xfff1f2f3 : 0xff202124);
    } } }; },
    ColorMetrics: { numeric: (value) => value }, Boot: {}, Store: { put() {} },
    window: { AvoidAreaType: { TYPE_SYSTEM: 0, TYPE_NAVIGATION_INDICATOR: 4 } },
  });
  let finishBars;
  let finishLoad;
  const foregroundColors = [];
  const target = {
    on() {}, off() {},
    setWindowLayoutFullScreen: async () => events.push('fullscreen'),
    setWindowSystemBarProperties: options => {
      foregroundColors.push(options.statusBarContentColor);
      if (foregroundColors.length !== 1) return Promise.resolve();
      return new Promise((resolve) => { events.push('bars'); finishBars = resolve; });
    },
    setWindowBackgroundColor: (value) => events.push(value),
  };
  const ability = new EntryAbility();
  ability.onWindowStageCreate({ getMainWindowSync: () => target, loadContent(page, callback) {
    events.push(page);
    finishLoad = callback;
  } });
  await tick();
  assert.deepEqual(events, ['fullscreen', 'bars']);
  finishBars();
  await tick();
  assert.deepEqual(events, ['fullscreen', 'bars', 'pages/Index']);
  finishLoad();
  assert.equal(events.at(-1), 0xfff0f2f6);
  color = 0xff000000;
  ability.onConfigurationUpdate({});
  assert.equal(events.at(-1), 0xff000000);
  color = 0xfff0f2f6;
  ability.onForeground();
  assert.deepEqual(foregroundColors, ['#202124', '#202124', '#f1f2f3', '#202124']);
  ability.onWindowStageDestroy();
  const count = events.length;
  ability.onConfigurationUpdate({});
  finishLoad();
  assert.equal(events.length, count, 'configuration and stale load callbacks cannot paint a destroyed window');
});

test('all four static SVGs exactly match the mobile prototype, not approximate hand drawings', () => {
  const script = new URL('../../harmony/scripts/extract-home-icons.mjs', import.meta.url);
  const result = execFileSync(process.execPath, [script.pathname, '--check'], { encoding: 'utf8' });
  assert.match(result, /four exact prototype paths/);
});

test('delete mutations animate only confirmed rows and reduced motion uses zero duration', async () => {
  const source = read('pages/LibraryPages.ets');
  const method = source.slice(source.indexOf('  private finishRemoval('), source.indexOf('  private rowTransition('));
  const frames = [];
  const storage = new Map();
  const { Page } = compile('export class Page { ' + method + ' }', {
    Motion: { base: 340, quick: 160 }, Curve: { EaseInOut: 1, EaseOut: 2 }, Store: { put: (key, value) => storage.set(key, value) },
  });
  const page = new Page();
  page.entries = [{ id: 'a' }, { id: 'b' }]; page.selectedIds = ['a', 'b']; page.viewActive = true;
  page.getUIContext = () => ({ animateTo(options, action) { frames.push(options); action(); options.onFinish?.(); } });
  await page.applyConfirmedRemoval(['a']);
  assert.deepEqual(Array.from(page.entries, (entry) => entry.id), ['b']);
  assert.deepEqual(Array.from(page.selectedIds), ['b']);
  assert.equal(frames[0].duration, 160);
  assert.equal(frames[1].duration, 340);
  page.reduceMotion = true;
  await page.applyConfirmedRemoval(['b']);
  assert.equal(frames.length, 2, 'reduced motion skips the two animation phases');
  assert.equal(storage.get('vocabSelecting'), false);
  assert.match(source, /await Api\.removeVocabulary\(id\)[\s\S]*this\.applyConfirmedRemoval\(\[id\]\)/);
  assert.match(source, /\.transition\(this\.rowTransition\(\)\)/);
  assert.doesNotMatch(source.slice(source.indexOf('  private rowTransition('), source.indexOf('  build()')), /translate|scale/, 'no sideways removal ghost');
  assert.match(source, /openAnimation:.*reduceMotion.*\? 0/);
  assert.match(source, /closeAnimation:.*reduceMotion.*\? 0/);
  const dock = read('components/ProductNavigation.ets');
  assert.match(dock, /SlidingSelection\(\{ count: Nav\.DOCK_MAIN\.length/);
  assert.doesNotMatch(read('components/ConfirmDialog.ets'), /TransitionEffect|\.animation\(/, 'native dialog controller exclusively owns entry and exit');
  assert.match(read('components/Kit.ets'), /applyPressedAttribute/);
  assert.match(read('components/Kit.ets'), /applyNormalAttribute/);
  await tick();
});

const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const ts = require('typescript');
const source = fs.readFileSync(path.join(__dirname, '../entry/src/main/ets/common/FoldNavigation.ets'), 'utf8');
const display = {
  FoldDisplayMode: { FOLD_DISPLAY_MODE_FULL: 1, FOLD_DISPLAY_MODE_MAIN: 2 },
  FoldStatus: { FOLD_STATUS_FOLDED: 2, FOLD_STATUS_HALF_FOLDED: 3 },
};
const api = {};
const js = ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.CommonJS,
  target: ts.ScriptTarget.ES2022 } }).outputText;
Function('exports', 'require', js)(api, name => {
  assert.equal(name, '@kit.ArkUI');
  return { display };
});
const cases = [
  ['cover', true, 2, 2, 466, 678, true],
  ['half', true, 1, 3, 951, 669, true],
  ['portrait', true, 1, 1, 669, 951, false],
  ['open', true, 1, 1, 951, 669, true],
  ['tablet', false, 0, 0, 1194, 834, false],
  ['tablet split', false, 0, 0, 507, 744, false],
  ['phone', false, 0, 0, 402, 874, false],
  ['phone landscape', false, 1, 1, 951, 669, false],
  ['clamshell inner', true, 2, 1, 466, 678, false],
  ['auxiliary', true, 3, 2, 466, 678, false],
  ['angle alone', true, 0, 3, 951, 669, false],
  ['missing display', true, 1, 1, 951, 0, false],
  ['invalid display', true, 2, 2, NaN, 678, false],
];
for (const [label, foldable, mode, status, width, height, expected] of cases) {
  assert.equal(api.usesFoldRail(foldable, mode, status, width, height), expected, label);
}
console.log(`Fold navigation: ${cases.length} passed`);
const halfCases = [
  ['half full landscape', true, 1, 3, 951, 669, 951, 669, true],
  ['half left split', true, 1, 3, 951, 669, 470, 669, false],
  ['half portrait window', true, 1, 3, 951, 669, 669, 951, false],
  ['half portrait display', true, 1, 3, 669, 951, 669, 951, false],
  ['expanded full landscape', true, 1, 1, 951, 669, 951, 669, false],
  ['folded cover', true, 2, 2, 466, 678, 466, 678, false],
  ['non-foldable', false, 1, 3, 951, 669, 951, 669, false],
];
for (const [label, foldable, mode, status, dw, dh, ww, wh, expected] of halfCases) {
  assert.equal(api.usesFoldHalf(foldable, mode, status, dw, dh, ww, wh), expected, label);
}
console.log(`Fold half: ${halfCases.length} passed`);
const listeners = new Map();
const screen = { id: 0, width: 951, height: 669 };
let mode = 1, status = 1;
Object.assign(display, {
  isFoldable: () => true, getDefaultDisplaySync: () => screen,
  getFoldDisplayMode: () => mode, getFoldStatus: () => status,
  on: (key, fn) => listeners.set(key, fn),
  off: (key, fn) => { if (listeners.get(key) === fn) listeners.delete(key); },
});
const watcherSource = fs.readFileSync(path.join(__dirname, '../entry/src/main/ets/common/Breakpoint.ets'), 'utf8');
const watcherApi = {};
Function('exports', 'require', ts.transpileModule(watcherSource, { compilerOptions: {
  module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022,
} }).outputText)(watcherApi, name => name === './FoldNavigation' ? api : { display, window: { WindowStatusType: { SPLIT_SCREEN: 5 } } });
const watcher = new watcherApi.WindowWatcher();
const win = displayId => ({
  getWindowProperties: () => ({ displayId, windowRect: { width: 400, height: 669 } }),
  getUIContext: () => ({ px2vp: n => n }), on() {}, off() {},
});
const rails = [], sizes = [];
const watch = id => watcher.start(win(id), bp => sizes.push(bp), rail => rails.push(rail));
watch(0);
const stale = listeners.get('change');
screen.width = 600; stale(0);
mode = 2; listeners.get('foldDisplayModeChange')(mode);
status = 2; listeners.get('foldStatusChange')(status);
assert.deepEqual(rails, [true, false, true]);
assert.deepEqual(sizes, ['sm']);
watch(1);
status = 1; stale(0);
assert.deepEqual(rails, [true, false, true, false]);
watcher.stop();
assert.equal(listeners.size, 0);
const moved = win(0), events = new Map(), edges = [];
let left = 0, split = true;
screen.width = 951; mode = 1;
moved.getWindowProperties = () => ({displayId: 0, windowRect: { left, width: 400, height: 669 }});
moved.getWindowStatus = () => split ? 5 : 1;
moved.on = (key, fn) => events.set(key, fn);
moved.off = (key, fn) => { if (events.get(key) === fn) events.delete(key); };
watcher.start(moved, () => {}, (rail, start) => edges.push([rail, start]));
assert.deepEqual(edges, [[true, true]]);
const move = events.get('windowRectChange');
left = 551; move(); move();
left = 0; move();
split = false; events.get('windowStatusChange')();
watcher.stop(); split = true; move();
assert.deepEqual(edges, [[true,true],[true,false],[true,true],[true,false]]);
assert.equal(events.size, 0);
assert.equal(listeners.size, 0);
const halfEdges = [];
mode = 1; status = 3; left = 0;
moved.getWindowProperties = () => ({displayId: 0, windowRect: { left, width: 951, height: 669 }});
watcher.start(moved, () => {}, (rail, start, half) => halfEdges.push([rail, start, half]));
assert.deepEqual(halfEdges, [[true, false, true]]);
left = 480;
moved.getWindowProperties = () => ({displayId: 0, windowRect: { left, width: 470, height: 669 }});
events.get('windowRectChange')();
assert.deepEqual(halfEdges, [[true, false, true], [true, false, false]]);
watcher.stop();
assert.equal(listeners.size, 0);
console.log('Fold watcher: split, rotation, same-size mode, rebind, detach passed');

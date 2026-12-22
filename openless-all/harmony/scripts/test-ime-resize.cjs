// node scripts/test-ime-resize.cjs [path to TypeScript]
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const ts = require(process.argv[2] || 'typescript');
const root = path.join(__dirname, '../entry/src/main/ets');
const source = name => fs.readFileSync(path.join(root, name + '.ets'), 'utf8');
const screen = { width: 1080, height: 2400, densityPixels: 3 };
const values = new Map();
const imports = {
  '@kit.IMEKit': { inputMethodEngine: { PanelFlag: { FLG_FIXED: 0, FLG_FLOATING: 1 } } },
  '@kit.ArkUI': { display: { getDefaultDisplaySync: () => screen } },
  '@kit.BasicServicesKit': { deviceInfo: { deviceType: 'phone' } },
  './InputSession': { imeStorage: { get: key => values.get(key), setOrCreate: (k, v) => values.set(k, v) } }
};
function load(code, globals = {}) {
  const api = {};
  const js = ts.transpileModule(code, { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 } }).outputText;
  vm.runInNewContext(js, { exports: api, require: name => imports[name], ...globals });
  return api;
}
imports['./KeyboardMetrics'] = load(fs.readFileSync(path.join(root, 'inputmethod/KeyboardMetrics.ts'), 'utf8'));
const { panelLayout: layout } = load(source('inputmethod/PanelLayout'));
const near = (a, b) => assert.ok(Math.abs(a - b) < 0.001, `${a} != ${b}`);
for (const edge of ['top-left', 'top-right', 'bottom-left', 'bottom-right']) {
  for (const delta of [-1000, -15, 0, 15, 1000]) {
    const [w, h, x, bottom] = layout.floatingResize(edge, 300, 280, 0.5, 320, delta, delta);
    const left = (360 - w) * x;
    assert.ok(w >= 240 && w <= 360 && h >= 220 && h <= 520 && x >= 0 && x <= 1);
    assert.ok(bottom >= 0 && bottom + h <= 800);
    if (edge.endsWith('left')) near(left + w, 330); else near(left, 30);
    if (edge.startsWith('top')) near(bottom, 320); else near(bottom + h, 600);
  }
}
const host = source('pages/InputMethodPanel');
const code = host.slice(host.indexOf('  private cornerId:'), host.indexOf('  @Builder floatingCorner'));
const TouchType = { Down: 0, Move: 1, Up: 2, Cancel: 3 };
const { Host } = load(`export class Host { ${code} }`, { panelLayout: layout, TouchType });
const view = Object.assign(new Host(), { keyboardWidth: 288, heightVp: 280, extensionVp: 0, movePointer: -1 });
const touch = (type, id, d) => view.cornerTouch('top-left', { type, stopPropagation() {},
  changedTouches: d === undefined ? [] : [{ id, displayX: 30 + d, displayY: 340 + d }] });
const panels = source('components/ime/ImeFunctionPanels');
const overlayCode = panels.slice(panels.indexOf('  private startBody:'), panels.indexOf('  @Builder edgeBar('))
  .replace(/@(LocalStorageProp|LocalStorageLink)\('[^']+'\) |@State /g, '');
const { Overlay } = load(`export class Overlay { ${overlayCode} }`, {
  ...imports['./KeyboardMetrics'], ...imports['./InputSession'], TouchType, panelLayout: layout, MAX_BOTTOM_OFFSET_VP: 240
});
const preview = [];
const overlay = Object.assign(new Overlay(), { areaH: 228, onPreview: (...args) => preview.push(args) });
const edge = (name, type, d) => overlay.edgeTouch(name, { type, stopPropagation() {},
  changedTouches: [{ id: 9, displayX: 20 + d, displayY: 200 + d }] });
edge('top', 0, 0); edge('top', 1, -10); edge('top', 1, -20);
assert.deepEqual(preview, [[238, 0, 130], [248, 0, 0]]);
edge('top', 3, -20);
assert.deepEqual(preview.at(-1), [-1, -1, 0]);
edge('bottom', 0, 0); edge('bottom', 1, -45);
assert.deepEqual(preview.at(-1), [228, 45, 240]);
edge('bottom', 3, -45);
edge('left', 0, 0); edge('left', 1, 25);
assert.equal(overlay.sideInset, 25);
edge('left', 3, 25);
assert.equal(overlay.sideInset, 0);
edge('right', 0, 0); edge('right', 2, -25);
assert.equal(layout.sideInset, 25);
async function run() {
  await layout.queue;
  let saves = 0;
  const resizes = [], moves = [];
  layout.panel = { changeFlag() {}, resize: async (...size) => resizes.push(size), moveTo: async (...pos) => moves.push(pos) };
  layout.mode = 'floating';
  layout.floatingBottom = 180;
  layout.save = async () => { saves++; };
  touch(0, 1, 0); touch(1, 2, 20);
  await layout.queue;
  assert.equal(resizes.length, 0);
  touch(1, 1, -10); touch(1, 1, -30);
  await layout.queue;
  assert.deepEqual(resizes, [[990, 930]]);
  assert.deepEqual(moves, [[0, 930]]);
  assert.equal(saves, 0);
  touch(2, 1);
  await layout.queue;
  assert.equal(saves, 1);
  assert.equal(resizes.length, 1);
  view.keyboardWidth = 318; view.heightVp = 310;
  touch(0, 3, 0); touch(1, 3, 60);
  await layout.queue;
  touch(3, 3);
  await layout.queue;
  assert.deepEqual(resizes.at(-1), [990, 930]);
  layout.setFloatingBounds(360, 310, 0, 0);
  await layout.queue;
  assert.deepEqual(resizes.at(-1), [1080, 930]);
  assert.deepEqual(moves.at(-1), [0, 1470]);
  // Portrait reference; density is a fixture, not a device-specific constant.
  Object.assign(screen, { width: 1600, height: 2560, densityPixels: 2.25 });
  const metrics = imports['./KeyboardMetrics'];
  Object.assign(layout, { mode: 'standard', panelHeight: metrics.DEFAULT_HEIGHT, fixedBottom: 0 });
  await layout.refresh();
  const nativeHeight = resizes.at(-1)[1];
  const density = screen.densityPixels;
  const visible = nativeHeight - (metrics.PREEDIT_HEIGHT + 8) * density;
  assert.ok(Math.abs(visible - 934) <= 2);
  const header = source('components/ime/ImeHeaderBar');
  const { Header } = load(`export class Header {
    ${header.slice(header.indexOf('  private visibleSlots()'), header.indexOf('  private slotAccent('))}
  }`, { IME_TOOLBAR_SLOTS: 4 });
  const pinned = Object.assign(new Header(), { slots: ['camera', '', 'emoji'] });
  assert.deepEqual(pinned.visibleSlots(), ['camera', '', 'emoji', '']);
  assert.deepEqual(pinned.slots, ['camera', '', 'emoji']);
  assert.match(header, /\.layoutWeight\(IME_TOOLBAR_SLOTS\)/);
  const grid = source('components/ime/ImeQwertyKeyboard');
  const { Grid } = load(`export class Grid {
    ${grid.slice(grid.indexOf('  private keyRows()'), grid.indexOf('  private keyScale()'))}
    ${grid.slice(grid.indexOf('  private isSplit()'), grid.indexOf('  private halfWidth()'))}
  }`, load(source('components/ime/ImeMetrics')));
  const body = visible / density - metrics.HEADER_HEIGHT - values.get('keyboardBottomSafeInset');
  const keyboard = Object.assign(new Grid(), { layout: 'standard', keyboardWidth: values.get('keyboardWidth'),
    digits: true, h: (body - 24) / 5 });
  const row = keyboard.rowHeight();
  near(keyboard.topGap() + 5 * row + 4 * 8, body);
  const first = screen.height - visible + (metrics.HEADER_HEIGHT + keyboard.topGap() + row / 2) * density;
  for (const [i, y] of [[0, 1829], [1, 1977], [4, 2422]]) {
    assert.ok(Math.abs(first + i * (row + 8) * density - y) < 5);
  }
  keyboard.layout = 'split';
  assert.equal(keyboard.topGap(), 0);
  const keyHeight = values.get('keyHeight');
  await layout.setExtensionHeight(metrics.RAISED_ASSISTANT_HEIGHT);
  near(resizes.at(-1)[1] - nativeHeight, metrics.RAISED_ASSISTANT_HEIGHT * density);
  near(values.get('keyHeight'), keyHeight);
  await layout.setExtensionHeight(0);
  assert.equal(resizes.at(-1)[1], nativeHeight);
  Object.assign(layout, { panelHeight: 360, fixedBottom: 24, scale: 1.2 });
  await layout.refresh();
  assert.equal(resizes.at(-1)[1], Math.round((360 + 24 + 32 + metrics.PILL_RAISE_VP) * density));
  near(layout.scale, 1.2);
  console.log('IME resize PASS: corners, constraints, pointer ownership, coalescing, cancel, full bleed, tablet rows, raised card, custom size');
}
run().catch(error => { console.error(error); process.exitCode = 1; });

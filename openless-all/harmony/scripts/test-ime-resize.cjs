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
  vm.runInNewContext(js, { exports: api, require: name => imports[name], setTimeout, clearTimeout, ...globals });
  return api;
}
imports['./KeyboardMetrics'] = load(fs.readFileSync(path.join(root, 'inputmethod/KeyboardMetrics.ts'), 'utf8'));
const layoutApi = load(source('inputmethod/PanelLayout'));
const { panelLayout: layout } = layoutApi;
const near = (a, b) => assert.ok(Math.abs(a - b) < 0.001, `${a} != ${b}`);
for (const edge of ['top-left', 'top-right', 'bottom-left', 'bottom-right']) {
  for (const delta of [-1000, -15, 0, 15, 1000]) {
    const [w, h, x, bottom] = layout.floatingResize(edge, 300, 280, 0.5, 320, delta, delta);
    const left = (360 - w) * x;
    assert.ok(w >= 240 && w <= 360 && h >= 220 && h <= Math.min(720, Math.floor(800 * 0.85)) && x >= 0 && x <= 1);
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
// Reserve full upward travel once, separate from the live card.
assert.deepEqual(preview, [[238, 0, overlay.maxFixedHeight() - overlay.startH], [248, 0, 0]]);
edge('top', 3, -20);
assert.deepEqual(preview.at(-1), [-1, -1, 0]);
edge('bottom', 0, 0); edge('bottom', 1, -45);
assert.deepEqual(preview.at(-1), [228 - 45, 45, 0]);
edge('bottom', 3, -45);
edge('left', 0, 0); edge('left', 1, 25);
assert.equal(overlay.sideInset, 25);
edge('left', 3, 25);
assert.equal(overlay.sideInset, 0);
edge('right', 0, 0); edge('right', 2, -25);
assert.equal(layout.sideInset, 25);
const otherUp = (touches, changedTouches) => overlay.edgeTouch('left', {
  type: TouchType.Up, stopPropagation() {}, touches, changedTouches
});
edge('left', 0, 0); edge('left', 1, 10);
otherUp([{ id: 9 }], []);
assert.equal(overlay.dragPointer, 9, 'owner is still touching the handle');
otherUp([], [{ id: 10, displayX: 999, displayY: 999 }]);
assert.equal(overlay.dragPointer, -1);
assert.equal(layout.sideInset, 35);
edge('left', 0, NaN);
assert.equal(overlay.dragPointer, -1);
edge('right', 0, 0); edge('right', 1, 10); edge('right', 2, Infinity);
assert.equal(layout.sideInset, 25, 'invalid final coordinates retain the last valid preview');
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
  const beforeRelease = saves;
  const beforeResize = resizes.length;
  touch(0, 4, 0); touch(1, 4, 10); touch(1, 4, 20);
  const releaseOther = touches => view.cornerTouch('top-left', { type: TouchType.Up, touches,
    changedTouches: [{ id: 5, displayX: 900, displayY: 900 }], stopPropagation() {} });
  releaseOther([{ id: 4 }]);
  assert.equal(view.cornerId, 4);
  releaseOther([]);
  touch(2, 4, 500);
  await layout.queue;
  assert.equal(view.cornerId, -1);
  assert.equal(saves, beforeRelease + 1);
  assert.equal(resizes.length, beforeResize + 1);
  assert.deepEqual(resizes.at(-1), [930, 870]);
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
  const { Page } = load(`export class Page {
    ${host.slice(host.indexOf('  private panelChanged()'), host.indexOf('  private syncKeyboard()'))}
    ${host.slice(host.indexOf('  private fixed()'), host.indexOf('  private previewResize('))}
  }`, { ...metrics, ...layoutApi, session: { endCardInput() {} } });
  for (const mode of ['standard', 'floating']) for (const width of [1600, 2560]) {
    Object.assign(screen, { width, height: 4160 - width });
    layout.mode = mode;
    await layout.refresh();
    const page = Object.assign(new Page(), { mode, panel: '', raisedPanel: '', previewBody: -1, previewBottom: -1,
      inset: 32, bottomOff: 24, extensionVp: 0, heightVp: resizes.at(-1)[1] / density });
    const surface = page.surfaceHeight(), available = page.contentHeight() + metrics.HEADER_HEIGHT;
    const calls = [resizes.length, moves.length];
    for (let i = 0; i < 10; i++) for (const panel of ['剪贴板', '']) {
      page.panel = panel;
      page.panelChanged();
      await layout.queue;
      assert.equal(page.surfaceHeight(), surface);
      assert.equal(page.contentHeight() + (panel ? 0 : metrics.HEADER_HEIGHT), available);
      assert.deepEqual([resizes.length, moves.length], calls);
    }
  }
  // Tablet landscape budget: the fixed keyboard uses 0.51 of the short
  // side instead of 70%, the raised card protrudes above that cap in full,
  // and no window ever exceeds the physical display.
  const fixedResizes = [];
  layout.panel = { changeFlag() {}, resize: async (...size) => fixedResizes.push(size), moveTo: async () => {} };
  Object.assign(screen, { width: 2560, height: 1600, densityPixels: 2.25 });
  Object.assign(layout, { mode: 'standard', panelHeight: metrics.DEFAULT_HEIGHT, heightCustomized: false,
    fixedBottom: 0, extensionHeight: 0, geometry: '' });
  values.set('numberRowEnabled', true);
  await layout.refresh();
  const tabletPx = fixedResizes.at(-1)[1];
  assert.equal(tabletPx, layout.fixedHeightPx(2560, 1600, 2.25, true, 0));
  assert.equal(tabletPx, 815);
  Object.assign(keyboard, { layout: 'standard', keyboardWidth: values.get('keyboardWidth'),
    h: (312 - metrics.HEADER_HEIGHT - 8 - 24) / 5 });
  assert.ok(Math.abs(keyboard.rowHeight() * 2.25 - 99) < 1);
  assert.equal(keyboard.topGap(), 0);
  // The size editor can calculate digit spacing from a committed snapshot rather than live fields.
  assert.equal(layout.defaultDigitExtra(780, 360, 0, true, layout.panelHeight, layout.heightCustomized), metrics.DIGIT_EXTENSION);
  assert.equal(layout.defaultDigitExtra(1100, 710, 32, false, layout.panelHeight, layout.heightCustomized), 0);
  assert.equal(layout.defaultDigitExtra(780, 360, 0, true, metrics.DEFAULT_HEIGHT, true), 0);
  assert.equal(layout.defaultDigitExtra(780, 360, 0, true, metrics.DEFAULT_HEIGHT + 1, false), 0);
  Object.assign(layout, { mode: 'standard', panelHeight: 449, heightCustomized: true,
    fixedBottom: 0, extensionHeight: 0, sideInset: 0, geometry: '' });
  await layout.refresh();
  const landscapeBase = fixedResizes.at(-1)[1];
  const landscapeKeys = values.get('keyHeight');
  assert.ok(landscapeBase <= Math.floor(1600 * 0.51), 'tablet landscape honours the 0.51 cap');
  Object.assign(screen, { width: 1600, height: 2560 });
  layout.geometry = '';
  await layout.refresh();
  const portraitBase = fixedResizes.at(-1)[1];
  assert.ok(portraitBase > landscapeBase, 'portrait keeps the taller 0.7 budget');
  assert.ok(portraitBase <= Math.floor(2560 * 0.7), 'portrait keyboard honours the 0.7 cap');
  Object.assign(screen, { width: 2560, height: 1600 });
  layout.geometry = '';
  await layout.refresh();
  await layout.setExtensionHeight(metrics.RAISED_ASSISTANT_HEIGHT);
  const landscapeCard = fixedResizes.at(-1)[1];
  assert.ok(Math.abs(landscapeCard - landscapeBase - metrics.RAISED_ASSISTANT_HEIGHT * 2.25) <= 2,
    'the whole raised card protrudes above the capped keyboard');
  assert.equal(values.get('keyHeight'), landscapeKeys, 'opening a card never compresses the keys');
  assert.ok(landscapeCard <= 1600 - 32 * 2.25, 'the card window stays inside the display guard');
  assert.equal(values.get('keyboardExtensionHeight'), metrics.RAISED_ASSISTANT_HEIGHT, 'the host gets the full card height');
  await layout.setExtensionHeight(0);

  // HM-R4 1b: the docked cap is orientation-aware and shared with the
  // in-keyboard size overlay, so previews and the native window agree.
  const capVp = layoutApi.fixedKeyboardCapVp;
  assert.equal(capVp(1600, 2560, 2.25), Math.floor(2560 * 0.7) / 2.25, 'portrait uses 0.7');
  assert.equal(capVp(2560, 1600, 2.25), 816 / 2.25, 'tablet landscape uses 0.51');
  assert.equal(capVp(2340, 1080, 3), 648 / 3, 'phone landscape keeps 0.6');
  assert.equal(layout.fixedCapVp(), capVp(screen.width, screen.height, 2.25), 'the overlay cap follows the same rule');

  // HM-R4 2: a mid-flight extension change must still publish the geometry
  // the native window was ACTUALLY resized to (the old code returned early and
  // left the host one or more frames behind, which is the visible mid-frame
  // jump when 润色 / 输入到电脑 toggled).
  const gates = [];
  const midResizes = [];
  let holdResize = true;
  layout.panel = { changeFlag() {},
    resize: (w, h) => {
      midResizes.push([w, h]);
      return holdResize ? new Promise(resolve => gates.push(resolve)) : Promise.resolve();
    },
    moveTo: async () => {} };
  Object.assign(screen, { width: 1600, height: 2560 });
  Object.assign(layout, { mode: 'standard', panelHeight: 300, heightCustomized: true,
    fixedBottom: 0, extensionHeight: 0, geometry: '' });
  const staleHeight = values.get('keyboardPanelActualHeight');
  const pass = layout.refresh();
  for (let i = 0; i < 50 && gates.length === 0; i++) await new Promise(resolve => setTimeout(resolve, 2));
  assert.equal(gates.length, 1, 'the native resize is in flight');
  layout.extensionHeight = metrics.RAISED_ASSISTANT_HEIGHT;
  gates.splice(0).forEach(resolve => resolve());
  await pass;
  assert.equal(midResizes.length, 1);
  assert.notEqual(values.get('keyboardPanelActualHeight'), staleHeight,
    'the superseded pass publishes the height it actually resized to');
  assert.equal(values.get('keyboardPanelActualHeight'), midResizes[0][1] / 2.25);
  holdResize = false;
  const followUp = layout.refresh();
  gates.splice(0).forEach(resolve => resolve());
  await followUp;
  assert.ok(values.get('keyboardPanelActualHeight') > midResizes[0][1] / 2.25,
    'the queued pass then lands the final (card-open) geometry');
  assert.equal(values.get('keyboardExtensionHeight'), metrics.RAISED_ASSISTANT_HEIGHT);
  layout.extensionHeight = 0;
  layout.geometry = '';
  await layout.refresh();

  // HM-R4 3: adjustPanelRect pre-sets BOTH orientations with the height this
  // budget really produces there, so a rotation lands on its final size
  // instead of a stale 0.7-of-short-side guess that snapped afterwards.
  const rectCalls = [];
  layout.panel = { changeFlag() {}, resize: async () => {}, moveTo: async () => {},
    adjustPanelRect: (_flag, rect) => rectCalls.push(rect) };
  Object.assign(layout, { mode: 'standard', panelHeight: 391, heightCustomized: true,
    fixedBottom: 0, extensionHeight: 0, geometry: '' });
  Object.assign(screen, { width: 1600, height: 2560 });
  await layout.refresh();
  const portraitCall = rectCalls.at(-1);
  // Window-local pixels: blank space must not capture a pointer from the app.
  const hit = (regions, x, y) => regions.some(r => x >= r.left && x < r.left + r.width && y >= r.top && y < r.top + r.height);
  const topPx = Math.round(26 * screen.densityPixels);
  const reserve = Math.max(metrics.RAISED_ASSISTANT_HEIGHT, metrics.RAISED_COMPUTER_HEIGHT);
  const slack = Math.round(reserve * screen.densityPixels);
  const assistantPx = Math.round(metrics.RAISED_ASSISTANT_HEIGHT * screen.densityPixels);
  for (const orientation of ["portrait", "landscape"]) {
    const region = portraitCall[orientation + "InputRegion"];
    const size = portraitCall[orientation + "Rect"];
    // Both tablet orientations have room for the full card above the capped keys.
    // Its reserved pixels pass through until the card actually opens.
    const start = topPx + slack;
    assert.equal(region.length, 1);
    assert.equal(hit(region, 10, start - 1), false);
    assert.equal(hit(region, 0, start), true);
    assert.equal(hit(region, size.width - 1, size.height - 1), true);
  }
  layout.setPillArea(20, 8 + reserve, 80, 18);
  const active = rectCalls.at(-1);
  assert.equal(active.landscapeInputRegion.length, 1);
  assert.equal(hit(active.portraitInputRegion, 44, slack + 20), false);
  assert.equal(hit(active.portraitInputRegion, 45, slack + 17), false);
  assert.equal(hit(active.portraitInputRegion, 45, slack + 18), true);
  assert.equal(hit(active.portraitInputRegion, 224, slack + 30), true);
  assert.equal(hit(active.portraitInputRegion, 225, slack + 30), false);
  const calls = rectCalls.length;
  layout.setPillArea(20, 8 + reserve, 80, 18);
  assert.equal(rectCalls.length, calls);
  // A rejected clear must not mutate the last accepted rectangle or suppress the retry.
  const submit = layout.panel.adjustPanelRect;
  let rejected = 0;
  layout.panel.adjustPanelRect = () => { rejected++; throw new Error("busy"); };
  layout.setPillArea(0, 0, 0, 0);
  assert.equal(rejected, 1);
  assert.equal(hit(active.portraitInputRegion, 45, slack + 20), true);
  layout.panel.adjustPanelRect = submit;
  await Promise.resolve();
  assert.equal(rectCalls.length, calls + 1);
  assert.equal(hit(rectCalls.at(-1).portraitInputRegion, 45, slack + 20), false);
  layout.setPillArea(20, 8 + reserve, 80, 18);
  layout.panel.adjustPanelRect = () => { throw new Error("busy"); };
  layout.setPillArea(0, 0, 0, 0);
  layout.panel.adjustPanelRect = submit;
  layout.setPillArea(20, 8 + reserve, 120, 18);
  await Promise.resolve();
  assert.equal(hit(rectCalls.at(-1).portraitInputRegion, 280, slack + 20), true);
  const originalPanel = layout.panel;
  let failures = 0;
  originalPanel.adjustPanelRect = () => { failures++; throw new Error("busy"); };
  layout.setPillArea(0, 0, 0, 0);
  await Promise.resolve(); await Promise.resolve();
  assert.equal(failures, 2, "retry only once");
  layout.setPillArea(0, 0, 0, 0);
  const beforeSwap = rectCalls.length;
  layout.panel = { adjustPanelRect: submit };
  await Promise.resolve();
  assert.equal(failures, 3);
  assert.equal(rectCalls.length, beforeSwap, "old retry cannot touch a replacement panel");
  originalPanel.adjustPanelRect = submit;
  layout.panel = originalPanel;
  layout.setPillArea(0, 0, 0, 0);
  assert.equal(hit(rectCalls.at(-1).portraitInputRegion, 45, slack + 20), false);
  layout.setPillArea(20, 8 + reserve, 80, 18);
  assert.equal(portraitCall.portraitRect.height - slack, values.get('keyboardPanelActualHeight') * 2.25,
    'the visible rect matches the published window');
  await layout.setExtensionHeight(metrics.RAISED_ASSISTANT_HEIGHT);
  const openCard = rectCalls.at(-1);
  assert.equal(openCard.portraitRect.height, portraitCall.portraitRect.height);
  assert.deepEqual(openCard.landscapeRect, portraitCall.landscapeRect,
    'the preset landscape host must not move or resize when the card opens');
  assert.equal(openCard.landscapeInputRegion[0].top, topPx + slack - assistantPx);
  assert.equal(openCard.portraitInputRegion[0].top, topPx + slack - assistantPx);
  assert.equal(portraitCall.portraitAvoidY - openCard.portraitAvoidY, assistantPx);
  await layout.setExtensionHeight(0);
  Object.assign(screen, { width: 2560, height: 1600 });
  layout.geometry = '';
  await layout.refresh();
  const landscapeCall = rectCalls.at(-1);
  assert.deepEqual(landscapeCall.landscapeInputRegion, portraitCall.landscapeInputRegion,
    'rotation must land on the pre-set touch boundary without capturing reserved pixels');
  assert.equal(landscapeCall.portraitInputRegion.length, 1);
  layout.setPillArea(10, reserve, 5000, 35);
  const rotated = rectCalls.at(-1).landscapeInputRegion;
  assert.equal(rotated[1].top, slack);
  assert.equal(hit(rotated, 24, slack - 1), false);
  assert.equal(hit(rotated, 24, slack), true);
  assert.equal(rotated[1].left + rotated[1].width, screen.width);
  assert.equal(rotated[1].height, topPx);
  layout.setPillArea(0, 0, 0, 0);
  assert.equal(landscapeCall.landscapeRect.height - slack, values.get('keyboardPanelActualHeight') * 2.25,
    'the rotated rect matches the applied window');
  assert.equal(landscapeCall.portraitRect.height, portraitCall.portraitRect.height,
    'the pre-set tall rect is the one the next apply produces');
  assert.equal(portraitCall.landscapeRect.height, landscapeCall.landscapeRect.height,
    'the pre-set landscape rect is the one the next apply produces');

  // HM-R4 4: rotation bursts coalesce into a single native refresh.
  const methodSource = source('inputmethod/OpenLessInputMethod');
  const debounceCode = methodSource.slice(methodSource.indexOf('  private displayChangeTimer'),
    methodSource.indexOf('  private onStart'));
  let refreshes = 0;
  const creation = {};
  const { Debounce } = load(`export class Debounce { ${debounceCode} }`, {
    panelLayout: { refresh: () => { refreshes++; } }, currentPanelCreation: creation
  });
  const debounce = Object.assign(new Debounce(), { active: true, panel: {}, creation });
  debounce.onDisplayChange(); debounce.onDisplayChange(); debounce.onDisplayChange();
  await new Promise(resolve => setTimeout(resolve, 250));
  assert.equal(refreshes, 1, 'one display burst produces one refresh');
  debounce.onDisplayChange();
  debounce.cancelDisplayChange();
  await new Promise(resolve => setTimeout(resolve, 250));
  assert.equal(refreshes, 1, 'destroying the extension cancels the pending refresh');

  // HM-R4 5: the first corner drag must start from the layout's own floating
  // bounds while the published geometry is still 0/stale after a show or fold.
  layout.mode = 'floating';
  layout.floatWidth = 300; layout.floatHeight = 250; layout.height = 0;
  const firstDrag = Object.assign(new Host(), { keyboardWidth: 0, heightVp: 0, extensionVp: 0, movePointer: -1 });
  firstDrag.cornerTouch('top-left', { type: TouchType.Down, stopPropagation() {},
    changedTouches: [{ id: 7, displayX: 10, displayY: 10 }] });
  assert.deepEqual([firstDrag.cornerStart[0], firstDrag.cornerStart[1]], [300, 250],
    'the first corner drag starts from the floating bounds, not from 0');

  // HM-R4 6: the first floating drag must not jump. With the published cache
  // still empty, the gesture freezes the size the host is actually rendering
  // (storage geometry) and the queue moves by that size, not by 0.
  Object.assign(screen, { width: 1080, height: 2400, densityPixels: 3 });
  values.set('keyboardWidth', 288);
  values.set('keyboardPanelActualHeight', 280);
  Object.assign(layout, { mode: 'floating', width: 0, height: 0, x: 0.5, floatingBottom: 180, extensionHeight: 0 });
  layout.panel = { changeFlag() {}, resize: async () => {}, moveTo: async (...pos) => moves.push(pos) };
  const dragMoves = moves.length;
  layout.beginMove();
  layout.drag(0, 0);
  await layout.queue;
  const dragMove = moves.at(-1);
  assert.equal(moves.length, dragMoves + 1, 'a zero-delta move still lands once');
  assert.equal(dragMove[0], Math.round(0.5 * (1080 - 300 * 3)), 'the drag uses the rendered width, not 0');
  assert.equal(dragMove[1], 2400 - Math.round(280 * 3) - Math.round(180 * 3),
    'the first drag keeps the rendered position instead of jumping by the stale 0 height');
  layout.endMove();
  await layout.queue;
  values.delete('keyboardWidth');
  values.delete('keyboardPanelActualHeight');

  // HM-R4 7: the host column height is a pure function of the PUBLISHED
  // window height. Keying the card slot to raisedPanel collapsed the column a
  // frame before the native window shrank — the mid-frame jump when 润色 /
  // 输入到电脑 closed. The slot follows the extension, so surface height stays
  // constant while the native window is still tall.
  layout.mode = 'standard';
  Object.assign(screen, { width: 1600, height: 2560, densityPixels: 2.25 });
  await layout.refresh();
  const cardPage = Object.assign(new Page(), { mode: 'standard', panel: '', raisedPanel: '润色',
    previewBody: -1, previewBottom: -1, inset: 32, bottomOff: 0, extensionVp: metrics.RAISED_ASSISTANT_HEIGHT,
    heightVp: 500 });
  const withCard = cardPage.surfaceHeight();
  assert.equal(withCard, 500 - (metrics.PREEDIT_HEIGHT + 8), 'the surface equals the published window minus the pill tail');
  cardPage.raisedPanel = '';
  assert.equal(cardPage.surfaceHeight(), withCard, 'closing the card does not collapse the column before the window shrinks');
  for (const extension of [0, metrics.RAISED_ASSISTANT_HEIGHT, 32]) {
    cardPage.extensionVp = extension;
    assert.equal(cardPage.surfaceHeight(), withCard, 'the surface never depends on the extension publication order');
  }
  cardPage.extensionVp = 0;
  cardPage.heightVp = 364;
  assert.equal(cardPage.surfaceHeight(), 364 - (metrics.PREEDIT_HEIGHT + 8), 'the column follows the released window');

  // HM-R5 (task-17) 8: the drag reserve is a SEPARATE channel from the raised
  // card. Reserving upward travel must not overwrite/close a live
  // 润色/输入到电脑 card, and releasing it must not close the card either.
  // (Before: setExtensionHeight(headroom) stored the reserve into
  // extensionHeight, wiping the card — the keyboard "disappeared" mid-drag
  // under a card — and the release path setExtensionHeight(0) closed it.)
  Object.assign(screen, { width: 1600, height: 2560, densityPixels: 2.25 });
  Object.assign(layout, { mode: 'standard', panelHeight: 391, heightCustomized: true,
    extensionHeight: 0, dragReserveVp: 0, geometry: '' });
  // Only the enhanced host can reserve the larger card without panel.resize().
  const cardRects = [];
  layout.panel.adjustPanelRect = (_, rect) => cardRects.push(rect);
  await layout.setExtensionHeight(metrics.RAISED_ASSISTANT_HEIGHT);
  assert.equal(layout.raisedCardHeightVp(), metrics.RAISED_ASSISTANT_HEIGHT);
  const withCardHeight = values.get('keyboardPanelActualHeight');
  const savedResize = layout.panel.resize;
  let cardResizes = 0;
  layout.panel.resize = async () => { cardResizes++; };
  await layout.setExtensionHeight(metrics.RAISED_COMPUTER_HEIGHT);
  assert.equal(values.get('keyboardPanelActualHeight') - metrics.RAISED_COMPUTER_HEIGHT,
    withCardHeight - metrics.RAISED_ASSISTANT_HEIGHT, 'computer card keeps the same keyboard anchor');
  await layout.setExtensionHeight(metrics.RAISED_ASSISTANT_HEIGHT);
  assert.equal(cardResizes, 0, 'switching between raised cards does not resize the native window');
  assert.equal(cardRects.length, 3);
  for (const rect of cardRects.slice(1)) {
    assert.deepEqual(rect.portraitRect, cardRects[0].portraitRect);
    assert.deepEqual(rect.landscapeRect, cardRects[0].landscapeRect);
  }
  delete layout.panel.adjustPanelRect;
  layout.panel.resize = savedResize;
  await layout.setExtensionHeight(120, false);
  assert.equal(layout.raisedCardHeightVp(), metrics.RAISED_ASSISTANT_HEIGHT, 'reserving travel keeps the card');
  assert.equal(layout.extensionHeightVp(), metrics.RAISED_ASSISTANT_HEIGHT + 120, 'the window carries card + reserve');
  assert.ok(values.get('keyboardPanelActualHeight') > withCardHeight, 'the reserve grows the window upward');
  await layout.releaseDragReserve();
  assert.equal(layout.raisedCardHeightVp(), metrics.RAISED_ASSISTANT_HEIGHT, 'releasing the reserve keeps the card open');
  assert.equal(layout.extensionHeightVp(), metrics.RAISED_ASSISTANT_HEIGHT);
  assert.equal(values.get('keyboardPanelActualHeight'), withCardHeight, 'the window returns exactly to the card height');
  assert.equal(values.get('keyboardExtensionHeight'), metrics.RAISED_ASSISTANT_HEIGHT);
  await layout.setExtensionHeight(0);

  // HM-R5 9: identical values on the two channels are independent (the old
  // idempotency check compared only the card, so a reserve equal to the
  // card height was dropped, and a matching release was lost).
  await layout.setExtensionHeight(metrics.RAISED_COMPUTER_HEIGHT);
  await layout.setExtensionHeight(metrics.RAISED_COMPUTER_HEIGHT, false);
  assert.equal(layout.extensionHeightVp(), metrics.RAISED_COMPUTER_HEIGHT * 2,
    'a reserve equal to the card height still applies');
  await layout.releaseDragReserve();
  assert.equal(layout.extensionHeightVp(), metrics.RAISED_COMPUTER_HEIGHT,
    'releasing that reserve leaves the card');
  await layout.setExtensionHeight(metrics.RAISED_COMPUTER_HEIGHT, false);
  assert.equal(layout.extensionHeightVp(), metrics.RAISED_COMPUTER_HEIGHT * 2);
  await layout.setExtensionHeight(0);
  assert.equal(layout.raisedCardHeightVp(), 0, 'an absolute close drops the reserve too');

  // HM-R5 10: during a fixed size preview the host surface must equal the
  // reserved window (body already includes the growth, so cardSlot adds
  // nothing). Double-counting the reserve made the surface taller than the
  // window: the top disappeared mid-drag and jumped on release.
  for (const [bodyGrowth, bottom, reserve] of [[0, 0, 0], [40, 0, 40], [-30, 45, 0], [90, 120, 90]]) {
    const prevPage = Object.assign(new Page(), { mode: 'standard', panel: '', raisedPanel: '',
      previewBody: 100 + bodyGrowth, previewBottom: bottom, inset: 32, bottomOff: 0,
      extensionVp: reserve, heightVp: 500 });
    const surface = prevPage.surfaceHeight();
    assert.equal(surface, 100 + bodyGrowth + metrics.HEADER_HEIGHT + 32 + bottom,
      'preview surface = previewed body + header + band (no double-counted reserve)');
    assert.equal(prevPage.cardSlot(), 0, 'the card slot contributes nothing while previewing');
  }

  // Same native rect path as resize; moveTo is unavailable on this panel.
  Object.assign(screen, { width: 1080, height: 2400, densityPixels: 3 });
  const rects = [];
  layout.panel = { adjustPanelRect: (_, rect) => rects.push(rect) };
  Object.assign(layout, { mode: 'floating', width: 900, height: 840, x: 0.5, floatingBottom: 180 });
  layout.beginMove();
  layout.drag(4, -6);
  await layout.queue;
  layout.drag(8, -10);
  await layout.queue;
  assert.deepEqual(rects.map(r => [r.portraitRect.left, r.portraitRect.top]), [[102, 1002], [114, 990]]);
  assert.equal(values.get('keyboardBottomOffset'), 190);

  const requests = [];
  const previewCode = host.slice(host.indexOf('  private previewResize('), host.indexOf('  private numbers()'));
  const { Preview } = load(`export class Preview { ${previewCode} }`, { ...metrics, panelLayout: {
    editorSlackVp: () => 136, setExtensionHeight: (...args) => requests.push(args) } });
  const preview = Object.assign(new Preview(), { inset: 24, tail: () => 26, heightVp: 250 + metrics.HEADER_HEIGHT });
  preview.previewResize(200, 1, 360);
  preview.previewResize(200, 136, 0);
  assert.equal(requests.length, 0);
  preview.previewResize(200, 137, 0);
  preview.previewResize(200, 150, 0);
  assert.deepEqual(requests, [[360, false]]);

  // The photo card borrows IME headroom, not the saved typing mode or app avoidance.
  layout.panel = { changeFlag() {}, resize:async()=>{},moveTo:async()=>{},adjustPanelRect:(_,r)=>rects.push(r) };
  for (const mode of ['standard','split','onehand','floating']) {
    Object.assign(layout,{mode, geometry:'',editorHost:false,extensionHeight:0,dragReserveVp:0});
    await layout.refresh();
    const before=rects.at(-1);
    await layout.setPhotoOverlay(true);
    const overlay=rects.at(-1);
    for (const axis of ['portrait','landscape']) {
      const rect=overlay[axis+'Rect'], input=overlay[axis+'InputRegion'];
      assert.ok(rect.top<=100);
      assert.equal(input.length,1);
      assert.equal(input[0].top,0);assert.equal(input[0].height,rect.height);
      if(mode!=='floating')assert.equal(rect.top+overlay[axis+'AvoidY'],before[axis+'Rect'].top+before[axis+'AvoidY']);
    }
    await layout.setPhotoOverlay(false);
    const after=rects.at(-1);
    assert.equal(values.get('keyboardLayout'),mode);
    if(mode==='floating')assert.deepEqual(after.portraitRect,before.portraitRect);
    else assert.ok(after.portraitInputRegion[0].top>0);
  }
  console.log('Clipboard PASS: 40 open/close cycles, stable surface and no native resize/move');
  console.log('IME resize PASS: corners, constraints, pointer ownership, coalescing, cancel, full bleed, tablet rows, raised card, custom size, landscape budget, card protrusion, mid-frame publish, orientation rects, rotation burst, first-drag baseline, drag-reserve channel, preview accounting');
}
run().catch(error => { console.error(error); process.exitCode = 1; });

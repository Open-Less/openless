// Offline behavior checks. Run with node tests/keyboard-resize-editor.cjs.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const ts = require('typescript');
const root = path.resolve(__dirname, '../entry/src/main/ets');
const compile = (source, globals = {}) => {
  const output = ts.transpileModule(source, { compilerOptions: {
    target: ts.ScriptTarget.ES2020, module: ts.ModuleKind.CommonJS
  }, reportDiagnostics: true });
  assert.equal((output.diagnostics || []).filter(d => d.category === ts.DiagnosticCategory.Error).length, 0);
  const context = { exports: {}, console, ...globals };
  vm.runInNewContext(output.outputText, context);
  return context.exports;
};
const metrics = compile(fs.readFileSync(path.join(root, 'inputmethod/KeyboardMetrics.ts'), 'utf8'));
const values = new Map([['numberRowEnabled', true], ['keyboardWidth', 788]]);
const imeStorage = { get: key => values.get(key), setOrCreate: (key, value) => values.set(key, value) };
const screen = { width: 800, height: 1280, densityPixels: 1 };
const layoutSource = fs.readFileSync(path.join(root, 'inputmethod/PanelLayout.ets'), 'utf8');
const { panelLayout: layout } = compile(layoutSource, { require(name) {
  if (name === './KeyboardMetrics') return metrics;
  if (name === './InputSession') return { imeStorage };
  if (name === '@kit.ArkUI') return { display: { getDefaultDisplaySync: () => screen } };
  if (name === '@kit.IMEKit') return { inputMethodEngine: { PanelFlag: { FLG_FIXED: 0, FLG_FLOATING: 1 } } };
  return {};
} });
let writes = 0;
let flushes = 0;
layout.panel = { resize: async () => {}, moveTo: async () => {}, changeFlag() {} };
layout.settings = { put: async () => { writes++; }, flush: async () => { flushes++; } };
const source = fs.readFileSync(path.join(root, 'components/ime/ImeFunctionPanels.ets'), 'utf8');
let overlaySource = source.slice(source.indexOf('export struct ImeKeyboardResizeOverlay'), source.indexOf('  @Builder edgeBar'));
overlaySource = overlaySource.replace('export struct', 'export class')
  .replace(/@(Link|State)\s+/g, '').replace(/@LocalStorage(?:Prop|Link)\('[^']*'\)\s+/g, '') + '\n}';
const { ImeKeyboardResizeOverlay: Overlay } = compile(overlaySource, {
  panelLayout: layout, imeStorage, ...metrics, MAX_BOTTOM_OFFSET_VP: 240,
  TouchType: { Down: 0, Move: 1, Up: 2, Cancel: 3 }
});
const drain = async () => { await layout.queue; };
const snapshot = () => [layout.panelHeight, layout.heightCustomized, layout.scale, layout.floatWidth,
  layout.floatHeight, layout.x, layout.y, layout.fixedBottom, layout.floatingBottom, layout.sideInset];
const touch = (overlay, edge, type, x, y) => overlay.edgeTouch(edge, {
  type, changedTouches: [{ id: 1, displayX: x, displayY: y }], stopPropagation() {}
});
(async () => {
  await layout.apply();
  for (const mode of ['standard', 'split', 'onehand', 'floating']) {
    layout.mode = mode;
    await layout.apply();
    const before = snapshot();
    const editor = new Overlay();
    editor.layout = mode;
    editor.areaH = 250;
    editor.areaW = mode === 'floating' ? 400 : 788;
    editor.aboutToAppear();
    const count = writes;
    touch(editor, 'bottom', 0, 300, 800);
    touch(editor, 'bottom', 1, 300, 700);
    touch(editor, 'bottom', 2, 300, 700);
    await drain();
    assert.equal(writes, count, `${mode} drag must remain unsaved`);
    editor.reset();
    await drain();
    assert.equal(writes, count, `${mode} reset must remain unsaved`);
    editor.closeEditor(false);
    editor.aboutToDisappear();
    await drain();
    assert.deepEqual(snapshot(), before, `${mode} cancellation restores all layout fields`);
    assert.equal(writes, count);
    assert.equal(layout.mode, mode);
  }
  layout.mode = 'standard';
  const editor = new Overlay();
  editor.areaH = 250;
  editor.aboutToAppear();
  touch(editor, 'left', 0, 0, 400);
  touch(editor, 'left', 2, 80, 400);
  await drain();
  const count = writes;
  editor.closeEditor(true);
  editor.aboutToDisappear();
  await drain();
  assert.equal(layout.sideInset, 80);
  assert.ok(writes > count);
  assert.equal(flushes, 1, 'one confirmation flushes once');
  const interrupted = new Overlay();
  interrupted.areaH = 250;
  interrupted.aboutToAppear();
  interrupted.reset();
  interrupted.aboutToDisappear();
  await drain();
  assert.equal(layout.sideInset, 80, 'leaving editor cancels reset');
  const floating = new Overlay();
  layout.mode = 'floating';
  floating.layout = 'floating';
  floating.areaH = 250;
  floating.aboutToAppear();
  touch(floating, 'move', 0, 200, 600);
  touch(floating, 'move', 1, 100000, -100000);
  assert.ok(floating.offX >= 0 && floating.offX <= 1);
  assert.ok(floating.boxBottom + floating.boxH <= screen.height - 96);
  touch(floating, 'move', 3, 100000, -100000);
  floating.aboutToDisappear();
  await drain();
  // Keep the preview frame inside narrow displays as well.
  assert.ok(source.includes("this.edgeTouch('move', e)"));
  for (const size of [[360, 640], [800, 1280], [1280, 800]]) {
    screen.width = size[0]; screen.height = size[1];
    const bounded = new Overlay();
    bounded.layout = 'floating';
    bounded.aboutToAppear();
    bounded.startW = Math.min(320, screen.width);
    bounded.startH = 240; bounded.startOffX = 0.5; bounded.startBottom = 24;
    bounded.startTx = 0; bounded.startTy = 0;
    // Reasonable floating-geometry bounds, taken from the same helpers the
    // producer uses (PanelLayout.floatingResize / setFloatingBounds): width
    // in [240, min(720, screenW)], height in [220, min(720, 85% screenH,
    // anchored room)], the whole frame on screen, and the opposite corner
    // anchored. Finiteness alone would pass e.g. a 1px or 5000px frame.
    const startLeft = 0.5 * Math.max(0, screen.width - bounded.startW);
    const anchoredTopEdge = bounded.startBottom + bounded.startH;
    for (const edge of ['top', 'left', 'right', 'bottom']) {
      if (edge !== 'top') { bounded.boxW = Math.min(320, screen.width); bounded.boxH = 240; bounded.boxBottom = 24; bounded.offX = 0.5; }
      bounded.moveEdge(edge, edge === 'left' ? -10000 : 10000, -10000);
      assert.ok(Number.isFinite(bounded.boxW) && Number.isFinite(bounded.boxH) && Number.isFinite(bounded.boxBottom),
        `${edge} geometry stays finite for ${screen.width}x${screen.height}`);
      assert.ok(bounded.boxW >= 240 && bounded.boxW <= Math.min(720, screen.width),
        `${edge} width ${bounded.boxW} within [240, min(720, ${screen.width})]`);
      const heightCap = Math.min(720, Math.floor(screen.height * 0.85),
        edge === 'bottom' ? bounded.startH + bounded.startBottom : screen.height - bounded.boxBottom);
      assert.ok(bounded.boxH >= 220 && bounded.boxH <= heightCap,
        `${edge} height ${bounded.boxH} within [220, ${heightCap}]`);
      assert.ok(bounded.boxBottom >= 0 && bounded.boxBottom + bounded.boxH <= screen.height,
        `${edge} frame stays on screen (bottom=${bounded.boxBottom}, height=${bounded.boxH}, screenH=${screen.height})`);
      assert.ok(bounded.offX >= 0 && bounded.offX <= 1, `${edge} offX fraction within [0, 1]`);
      // Anchoring: the edge opposite the drag must not move (within the
      // min-size clamps of PanelLayout.floatingResize).
      const left = bounded.offX * Math.max(0, screen.width - bounded.boxW);
      if (edge === 'left') assert.ok(Math.abs(left + bounded.boxW - (startLeft + Math.min(320, screen.width))) < 1e-6,
        'left drag keeps the right edge anchored');
      if (edge === 'right') assert.ok(Math.abs(left - startLeft) < 1e-6, 'right drag keeps the left edge anchored');
      if (edge === 'bottom') assert.ok(Math.abs(bounded.boxBottom + bounded.boxH - anchoredTopEdge) < 1e-6,
        'bottom drag keeps the top edge anchored');
      if (edge === 'top') assert.ok(bounded.boxBottom >= 0 && bounded.boxBottom <= bounded.startBottom + bounded.boxH,
        'top drag keeps the bottom edge reachable on screen');
    }
    bounded.aboutToDisappear();
    await drain();
  }
  screen.width = 800; screen.height = 1280;
  layout.mode = 'standard';
  const heightEditor = new Overlay();
  heightEditor.areaH = 250;
  heightEditor.aboutToAppear();
  const initialHeight = layout.panelHeight;
  touch(heightEditor, 'top', 0, 200, 500);
  touch(heightEditor, 'top', 1, 200, -10000);
  assert.ok(heightEditor.boxH <= heightEditor.maxFixedHeight(),
    'fixed height preview never exceeds the display cap maxFixedHeight()');
  assert.ok(heightEditor.boxH >= 180 && heightEditor.boxH <= 720,
    `fixed height ${heightEditor.boxH} within the panel bounds [180, 720]`);
  touch(heightEditor, 'top', 3, 200, -10000);
  await drain();
  assert.equal(layout.panelHeight, initialHeight, 'cancelled height gesture is never applied');
  heightEditor.aboutToDisappear();
  await drain();
  assert.ok(source.includes("Text('取消')") && source.includes("Text('确定')"));
  console.log('PASS keyboard resize preview, reset, cancellation, confirmation, modes and movement bounds');
})().catch(error => { console.error(error); process.exitCode = 1; });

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
  for (const [glyph, label, handler] of [['close','取消','closeEditor(false)'], ['resizeDone','确定','closeEditor(true)'],
    ['resizeReset','重置','this.reset()'], ['resizeMove','移动',"edgeTouch('move', e)"]]) {
    const index = source.indexOf(`this.resizeAction('${glyph}', '${label}')`);
    assert.ok(index >= 0 && source.slice(index).split('\n')[1].includes(handler), label);
  }
  // A raised card limits physical travel, not the separate key-height cap.
  await layout.setExtensionHeight(metrics.RAISED_ASSISTANT_HEIGHT);
  const cardEditor = new Overlay();
  cardEditor.areaH = 250;
  cardEditor.aboutToAppear();
  const expectedCap = Math.max(180, Math.min(720,
    Math.min(layout.fixedCapVp(), screen.height - 32 - metrics.RAISED_ASSISTANT_HEIGHT - cardEditor.boxBottom) -
    (imeStorage.get('keyboardBottomSafeInset') || 0) - metrics.PILL_RAISE_VP));
  assert.equal(cardEditor.maxFixedHeight(), expectedCap);
  cardEditor.aboutToDisappear();
  await drain();
  await layout.setExtensionHeight(0);
  assert.equal(new Overlay().maxFixedHeight !== undefined, true);

  // HM-R5 (task-17): releasing a fixed top/bottom drag keeps the last
  // preview in the host (NO immediate onPreview(-1,-1)). Clearing it first
  // made the host fall back to the pre-drag body while the window was still
  // reserved-tall — the release jump. Only Cancel clears immediately.
  layout.mode = 'standard';
  const releaseEditor = new Overlay();
  releaseEditor.areaH = 250;
  releaseEditor.aboutToAppear();
  const previews = [];
  releaseEditor.onPreview = (...args) => previews.push(args);
  touch(releaseEditor, 'top', 0, 200, 500);
  touch(releaseEditor, 'top', 1, 200, 498);
  assert.equal(previews.at(-1)[2], releaseEditor.maxFixedHeight() - releaseEditor.startH);
  touch(releaseEditor, 'top', 1, 200, 450);
  assert.equal(previews.at(-1)[2], 0);
  const duringDrag = previews.at(-1);
  assert.ok(duringDrag[0] > 250, 'the top drag previews a taller body');
  touch(releaseEditor, 'top', 2, 200, 450);
  assert.equal(previews.at(-1)[2], -1, 'release requests deferred cleanup');
  assert.deepEqual(previews.at(-1).slice(0, 2), duringDrag.slice(0, 2), 'release keeps the preview until the native writes land');
  assert.notDeepEqual(previews.at(-1).slice(0, 2), [-1, -1], 'release must not clear the preview first');
  await drain();
  assert.ok(layout.panelHeight > 180, 'the committed height was applied');
  touch(releaseEditor, 'top', 0, 200, 500);
  touch(releaseEditor, 'top', 1, 200, 450);
  touch(releaseEditor, 'top', 3, 200, 450);
  assert.deepEqual(previews.at(-1), [-1, -1, 0], 'cancel still clears the preview immediately');
  await drain();
  releaseEditor.aboutToDisappear();
  await drain();

  // HM-R5: the drag reserve never closes a live card, and releasing it
  // leaves the card (and its window height) intact.
  await layout.setExtensionHeight(metrics.RAISED_ASSISTANT_HEIGHT);
  const cardHeight = layout.extensionHeightVp();
  await layout.setExtensionHeight(90, false);
  assert.equal(layout.raisedCardHeightVp(), metrics.RAISED_ASSISTANT_HEIGHT, 'reserve keeps the card');
  assert.equal(layout.extensionHeightVp(), metrics.RAISED_ASSISTANT_HEIGHT + 90);
  await layout.releaseDragReserve();
  assert.equal(layout.raisedCardHeightVp(), metrics.RAISED_ASSISTANT_HEIGHT, 'release keeps the card');
  assert.equal(layout.extensionHeightVp(), cardHeight);
  // Committing a drag must never add its displacement to the reserved window.
  await layout.setExtensionHeight(90, false);
  layout.setFixedPosition(40);
  await drain();
  assert.equal(layout.extensionHeightVp(), cardHeight, 'consume drag reserve in the bounds commit, not a later frame');
  layout.setFixedPosition(0); await drain();
  await layout.setExtensionHeight(90, false);
  layout.setFixedPosition(20);
  await layout.setExtensionHeight(90, false); await drain();
  assert.equal(layout.extensionHeightVp(), cardHeight + 90, 'pending commit must not clear a new equal reserve');
  await layout.releaseDragReserve();
  layout.setFixedPosition(0); await drain();
  await layout.setExtensionHeight(0);
  screen.width = 1280; screen.height = 800;
  layout.mode = 'standard';
  layout.setFixedBounds(500, 100);
  await drain();
  assert.equal(imeStorage.get('keyboardBottomOffset'), 100, 'a capped keyboard can still move up');
  assert.equal(layout.fixedHeightPx(1280, 800, 1, true, 0), layout.fixedCapVp() + 100);
  assert.equal(imeStorage.get('keyboardPanelActualHeight'), layout.fixedCapVp() + 100);
  const resized = [];
  layout.panel.resize = async (_, h) => resized.push(h);
  layout.beginResizeEditor(); await drain();
  layout.setFixedPosition(140); await drain();
  await layout.setExtensionHeight(60, false);
  layout.setFixedPosition(100); await drain();
  assert.deepEqual(resized, [768], 'no native window resize on move or release');
  assert.equal(imeStorage.get('keyboardPanelActualHeight'), layout.fixedCapVp() + 100);
  layout.finishResizeEditor(true); await drain();
  assert.deepEqual(resized, [768, layout.fixedCapVp() + 100]);
  const rects = [];
  layout.panel.adjustPanelRect = (_, rect) => rects.push(rect);
  layout.beginResizeEditor(); await drain();
  assert.equal(rects.length, 0, 'opening the editor must not resize the native dock');
  await layout.setExtensionHeight(60, false);
  assert.equal(rects.at(-1).landscapeRect.height, 768, 'upward drag still reserves travel');
  await layout.releaseDragReserve();
  layout.finishResizeEditor(false); await drain();
  const activeRect = rects.at(-1);
  assert.equal(activeRect.landscapeRect.height, 768);
  const extra = 768 - (layout.fixedCapVp() + 100);
  assert.equal(activeRect.landscapeAvoidY, extra + 8 + metrics.PILL_RAISE_VP);
  assert.equal(activeRect.landscapeInputRegion[0].top, extra + 8 + metrics.PILL_RAISE_VP);
  assert.equal(activeRect.landscapeInputRegion[0].height, 768 - activeRect.landscapeInputRegion[0].top);
  delete layout.panel.adjustPanelRect;
  // Keep the first commit in flight while the next gesture and confirmation arrive.
  const hostSource = fs.readFileSync(path.join(root, 'pages/InputMethodPanel.ets'), 'utf8');
  const methods = hostSource.slice(hostSource.indexOf('  private clearPreview()'),hostSource.indexOf('  private numbers()'));
  const { Host } = compile(`export class Host { previewRevision=0; previewBody=-1; previewBottom=-1; ${methods} }`, {panelLayout:layout,...metrics});
  const host = Object.assign(new Host(), {inset:32,tail:()=>26,heightVp:300+32+metrics.PILL_RAISE_VP});
  const saved = new Map();
  layout.settings = { put: async (k,v) => saved.set(k,v), flush: async () => { flushes++; } };
  layout.setFixedBounds(300, 0); await drain();
  const rapid = Object.assign(new Overlay(), {layout:'standard',areaH:238});
  rapid.onPreview = (...args) => { host.previewResize(...args); if(host.previewBody >= 0) rapid.areaH=host.previewBody; };
  rapid.aboutToAppear();
  const flushStart = flushes;
  touch(rapid,'top',0,300,500); touch(rapid,'top',2,300,480);
  touch(rapid,'move',0,300,500); touch(rapid,'move',2,300,430);
  rapid.closeEditor(true); rapid.aboutToDisappear();
  await drain(); await new Promise(resolve=>setImmediate(resolve)); await drain();
  assert.equal(saved.get('height'),320);
  assert.equal(saved.get('fixed_bottom_offset'),70,'latest movement must survive a pending height write');
  assert.equal(imeStorage.get('keyboardBottomOffset'),70);
  assert.equal(flushes-flushStart,1);
  assert.equal(host.previewBody,-1);
  assert.equal(layout.extensionHeightVp(),0);
  // Recreate the native owner and the layout object: no in-memory geometry survives.
  const reopen = async (prefs) => {
    const fresh = new layout.constructor();
    fresh.openSettings = async () => ({ get: async (k, fallback) => prefs.has(k) ? prefs.get(k) : fallback });
    await fresh.attach({ resize: async () => {}, moveTo: async () => {}, changeFlag() {} }, {});
    assert.equal(fresh.settingsLoaded,true);
    return fresh;
  };
  const confirmed = new Map(saved);
  const reopened = await reopen(confirmed);
  assert.equal(reopened.panelHeight,320);
  assert.equal(reopened.heightCustomized,true);
  assert.equal(reopened.panelBottomOffsetVp(),70);
  assert.equal(imeStorage.get('keyboardBottomOffset'),70);
  assert.equal(imeStorage.get('keyboardPanelActualHeight'),320+32+metrics.PILL_RAISE_VP+70);
  const splitPrefs = new Map(confirmed).set('mode','split').set('floating_bottom_offset',125);
  const splitAgain = await reopen(splitPrefs);
  assert.equal(splitAgain.mode,'split');
  assert.equal(splitAgain.panelBottomOffsetVp(),70);
  const floatAgain = await reopen(new Map(splitPrefs).set('mode','floating'));
  assert.equal(floatAgain.mode,'floating');
  assert.equal(floatAgain.panelBottomOffsetVp(),125);
  assert.equal(floatAgain.fixedBottom,70);
  layout.resetPanelHeight(); layout.setFixedPosition(35); await drain();
  assert.equal(layout.heightCustomized,false,'moving alone preserves automatic sizing');
  assert.equal(saved.get('fixed_bottom_offset'),35);
  const beforeCancel = snapshot();
  rapid.aboutToAppear();
  touch(rapid,'move',0,300,500); touch(rapid,'move',2,300,470);
  touch(rapid,'top',0,300,500); touch(rapid,'top',2,300,480);
  rapid.closeEditor(false); rapid.aboutToDisappear();
  await drain(); await new Promise(resolve=>setImmediate(resolve)); await drain();
  assert.deepEqual(snapshot(),beforeCancel);
  assert.equal(saved.get('fixed_bottom_offset'),35);
  assert.equal(layout.extensionHeightVp(),0);
  const afterCancel = await reopen(new Map(saved));
  assert.equal(afterCancel.heightCustomized,false);
  assert.equal(afterCancel.panelBottomOffsetVp(),35);
  for (const [width,height] of [[800,1280],[1280,800]]) {
    Object.assign(screen,{width,height});
    const restored = await reopen(confirmed);
    assert.equal(restored.panelBottomOffsetVp(),70);
    assert.equal(imeStorage.get('keyboardPanelActualHeight'),restored.fixedHeightPx(width,height,1,true,0));
  }
  // Explicit sizes equal to historic defaults must not be auto-migrated.
  for (const height of [300,360]) {
    const custom = await reopen(new Map(confirmed).set('height',height));
    assert.equal(custom.panelHeight,height);
    assert.equal(custom.heightCustomized,true);
  }
  const reset = await reopen(new Map(confirmed).set('fixed_bottom_offset',0));
  assert.equal(reset.panelBottomOffsetVp(),0,'explicit zero beats legacy shared bottom');
  console.log('PASS keyboard resize: rapid confirmation, fresh attach, independent positions, rotation and cancellation');
})().catch(error => { console.error(error); process.exitCode = 1; });

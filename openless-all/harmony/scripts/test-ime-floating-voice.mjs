// Local-only: execute the panel helpers without ArkUI, a device, audio or transport.
import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';
import { test } from 'node:test';
import assert from 'node:assert/strict';
const source = readFileSync(new URL('../entry/src/main/ets/components/ime/ImeVoicePanel.ets', import.meta.url), 'utf8');
function section(start, end) {
  const i = source.indexOf(start), j = source.indexOf(end, i);
  assert.ok(i >= 0 && j > i, start);
  return source.slice(i, j);
}
function panel(panelLayout = {}) {
  const body = section('  private active()', '  private close()') +
    section('  private moveId:', '  @Builder private micKey()') +
    section('  private compactPicker()', '  @Builder private inlineOptions(');
  const js = stripTypeScriptTypes(`class Voice {
${body}
}`);
  const view = Function('panelLayout', 'TouchType', `${js}
return new Voice()`)(panelLayout, { Down: 0, Move: 1, Up: 2, Cancel: 3 });
  return Object.assign(view, { compact: true, pointer: -1, phase: 'recording', audioReady: true, transcript: '前文\n末行' });
}
test('drag follows display deltas, stops on cancellation, excludes mic holds', () => {
  const calls = [];
  const view = panel({ beginMove: () => calls.push('start'), endMove: () => calls.push('end'), drag: (...xy) => calls.push(xy) });
  function touch(type, displayX, displayY) {
    const p = { id: 2, displayX, displayY, windowX: 9, windowY: 2 };
    view.moveWindow({ type, changedTouches: [p], touches: type < 2 ? [p] : [] });
  }
  touch(0, 12, 40); touch(1, 25, 29); touch(2, 40, 55);
  touch(0, 3, 4); touch(3, 3, 4); touch(2, 10, 4);
  view.holding = true; touch(0, 1, 1); touch(1, 2, 2);
  assert.deepEqual(calls, ['start', [13, -11], [28, 15], 'end', 'start', 'end']);
});
test('idle and hands-free options, live subtitle and cancel/timeout actions', () => {
  const view = panel();
  view.phase = 'idle'; assert.equal(view.compactPicker(), false);
  view.picker = 'translate'; assert.equal(view.compactPicker(), true);
  view.phase = 'recording'; assert.equal(view.compactPicker(), true);
  assert.equal(view.compactLastLine(), '末行');
  assert.equal(view.showCaptureIndicator(), true);
  view.holding = view.armed = true; assert.equal(view.compactPicker(), false);
  assert.match(view.hint(), /^松手取消/);
  assert.equal(view.action(), '松手取消输入'); assert.equal(view.showCaptureIndicator(), false);
  view.holding = view.armed = false; view.captureEnded = true;
  assert.match(view.hint(), /^收音已结束/);
  assert.equal(view.action(), '正在处理'); assert.equal(view.showCaptureIndicator(), false);
  view.phase = 'processing'; assert.equal(view.compactPicker(), false);
  view.phase = 'review'; view.status = '请确认后上屏'; assert.equal(view.hint(), '');
  view.status = '处理失败，请确认原文'; assert.equal(view.hint(), view.status);
  assert.equal(view.action(), '原文上屏');
});
test('brush opens the per-take style and language chooser without stopping recording', () => {
  const layout = section('  @Builder private floatingView()', '  @Builder processingKeys()');
  assert.ok(layout.includes(`this.orb('polish', '润色方式与翻译语言'`));
  assert.ok(layout.includes('this.toolsOpen = true'));
  assert.ok(layout.includes('this.voiceOrb()'));
  assert.ok(section('  @Builder private sideOption(', '  @Builder private floatingView()').includes('this.openTool(kind)'));
  const inline = section('  @Builder private inlineOptions(', '  private orbVisible(');
  assert.ok(layout.includes('this.inlineOptions(true, 0)'));
  assert.ok(layout.includes("this.captureBadge(this.langName ? this.compactLastLine() : '')"));
  assert.ok(section('  @Builder private captureBadge(', '  @Builder private sideOption(').includes('Text(original)'));
  for (const kind of ['translate', 'polish']) {
    assert.ok(layout.includes(`this.sideOption('${kind}'`));
    assert.ok(layout.includes(`this.openTool('${kind}')`));
    assert.ok(inline.includes(`HoldOptions({ lift: lift, intent: '${kind}', system: this.systemListening, floatingSize: small ? this.choiceSize() : 0 })`));
  }
  const openTool = section('  private openTool(', '  private floatingMicTouch(');
  assert.ok(openTool.includes('session.changeVoicePicker(kind)'));
  assert.doesNotMatch(openTool, /session\.cancelVoice/);
  assert.match(section('    if (this.floatingSize > 0)', '      Scroll() {'), /if \(this.active\) session.chooseTakeOption\(this.intent, opt\)/);
  assert.ok(layout.includes(`panelLayout.select('floating')`));
  assert.ok(layout.includes(".accessibilityText('拖动语音键盘').onTouch((event: TouchEvent) => this.moveWindow(event))"));
  assert.ok(section('  @Builder private orb(', '  @Builder private voiceOrb()').includes('this.orbTouch(e)'));
});

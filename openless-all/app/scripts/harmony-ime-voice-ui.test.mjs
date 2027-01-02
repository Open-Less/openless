#!/usr/bin/env node
/** UI contracts execute the real marked ArkTS policy, not copied formulas.
 * Node checks do not claim to render ArkUI or validate physical touch delivery.
 */
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';

const panelURL = new URL('../../harmony/entry/src/main/ets/pages/InputMethodPanel.ets', import.meta.url);
const source = readFileSync(panelURL, 'utf8');
function marked(name) {
  const begin = source.indexOf(`// @${name} begin`);
  const end = source.indexOf(`// @${name} end`);
  assert.ok(begin >= 0 && end > begin, `missing source policy ${name}`);
  return source.slice(begin, end);
}
function member(name) {
  const start = source.search(new RegExp(`\\n  (?:private )?${name}\\(`));
  assert.ok(start >= 0, `missing member ${name}`);
  const stops = ['\n  @Builder', '\n  private ', '\n  build()']
    .map((stop) => source.indexOf(stop, start + 1)).filter((stop) => stop > start);
  return source.slice(start, stops.length ? Math.min(...stops) : source.length);
}
const probeMembers = ['voice', 'voiceCanStart', 'voiceCanEdit', 'voiceBody',
  'onVoicePhaseChanged', 'onVoiceLevelChanged', 'voiceCanConfirm', 'auxiliary', 'openAux', 'closeAux',
  'openTools', 'lookupStroke', 'clipTabWidth'].map(member).join('\n');
const compiled = ts.transpileModule(
  `${readFileSync(new URL('../inputmethod/KeyboardMetrics.ts', panelURL), 'utf8')}\n${marked('harmony-header-geometry')}\n${marked('harmony-voice-ui')}\nexport class VoiceProbe {${probeMembers}\n}`,
  { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } },
).outputText;
const api = {};
let starts = 0;
vm.runInNewContext(compiled, { exports: api, inputSession: { startVoice: () => { starts++; } } });
const idle = {
  fullAccess: true, connected: true, editorVerified: true, password: false,
  pendingCommit: false, preedit: '', voicePhase: 'idle', writeInFlight: false,
  commitNeedsConfirmation: false, voiceHolding: false, chinese: true, rimeReady: true,
  utility: 9, expanded: false, voiceHistory: [0, 0, 0, 0, 0, 0, 0], voiceLevel: 0,
  keyboardPanelActualHeight: 244, keyboardBottomSafeInset: 24, keyboardLayout: 'standard',
};
const probe = (patch = {}) => Object.assign(new api.VoiceProbe(), idle, patch);

test('auxiliary panels preserve the local keyboard across tool and tab switches', () => {
  for (const [utility, layer] of [[0, 0], [0, 1], [0, 2], [9, 0], [12, 0], [16, 0]]) {
    const p = probe({ utility, layer });
    p.openTools(0);
    p.openAux(5);
    p.openAux(8);
    p.openAux(11);
    assert.equal(p.layer, 0);
    p.openAux(6);
    p.closeAux();
    assert.deepEqual([p.utility, p.layer], [utility, layer]);
    p.openAux(11);
    p.openAux(11);
    assert.deepEqual([p.utility, p.layer], [utility, layer]);
  }
});

test('stroke lookup prioritizes exact codes, accepts wildcards and clears on reset', () => {
  const strokeTable = readFileSync(new URL('../../resources/rawfile/stroke/han.tsv', panelURL), 'utf8').split('\n');
  const p = probe({ strokeTable });
  p.lookupStroke('h');
  assert.equal(p.strokeCandidates[0], '一');
  p.lookupStroke('h*h');
  assert.ok(p.strokeCandidates.includes('三'));
  assert.equal(new Set(p.strokeCandidates).size, p.strokeCandidates.length);
  p.lookupStroke('');
  assert.equal(p.strokeCandidates.length, 0);
});

test('voice start: every unsafe state rejects, including preedit and pending recovery', () => {
  starts = 0;
  const ready = probe();
  assert.equal(ready.voiceCanStart(), true);
  ready.voice();
  assert.equal(starts, 1);
  assert.equal(ready.utility, 0);
  for (const patch of [
    { fullAccess: false }, { connected: false }, { editorVerified: false },
    { password: true }, { pendingCommit: true }, { preedit: 'ni hao' },
    { writeInFlight: true }, { commitNeedsConfirmation: true },
    ...['starting', 'recording', 'processing', 'review', 'inserting', 'unknown'].map(voicePhase => ({ voicePhase })),
  ]) {
    const blocked = probe(patch);
    assert.equal(blocked.voiceCanStart(), false, JSON.stringify(patch));
    blocked.voice();
    assert.equal(starts, 1, `no microphone call for ${JSON.stringify(patch)}`);
    assert.equal(blocked.utility, 9, 'a rejected start must not navigate or clear composition');
    if (patch.preedit) assert.equal(blocked.preedit, patch.preedit);
  }
  assert.ok(member('voiceStartPanel').includes('.enabled(this.voiceCanStart() || this.voiceHolding)'));
  assert.ok(member('voiceStartPanel').includes('TapGesture().onAction(() => { this.voice(); })'));
  assert.ok(member('voiceCanStart').includes('voiceStartAllowed('));
});

test('voice footer: local editing is idle-only, respects host safety, works in BASIC', () => {
  assert.equal(probe().voiceCanEdit(), true);
  assert.equal(probe({ fullAccess: false }).voiceCanEdit(), true);
  assert.equal(probe({ preedit: 'ni' }).voiceCanEdit(), true, 'local editing can resolve composition');
  assert.equal(probe({ chinese: false, rimeReady: false }).voiceCanEdit(), true);
  for (const patch of [
    { connected: false }, { editorVerified: false }, { password: true },
    { pendingCommit: true }, { voiceHolding: true }, { rimeReady: false },
    { writeInFlight: true }, { commitNeedsConfirmation: true },
    ...['starting', 'recording', 'processing', 'review', 'inserting'].map(voicePhase => ({ voicePhase })),
  ]) assert.equal(probe(patch).voiceCanEdit(), false, JSON.stringify(patch));
  const buttons = member('voiceEditButtons');
  assert.equal((buttons.match(/\.enabled\(this\.voiceCanEdit\(\)\)/g) || []).length, 2);
  assert.ok(buttons.includes('if (this.voiceCanEdit()) inputSession.backspace()'));
  assert.ok(buttons.includes('if (this.voiceCanEdit()) inputSession.enter()'));
  const idlePanel = member('voiceStartPanel');
  assert.ok(idlePanel.includes('this.voiceEditButtons()'));
  assert.ok(idlePanel.includes("'返回键盘', () => {") && idlePanel.includes("inputSession.setMainInputMode('text')"));
  const recording = member('voicePanel');
  assert.ok(!recording.includes('this.voiceEditButtons()'));
  for (const mode of ['polish', 'translate']) assert.ok(recording.includes(`this.pickRecording('${mode}')`));
  const back = recording.slice(recording.lastIndexOf("Button('返回键盘')"));
  assert.ok(back.includes('inputSession.cancelVoice()') && !back.includes('.enabled('));
});

test('review keeps preview and confirmation, with no unsafe new write', () => {
  assert.equal(probe({ voicePhase: 'review' }).voiceCanConfirm(), true);
  for (const patch of [
    { fullAccess: false }, { connected: false }, { editorVerified: false },
    { password: true }, { pendingCommit: true }, { preedit: 'ni' },
    { writeInFlight: true }, { commitNeedsConfirmation: true }, { voicePhase: 'inserting' },
  ]) assert.equal(probe({ voicePhase: 'review', ...patch }).voiceCanConfirm(), false);
  const panel = member('voicePanel');
  assert.ok(panel.includes('Scroll() { Text(this.voiceText)'));
  assert.ok(panel.includes('.enabled(this.voiceCanConfirm())'));
  assert.ok(panel.includes('if (this.voiceCanConfirm()) inputSession.confirmVoice()'));
  const stop = panel.slice(panel.indexOf("Button('说完了')"), panel.indexOf("Button('返回键盘')"));
  assert.ok(stop.includes('inputSession.stopVoice(this.voiceAction, this.voiceChoice)'));
  assert.ok(!stop.includes('fullAccess') && !stop.includes('.enabled('));
});

test('7-sample history follows actual audio, never mutates input, clears on phase changes', () => {
  const previous = [0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6];
  assert.deepEqual([...api.voiceSamples(previous, 0.7, 'recording')], [0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7]);
  assert.deepEqual(previous, [0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6]);
  for (const phase of ['idle', 'starting', 'processing', 'review', 'inserting']) {
    assert.deepEqual([...api.voiceSamples(previous, 1, phase)], Array(7).fill(0));
  }
  for (const level of [NaN, Infinity, -Infinity, undefined]) {
    assert.equal(api.voiceAmplitude(level, 'recording'), 0);
    assert.deepEqual([...api.voiceSamples(Array(7).fill(level), level, 'recording')], Array(7).fill(0));
  }
  assert.equal(api.voiceAmplitude(-1, 'recording'), 0);
  assert.equal(api.voiceAmplitude(2, 'recording'), 1);
  const p = probe({ voicePhase: 'recording', voiceLevel: 0.8 });
  p.onVoiceLevelChanged();
  assert.equal(p.voiceHistory[6], 0.8);
  p.voicePhase = 'processing';
  p.onVoicePhaseChanged();
  assert.deepEqual([...p.voiceHistory], Array(7).fill(0));
  p.onVoiceLevelChanged();
  assert.deepEqual([...p.voiceHistory], Array(7).fill(0));
  assert.ok(source.includes("@LocalStorageLink('voicePhase') @Watch('onVoicePhaseChanged')"));
  assert.ok(source.includes("@LocalStorageLink('voiceLevel') @Watch('onVoiceLevelChanged')"));
});

test('7 and 19 bars: bounded finite heights, symmetric profile, zero amplitude off-recording', () => {
  for (const count of [7, 19]) {
    for (const ceiling of [0, 1, 3, 14, 29, 49]) {
      for (const level of [-10, 0, 0.01, 0.5, 1, 100, NaN, Infinity, -Infinity]) {
        for (const phase of ['recording', 'idle', 'starting', 'processing', 'review', 'inserting']) {
          for (let index = 0; index < count; index++) {
            const height = api.voiceBarHeight(level, phase, index, count, ceiling);
            assert.ok(Number.isFinite(height) && height >= 0 && height <= ceiling);
            assert.equal(height, api.voiceBarHeight(level, phase, count - 1 - index, count, ceiling));
            if (phase !== 'recording' || !Number.isFinite(level) || level <= 0) {
              assert.equal(height, api.voiceBarHeight(0, 'recording', index, count, ceiling));
            }
          }
        }
      }
    }
    assert.equal(api.voiceBarHeight(1, 'recording', (count - 1) / 2, count, 29), 29);
  }
  for (const ceiling of [NaN, Infinity, -Infinity, -1]) {
    assert.equal(api.voiceBarHeight(1, 'recording', 3, 7, ceiling), 0);
  }
  const waves = member('voiceWaveform');
  const arrays = waves.match(/ForEach\(holding \? (\[[\d, ]+\]) : (\[[\d, ]+\])/);
  assert.ok(arrays);
  assert.equal(JSON.parse(arrays[1]).length, 19);
  assert.equal(JSON.parse(arrays[2]).length, 7);
  assert.ok(waves.includes('holding ? this.voiceLevel : this.voiceHistory[index]'));
  assert.ok(waves.includes('voiceBarHeight('));
  assert.ok(waves.includes('index < 10 ? VOICE_TEAL : VOICE_BLUE'));
  assert.ok(waves.includes('duration: this.reducedMotion ? 0 : holding ? 90 : 80'));
  assert.ok(!/Math\.random|setInterval|setTimeout/.test(marked('harmony-voice-ui') + waves));
});

test('mode thumb geometry uses the actual toolbar policy for every width 160–1200vp', () => {
  for (let width = 160; width <= 1200; width++) {
    const control = api.modeControlWidth(width);
    const thumb = api.modeThumbWidth(control);
    assert.ok(thumb > 0);
    assert.ok(Math.abs(thumb * 3 + 6 - control) < 1e-9);
    for (let index = 0; index < 3; index++) {
      const offset = api.modeThumbOffset(control, index);
      assert.ok(offset >= 0 && offset + thumb <= control - 6 + 1e-9);
      if (index) assert.equal(offset - api.modeThumbOffset(control, index - 1), thumb);
    }
  }
  for (const width of [NaN, Infinity, -Infinity, -10, 0, 6]) assert.equal(api.modeThumbWidth(width), 0);
  assert.equal(api.modeThumbOffset(144, NaN), 0);
  assert.equal(api.modeThumbOffset(144, -10), 0);
  assert.equal(api.modeThumbOffset(144, 99), api.modeThumbOffset(144, 2));
  for (const keyboardWidth of [160, 240, 320, 600, 1200]) {
    const width = probe({ keyboardWidth }).clipTabWidth();
    assert.ok(width > 0 && width * 2 + 6 + 72 <= keyboardWidth);
  }
  const tabs = member('clipTabs');
  assert.ok(tabs.includes('Stack({ alignContent: Alignment.Start })'));
  assert.equal((tabs.match(/\.translate\(/g) || []).length, 1);
  assert.ok(tabs.includes('this.utility === 8 ? this.clipTabWidth() : 0'));
  assert.ok(tabs.includes('duration: this.reducedMotion ? 0 : 180'));
  assert.ok(tabs.includes('.accessibilitySelected('));
  assert.ok(!tabs.includes('.shadow(') && !tabs.includes('Button('));
});

test('compact body reserves footer first: 220vp setting and short/floating windows fit', () => {
  for (const actual of [160, 170, 200, 208, 244, 324, 384, 444]) {
    for (const floating of [false, true]) {
      const p = probe({ keyboardPanelActualHeight: actual, keyboardBottomSafeInset: floating ? 0 : 24,
        keyboardLayout: floating ? 'floating' : 'standard' });
      const body = p.voiceBody();
      const footer = api.voiceFooterHeight(body);
      assert.ok(footer >= 0 && footer <= 44 && footer <= body);
      for (const recording of [false, true]) {
        const control = api.voiceControlHeight(body, recording);
        const caption = body - footer >= 44 ? 22 : 0;
        assert.ok(control >= 0 && control <= (recording ? 96 : 60));
        assert.ok(control + caption + footer <= body + 1e-9);
      }
      const scale = api.voiceWaveScale(body, false);
      assert.ok(59 * scale <= api.voiceControlHeight(body, true) + 1e-9, 'seven bars also fit compact circle width');
      if (body >= 44) assert.ok(api.voiceWaveHeight(body, true) + 44 <= body + 1e-9);
      assert.ok(footer * 2 <= body, 'review leaves space for a scrolling preview');
    }
  }
  const compact = api.voiceBodyHeight(244, 24, false);
  assert.ok(api.voiceControlHeight(compact, true) < 96);
  const full = api.voiceBodyHeight(324, 24, false);
  assert.equal(api.voiceControlHeight(full, true), 96);
  assert.equal(api.voiceControlHeight(full, false), 60);
  for (const bad of [NaN, Infinity, -Infinity]) {
    assert.equal(api.voiceBodyHeight(bad, 24, false), 0);
    assert.equal(api.voiceFooterHeight(bad), 0);
    assert.equal(api.voiceControlHeight(bad, true), 0);
  }
});

test('hold overlay is visual-only and original keys remain mounted in a stable Stack', () => {
  for (const name of ['spaceVoiceFeedback', 'voiceWaveform']) {
    const body = member(name);
    assert.ok(body.includes('.hitTestBehavior(HitTestMode.None)'));
    assert.ok(!/\.on(?:Touch|Click|AreaChange|Action\w*|AccessibilityActionIntercept)\(|\.(?:gesture|parallelGesture|priorityGesture)\(/.test(body));
    assert.ok(!/inputSession\.|keyHold\./.test(body));
  }
  const feedback = member('spaceVoiceFeedback');
  assert.ok(feedback.includes("['polish', 'cancel', 'translate']"));
  assert.ok(feedback.includes("['润色', '取消', '翻译']"));
  assert.doesNotMatch(feedback, /Image\(|\.border\(/);
  assert.ok(feedback.includes('this.voiceWaveform(true)'));
  const build = source.slice(source.indexOf('\n  build()'));
  const overlay = build.indexOf('if (this.voiceHolding) { this.spaceVoiceFeedback() }');
  const stack = build.lastIndexOf('Stack({ alignContent: Alignment.Center })', overlay);
  assert.ok(stack > 0 && overlay > stack);
  const stable = build.slice(stack, overlay);
  for (const call of ['this.keyRow(0)', 'this.keyRow(1)', 'this.keyRow(2)', 'this.bottomRow()']) {
    assert.equal(stable.split(call).length - 1, 1, call);
  }
  assert.ok(!stable.includes('voiceHolding') && !stable.includes('voicePhase'));
  assert.ok(!/\.visibility\(|\.opacity\(|\.enabled\(/.test(stable), 'keys must not be hidden/disabled to draw feedback');
  assert.ok(build.includes("if (this.voicePhase !== 'idle' && !this.voiceHolding) { this.voicePanel() }"));
  assert.ok(member('spaceKey').includes('this.spaceTouch(keyId, event)'));
  assert.ok(member('spaceTouch').includes('this.handleKeyTouch(keyId, event)'));
  assert.ok(member('spaceKey').includes('this.keyHold.claimHoldVoice(keyId)'));
  assert.ok(member('handleKeyTouch').includes('this.keyHold.finishTouch('));
});

test('voice-only palette resources exist in both appearances', () => {
  const themeSource = readFileSync(new URL('../../harmony/entry/src/main/ets/inputmethod/ImeTheme.ets', import.meta.url), 'utf8');
  const names = [...themeSource.matchAll(/\$r\('app\.color\.(ime_voice_\w+)'\)/g)].map(match => match[1]);
  assert.equal(new Set(names).size, 7);
  for (const appearance of ['base', 'dark']) {
    const colors = JSON.parse(readFileSync(new URL(`../../harmony/entry/src/main/resources/${appearance}/element/color.json`, import.meta.url), 'utf8')).color;
    assert.equal(new Set(colors.map(color => color.name)).size, colors.length);
    for (const name of names) assert.match(colors.find(color => color.name === name)?.value ?? '', /^#[\da-f]{6}$/i);
  }
});

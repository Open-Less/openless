#!/usr/bin/env node
/** All utility panels: source-derived policy and safety/structure contracts.
 * These tests do not render ArkUI pixels or replace eventual device validation.
 */
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';
import { createRequire } from 'node:module';
const ts = createRequire(import.meta.url)('typescript');

const source = readFileSync(new URL('../../harmony/entry/src/main/ets/pages/InputMethodPanel.ets', import.meta.url), 'utf8');
function member(name, text = source) {
  const start = text.search(new RegExp(`\\n  (?:private )?${name}\\(`));
  assert.ok(start >= 0, `${name} exists`);
  let index = text.indexOf('{', start);
  let depth = 0;
  for (; index < text.length; index++) {
    if (text[index] === '{') depth++;
    if (text[index] === '}' && --depth === 0) return text.slice(start, index + 1);
  }
  assert.fail(`unclosed member ${name}`);
}
const read = name => readFileSync(new URL(`../../harmony/entry/src/main/ets/${name}.ets`, import.meta.url), 'utf8');
function componentProbe(text, names, globals = {}) {
  const methods = names.map(name => member(name, text)).join('\n');
  const exports = {};
  vm.runInNewContext(ts.transpileModule(`export class Probe { ${methods} }`, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText, { exports, ...globals });
  return new exports.Probe();
}

test('current: emoji has a single vertical grid, category-specific columns and fixed footer', () => {
  const text = read('components/ime/ImeEmojiPanel');
  const p = componentProbe(text, ['isKaomojiCategory', 'isWechatCategory', 'columns', 'glyphSizeFor', 'show']);
  const positions = [];
  p.scroller = { scrollTo: ({ xOffset, yOffset }) => positions.push([xOffset, yOffset]) };
  p.show('颜文字');
  assert.equal(p.columns(), 3);
  assert.equal(p.glyphSizeFor('(＾▽＾)'), 14);
  p.show('最近');
  assert.equal(p.columns(), 8);
  assert.equal(p.glyphSizeFor('😀'), 25);
  assert.equal(p.glyphSizeFor('(＾▽＾)'), 13);
  assert.deepEqual(positions, [[0, 0], [0, 0]]);
  const body = text.slice(text.lastIndexOf('  build()')).replace(/\/\/.*$/gm, '');
  assert.match(body, /Text\(this.heading\(\)\).*?Grid\(this.scroller\).*?layoutWeight\(1\)/s);
  assert.equal(body.match(/Scroll\(/g)?.length, 1);
  assert.ok(body.includes('.scrollable(ScrollDirection.Horizontal)'));
  assert.ok(body.includes("back: true, onTap: () => { this.panel = '' }"));
  assert.ok(body.includes('.onClick(() => this.editEmoji(value))'));
  assert.ok(body.includes('.onClick(() => this.editEmoji())'));
  assert.ok(body.includes(".width('100%').height(46)"));
});

test('current: numeric delete rechecks press, editor binding and token at every timer tick', () => {
  const keyboard = read('components/ime/ImeSymbolKeyboard');
  const numbers = keyboard.slice(keyboard.indexOf('@Builder numbers()'), keyboard.lastIndexOf('  build()'));
  assert.match(numbers, /ImeKey\(\{ label: '⌫', numeric: true,[^}]*tap: \(\) => session\.backspace\(\)/);
  assert.match(numbers, /enterGlyph: true,[^}]*tap: \(\) => session\.enter\(\)/);
  const key = read('components/ime/ImeKey');
  assert.match(key, /if \(this\.label === '⌫'\) \{\s*this\.deleteToken = session\.beginDeletePress\(\)\s*this\.armHold\(this\.delay, \(\) => this\.repeatDelete\(\)\)/);
  for (const change of [{ pressed: false }, { owner: 8 }, { deleteToken: 4 }]) {
    const calls = [];
    const session = { bindingVersion: () => 7, ownsDeletePress: token => token === 3,
      backspace: repeat => calls.push(repeat) };
    const p = componentProbe(key, ['repeatDelete'], { session });
    const timers = [];
    Object.assign(p, { pressed: true, owner: 7, deleteToken: 3,
      armHold(ms, tick) { assert.equal(ms, 75); timers.push(tick); },
      finish(cancel) { assert.equal(cancel, true); calls.push('cancel'); } });
    p.repeatDelete();
    assert.equal(p.consumed, true);
    assert.deepEqual(calls, [true]);
    Object.assign(p, change);
    timers.shift()();
    assert.deepEqual(calls, [true, 'cancel']);
    assert.equal(timers.length, 0);
  }
});

test('current: live repeat authority expires on release and cannot revive on a new press', () => {
  const text = read('inputmethod/InputSession');
  const p = componentProbe(text, ['beginDeletePress', 'endDeletePress', 'ownsDeletePress', 'backspace'], { imeStorage: { get: () => true } });
  const calls = [];
  Object.assign(p, { deletePress: 0, playKeySound() {}, live: { backspace: valid => calls.push(valid) } });
  p.backspace(true);
  assert.equal(calls.length, 0);
  p.beginDeletePress();
  p.backspace(true);
  assert.equal(calls[0](), true);
  p.endDeletePress();
  assert.equal(calls[0](), false);
  p.beginDeletePress();
  assert.equal(calls[0](), false);
  p.backspace(true);
  assert.equal(calls[1](), true);
  p.liveQuarantined = true;
  p.backspace();
  p.backspace(true);
  assert.equal(calls.length, 2);
});

test('current: pending Rime repeat cannot duplicate or inherit the next press', () => {
  const p = componentProbe(read('inputmethod/InputSession'),
    ['beginDeletePress', 'endDeletePress', 'ownsDeletePress', 'backspace'], { imeStorage: { get: () => true } });
  const queued = [];
  Object.assign(p, { deletePress: 0, encoding: '', preeditCursor: () => 0, playKeySound() {},
    rimeOperation(op, text, commit, a, b, c, valid, finish) {
      assert.equal(op, 'backspace');
      queued.push({ valid, finish });
    } });
  p.beginDeletePress();
  p.backspace(true);
  p.backspace(true);
  assert.equal(queued.length, 1);
  assert.equal(queued[0].valid(), true);
  p.endDeletePress();
  p.beginDeletePress();
  assert.equal(queued[0].valid(), false);
  p.backspace(true);
  assert.equal(queued.length, 1);
  queued[0].finish();
  p.backspace(true);
  assert.equal(queued.length, 2);
  assert.equal(queued[1].valid(), true);
  p.endDeletePress();
  assert.equal(queued[1].valid(), false);
});

test('current: compact voice routes review, copy-only, recording and busy phases separately', () => {
  const effects = [];
  const session = {};
  for (const name of ['startVoice', 'cancelVoice', 'stopVoice', 'confirmVoice', 'copyVoice']) {
    session[name] = () => effects.push(name);
  }
  const p = componentProbe(read('components/ime/ImeVoicePanel'), ['copyOnly', 'tap', 'micDiameter'], { session });
  p.compact = true;
  for (const height of [100, 148, 200, 244, 324, 384, 444]) {
    p.windowHeight = height;
    assert.ok(p.micDiameter() >= 44 && p.micDiameter() <= 60 && p.micDiameter() + 48 <= height);
  }
  for (const phase of ['starting', 'processing', 'inserting', 'recording', 'review', 'preview_only', 'outcome_unknown', 'idle']) {
    p.phase = phase;
    p.tap();
  }
  assert.deepEqual(effects, ['stopVoice', 'confirmVoice', 'copyVoice', 'copyVoice', 'startVoice']);
});

// Keep the unresolved monolithic contracts visible in unfiltered runs.
function keyboardComponents() {
  const dir = new URL('../../harmony/entry/src/main/ets/components/ime/', import.meta.url);
  return [['InputMethodPanel.ets', source], ...readdirSync(dir).filter(name => name.endsWith('.ets'))
    .map(name => [name, readFileSync(new URL(name, dir), 'utf8')])];
}

test('current: cards use ordinary ArkUI surfaces and expanded rows stay flat', () => {
  for (const [name, text] of keyboardComponents()) {
    assert.doesNotMatch(text, /backgroundBlurStyle|backgroundEffect|visualEffect|LiquidGlass|materialEffect/, name);
  }
  const panels = read('components/ime/ImeFunctionPanels');
  assert.match(panels, /\.backgroundColor\(ImeTheme\.panel\)\.borderRadius\(16\)\s*[^;]{0,160}\.shadow\(\{ radius: 8, color: ImeTheme\.shadow, offsetY: 2 \}\)/);
  assert.match(panels, /\.width\(44\)\.height\(40\)\.borderRadius\(12\)\.backgroundColor\(ImeTheme\.accent\)/);
  assert.match(panels, /\.padding\(10\)\.backgroundColor\(ImeTheme\.panel\)\.borderRadius\(14\)/);
  const header = read('components/ime/ImeHeaderBar');
  const items = header.slice(header.indexOf('@Builder items()'), header.indexOf('Scroll(this.expanded ?'));
  assert.equal(items.match(/ImeTheme\.elevated : Color.Transparent/g)?.length, 2);
  assert.doesNotMatch(items, /\.shadow\(|\.keySurface\(/);
});

test('current: Blank is only a linear spacer, never a Stack decoration or thumb', () => {
  const counts = {};
  for (const [name, text] of keyboardComponents()) {
    const stack = [];
    for (const line of text.split('\n')) {
      const code = line.replace(/\/\/.*$/, '').replace(/(['"`]).*?\1/g, '');
      for (const match of code.matchAll(/\bBlank\(\)|[{}]/g)) {
        if (match[0] === '{') stack.push(code.slice(0, match.index).match(/\b(Row|Column|Stack|Flex|Scroll|Grid)\(.*\)\s*$/)?.[1]);
        else if (match[0] === '}') stack.pop();
        else {
          assert.equal(stack.filter(Boolean).at(-1), 'Row', `${name}: ${line}`);
          assert.match(code.slice(match.index).trim(), /^Blank\(\)(?:\.layoutWeight\((?:1|IME_TOOLBAR_SLOTS \+ 1)\)|\.width\(64\)\s*\}|\.width\(Math\.max\(0, this\.trackWidth \/ 2 - 4\)\)\.height\(1\))?$/);
          counts[name] = (counts[name] || 0) + 1;
        }
      }
    }
  }
  assert.deepEqual(counts, { 'ImeClipboard.ets': 2, 'ImeFunctionPanels.ets': 5, 'ImeHeaderBar.ets': 2 });
});

test('current: toolbar brand, pinned actions and hide control fit every supported width', () => {
  const header = read('components/ime/ImeHeaderBar');
  const slots = Number(read('inputmethod/ImeTools').match(/IME_TOOLBAR_SLOTS: number = ([0-9]+)/)[1]);
  assert.equal(slots, 4);
  const bar = componentProbe(header, ['toolbarSize', 'visibleSlots'], { IME_TOOLBAR_SLOTS: slots });
  for (const width of [0, NaN, Infinity]) {
    bar.headerWidth = width;
    assert.equal(bar.toolbarSize(), 38);
  }
  for (let width = 160; width <= 1200; width++) {
    bar.headerWidth = width;
    const size = bar.toolbarSize();
    assert.ok(size >= 26 && size * (slots + 2) + 2 <= width, `toolbar at ${width}vp`);
    if (width >= 230) assert.equal(size, 38);
  }
  for (const ids of [[], ['photo'], ['a', 'b', 'c', 'd', 'e']]) {
    bar.slots = [...ids];
    assert.deepEqual([...bar.visibleSlots()], ids.concat(['', '', '', '']).slice(0, slots));
    assert.deepEqual(bar.slots, ids);
  }
  for (const token of ["Image($r('app.media.openless_icon'))", 'this.brandSlot(this.toolbarSize())',
    'Math.min(this.toolbarSize(), ImeMetrics.TOOLBAR_ICON)', '.width(this.toolbarSize()).height(38)',
    'this.toolbarSize() / 38', 'OpenLess 工具', "this.panel = this.panel === '工具' ? '' : '工具'",
    "if (this.panel === '剪贴板') { this.panel = ''; return }", "accessibilityText('收起键盘').onClick(() => session.hide())"])
    assert.ok(header.includes(token), token);
});

test('current: soft keycaps retain neutral functions, action enter and centered letter hints', () => {
  const key = read('components/ime/ImeKey');
  const ImeTheme = { key: 'key', action: 'down', functionKey: 'fn', accent: 'enter', shadow: 'shadow', stroke: 'stroke' };
  const cap = componentProbe(key, ['function', 'cap', 'capShadowOptions', 'capStroke', 'compactHint', 'centeredHint'],
    { ImeTheme, Color: { Transparent: 'clear' }, ShadowType: { COLOR: 1 }, $r: name => name });
  for (const [color, normal, down, shadow] of [['#FCFDFD', 'key', 'down', 'shadow'],
    ['#BEC1C6', 'fn', 'key', 'app.color.ime_function_shadow'], ['#1CC58E', 'enter', 'key', 'app.color.ime_enter_shadow']]) {
    Object.assign(cap, { color, pressed: false, flat: false, numeric: false });
    assert.equal(cap.cap(), normal);
    assert.equal(cap.capShadowOptions().color, shadow);
    assert.equal(cap.capShadowOptions().offsetY, 1);
    assert.equal(cap.capStroke(), normal === 'fn' ? 'app.color.ime_function_stroke' : 'stroke');
    cap.pressed = true;
    assert.equal(cap.cap(), down);
    assert.equal(cap.capShadowOptions().radius, 0);
    cap.flat = true;
    assert.equal(cap.capStroke(), 'clear');
  }
  for (const glyphScale of [0.6, 0.85, 1.2]) {
    Object.assign(cap, { glyphScale, code: 'a', legend: '', keyWidth: 38 });
    assert.equal(cap.centeredHint(), true);
    cap.legend = 'ABC';
    assert.equal(cap.centeredHint(), false);
  }
  for (const token of ['.shadow(this.capShadowOptions())', '.translate({ y: this.pressed && !this.flat ? 1 : 0 })',
    '.textAlign(this.centeredHint() ? TextAlign.Center : TextAlign.End)', "this.centeredHint() ? '-50%' : '-100%'"])
    assert.ok(key.includes(token), token);
});

test('current: toolbar catalogue, editing, previews and clipboard each own one bounded scroll region', () => {
  const panels = read('components/ime/ImeFunctionPanels');
  for (const [start, end] of [['struct AssistantPanel', 'struct RemoteComputerPanel'],
    ['struct ImeToolbarEditor', 'struct ImeFunctionPanels'], ['@Builder editorPanel()', '@Builder toolPage(']]) {
    const body = panels.slice(panels.indexOf(start), panels.indexOf(end));
    assert.equal(body.match(/\bScroll\(/g)?.length, 1, start);
    assert.match(body, /Scroll\(\)[\s\S]*?\.layoutWeight\(1\)/);
    assert.doesNotMatch(body, /\.height\((220|300|360|420)\)/);
  }
  const clip = read('components/ime/ImeClipboard');
  assert.equal(clip.match(/\b(?:List|Scroll)\(/g)?.length, 1);
  assert.match(clip, /List\([\s\S]*?\.scrollBar\(BarState.Off\)\.layoutWeight\(1\)/);
  assert.match(panels, /\.rowsTemplate\('1fr 1fr'\)[\s\S]*?\.layoutWeight\(1\)/);
  assert.match(panels, /Text\(this.displayText\(\)\)\.fontSize\('13vp'\)\.width\('100%'\)\s*\}\.layoutWeight\(1\)\.height\(44\)/);
});

test('current: font persistence, phrase insertion, assistant review and toolbar confirmation use real actions', async () => {
  const settings = read('components/settings/ImeSettings');
  const font = componentProbe(settings, ['async setKeyFontSize']);
  const calls = [];
  font.num = () => 22;
  font.save = async (key, value) => { calls.push([key, value]); return value === 24; };
  await font.setKeyFontSize(24); assert.equal(font.keyFontPreview, 24);
  await font.setKeyFontSize(26); assert.equal(font.keyFontPreview, 22);
  assert.deepEqual(calls, [['key_font_size', 24], ['key_font_size', 26]]);
  assert.match(member('keyboardSize', settings), /min: 20, max: 26, step: 2[\s\S]*SliderChangeMode.End[\s\S]*SliderChangeMode.Click[\s\S]*this.setKeyFontSize\(size\)/);
  const clipboard = read('components/ime/ImeClipboard');
  assert.match(clipboard, /ImePhraseCatalog.filter\(session.actorProConfig\(\).snippets/);
  assert.ok(clipboard.includes('session.actorLiteral(ImePhraseCatalog.expand(s.template))'));
  const panels = read('components/ime/ImeFunctionPanels');
  assert.ok(panels.includes('session.confirmToolbarEditor(this.draftSlots.slice(), this.draftTools.slice())'));
  const effects = [];
  const p = componentProbe(panels, ['sendAction', 'sendEnabled'], { session: {
    actorAiGenerate: mode => effects.push(mode), actorAiApply: replace => effects.push(replace),
    actorTranslationCommit: () => effects.push('translation') } });
  Object.assign(p, { polish: true, studio: { aiBusy: true }, panel: '润色' });
  assert.equal(p.sendEnabled(), false); p.sendAction(); assert.deepEqual(effects, []);
  p.studio = {}; p.sendAction(); assert.equal(p.panel, '润色');
  p.studio.aiPreview = '预览'; p.sendAction(); assert.equal(p.panel, '');
  p.studio.aiSelection = '选区'; p.sendAction();
  p.polish = false; p.sendAction(); p.studio.preview = '译文'; p.sendAction();
  assert.deepEqual(effects, ['polish', false, true, 'translation']);
});

test('current: cloud and dictionary controls enforce FULL and revalidate delayed requests and replies', async () => {
  const session = read('inputmethod/InputSession');
  const settings = read('components/settings/ImeSettings');
  assert.ok(settings.includes("checked: this.flag('enabled'), onToggle: (value: boolean) => this.save('enabled', value)"));
  const state = { chinese: true, editorVerified: true, cloudEnabled: true, dictionaryAuto: true };
  let full = false, timer, finish, queries = 0, checks = 0, paints = 0;
  const p = componentProbe(session, ['scheduleCloud', 'checkPublicDictionary', 'toggleCloudCandidates', 'togglePublicDictionaryUpdates'], {
    imeStorage: { get: k => state[k], setOrCreate: (k,v) => { state[k] = v; } },
    clearTimeout: () => {}, setTimeout: fn => { timer = fn; return 1; }, console: { info() {} },
    cloudCandidates: () => { queries++; return new Promise(resolve => { finish = resolve; }); },
    refreshPublicDictionary: async () => { checks++; return {}; }
  });
  Object.assign(p, { context: {}, encoding: 'shi', candidateBase: 0, cloudEpoch: 1, generation: 1, cloudSettings: {},
    fullAccess: () => full, requireFullAccess: () => full, localCandidates: [], presentCandidates: () => paints++,
    writeSetting: (k,v,done) => done() });
  p.toggleCloudCandidates(); p.togglePublicDictionaryUpdates(); p.checkPublicDictionary(); p.scheduleCloud();
  assert.equal(timer, undefined); assert.equal(checks, 0); assert.ok(state.cloudEnabled && state.dictionaryAuto);
  full = true; p.togglePublicDictionaryUpdates(); p.checkPublicDictionary(false); assert.equal(checks, 0);
  p.togglePublicDictionaryUpdates(); assert.equal(checks, 1);
  for (const patch of [{ password: true }, { editorVerified: false }, { pendingCommit: true }, { chinese: false }, { cloudEnabled: false }]) {
    const prev = { ...state }; p.scheduleCloud(); Object.assign(state, patch); timer();
    assert.equal(queries, 0, JSON.stringify(patch)); Object.assign(state, prev, { password: false, pendingCommit: false });
  }
  p.scheduleCloud(); timer(); assert.equal(queries, 1); state.password = true; finish(['过期']);
  await new Promise(resolve => setImmediate(resolve)); assert.equal(paints, 0);
  state.password = false; p.scheduleCloud(); timer(); assert.equal(queries, 2); finish(['是']);
  await new Promise(resolve => setImmediate(resolve)); assert.equal(paints, 1);
  p.toggleCloudCandidates(); assert.equal(state.cloudEnabled, false);
});

test('current: keyboard palette resolves semantic theme tokens in both appearances', () => {
  const expected = {
    base: ['#CFD2D6', '#FCFDFD', '#B4B9C0', '#E6000000', '#80000000', '#1CC58E', '#D7D7DA', '#1F000000', '#A8AEB8'],
    dark: ['#171717', '#5F5F5F', '#4D4D4D', '#E6FFFFFF', '#99FFFFFF', '#23C891', '#555555', '#59000000', '#4D4D4D'],
  };
  const keys = ['ime_panel_background', 'ime_key_background', 'ime_function_background', 'ime_foreground',
    'ime_secondary', 'ime_accent', 'ime_separator', 'ime_key_shadow', 'ime_key_action'];
  const theme = read('inputmethod/ImeTheme');
  const tokens = ['keyboard', 'key', 'functionKey', 'label', 'secondary', 'accent', 'separator', 'shadow', 'action'];
  keys.forEach((key, i) => assert.ok(theme.includes(`static readonly ${tokens[i]}: Resource = $r('app.color.${key}')`), key));
  for (const appearance of ['base', 'dark']) {
    const colors = JSON.parse(readFileSync(new URL(`../../harmony/entry/src/main/resources/${appearance}/element/color.json`, import.meta.url), 'utf8')).color;
    const palette = new Map(colors.map(color => [color.name, color.value]));
    assert.equal(palette.size, colors.length);
    keys.forEach((key, index) => assert.equal(palette.get(key), expected[appearance][index]));
    assert.match(palette.get('ime_key_stroke'), /^#[\da-f]{8}$/i);
    for (const key of ['ime_status_ready', 'ime_status_local']) assert.match(palette.get(key), /^#[\da-f]{6}$/i);
    assert.notEqual(palette.get('ime_status_ready'), palette.get('ime_status_local'));
    for (const key of ['ime_panel_surface', 'ime_panel_elevated', 'ime_panel_selected']) assert.match(palette.get(key), /^#[\da-f]{6}$/i);
    assert.notEqual(palette.get('ime_panel_surface'), palette.get('ime_panel_elevated'));
    assert.notEqual(palette.get('ime_panel_elevated'), palette.get('ime_panel_selected'));
  }
});

test('current: expanded first candidate meets AA on both narrow and wide cards', t => {
  const header = read('components/ime/ImeHeaderBar');
  const cards = header.slice(header.indexOf('@Builder items()'), header.indexOf('export struct ImeExpandedCandidates'));
  assert.equal(cards.split('.fontColor(item.index === 0 ? ImeTheme.candidatePrimary : ImeTheme.label)').length - 1, 2);
  assert.equal(cards.split('.backgroundColor(item.index === 0 ? ImeTheme.elevated : Color.Transparent)').length - 1, 2);
  assert.equal(cards.split('.accessibilityText(item.text)').length - 1, 2);
  const wide = cards.slice(0, cards.indexOf('} else {'));
  assert.ok(wide.includes(".width('100%').constraintSize({ minHeight: 46 })"));
  assert.doesNotMatch(wide, /\.maxLines\(|\.textOverflow\(/);
  assert.ok(cards.includes('.maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })'));
  const resourceName = symbol => {
    const declaration = read('inputmethod/ImeTheme').split('static readonly ' + symbol + ': Resource = ')[1];
    assert.ok(declaration, symbol);
    return declaration.match(/^\$r\('app\.color\.([^']+)'\)/)[1];
  };
  const luminance = hex => {
    assert.match(hex, /^#[\da-f]{6}$/i);
    const linear = hex.slice(1).match(/../g).map(channel => {
      const srgb = Number.parseInt(channel, 16) / 255;
      return srgb <= 0.04045 ? srgb / 12.92 : ((srgb + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2];
  };
  for (const theme of ['base', 'dark']) {
    const colors = JSON.parse(readFileSync(new URL(`../../harmony/entry/src/main/resources/${theme}/element/color.json`, import.meta.url), 'utf8')).color;
    const palette = new Map(colors.map(color => [color.name, color.value]));
    const foreground = palette.get(resourceName('candidatePrimary'));
    const background = palette.get(resourceName('elevated'));
    const a = luminance(foreground);
    const b = luminance(background);
    const contrast = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
    assert.ok(contrast >= 4.5, `${theme}: ${foreground} on ${background} is ${contrast.toFixed(2)}:1, requires 4.5:1`);
    t.diagnostic(`${theme}: first candidate contrast ${contrast.toFixed(2)}:1`);
  }
});

const candidateReady = { connected: true, voicePhase: 'idle', fullAccess: false, rimeReady: true };

test('current: busy candidate taps do not dismiss or debounce; background paging keeps visible picks', () => {
  const header = read('components/ime/ImeHeaderBar');
  assert.ok(header.includes('.onReachEnd(() => { if (!this.live) session.loadMoreCandidates() })'));
  const row = { id: '1', text: '你' };
  for (const live of [false, true]) {
    const calls = [];
    const session = { actorCandidateLabel: r => r.text, selectActorCandidate: r => calls.push(r),
      selectCandidate: (index, text) => calls.push([index, text]) };
    let state;
    const p = componentProbe(header, ['choose'], { session, imeStorage: { get: k => state[k] }, Date: { now: () => 1000 } });
    Object.assign(p, { live, chinese: true, chosenAt: 0, panel: '候选' });
    for (const patch of [{ connected: false }, { actorBlocked: true }, { pendingCommit: true },
      { commitNeedsConfirmation: true }, { writeInFlight: true }, { voiceHolding: true },
      { voicePhase: 'starting' }, { voicePhase: 'recording' }, { voicePhase: 'processing' }, { voicePhase: 'review' }]) {
      state = { ...candidateReady, actorRows: [row], ...patch };
      p.choose(0, '你');
      assert.equal(calls.length, 0, JSON.stringify(patch));
      assert.equal(p.panel, '候选');
      assert.equal(p.chosenAt, 0);
    }
    state = { ...candidateReady, actorRows: [row], candidatesLoading: true };
    p.choose(0, '你');
    assert.deepEqual(calls, live ? [row] : [[0, '你']]);
  }
});

test('current: stale live labels leave the expanded panel and next tap intact', () => {
  const row = { text: '你好', id: '2', revision: '7' };
  const selected = [];
  const session = { actorCandidateLabel: r => r.text, selectActorCandidate: r => selected.push(r) };
  const p = componentProbe(read('components/ime/ImeHeaderBar'), ['choose'], {
    session, imeStorage: { get: key => key === 'actorRows' ? [row] : candidateReady[key] }, Date: { now: () => 1000 },
  });
  Object.assign(p, { live: true, chosenAt: 0, panel: '候选' });
  p.choose(1, '你好');
  p.choose(0, '旧词');
  assert.equal(p.panel, '候选');
  assert.equal(p.chosenAt, 0);
  assert.equal(selected.length, 0);
  p.choose(0, '你好');
  p.choose(0, '你好');
  assert.equal(selected.length, 1);
  assert.equal(selected[0], row);
  assert.equal(p.panel, '');
});

test('current: four-column expanded paging follows clamped scroll offsets and viewport changes', () => {
  const header = read('components/ime/ImeHeaderBar');
  const rail = header.slice(header.indexOf('export struct ImeExpandedCandidates'));
  const p = componentProbe(rail, ['page']);
  const strip = componentProbe(header, ['cell']);
  for (const width of [192, 320, 430, 768]) {
    strip.trackWidth = width;
    assert.equal(strip.cell() * 4, width);
  }
  assert.ok(rail.includes('() => this.page(-1)') && rail.includes('() => this.page(1)'));
  for (const [viewportHeight, yOffset, direction, target] of [[184, 55, 1, 239], [184, 79, -1, 0],
    [144, 221, -1, 83], [40, 1, 1, 47]]) {
    const requests = [];
    p.viewportHeight = viewportHeight;
    p.scroller = { currentOffset: () => ({ yOffset }), scrollTo: r => requests.push([r.xOffset, r.yOffset]) };
    p.page(direction);
    assert.deepEqual(requests, [[0, target]]);
  }
});

test('current: native clipboard grant checks editor privacy and pending writes at callback time', () => {
  const panel = read('components/ime/ImeClipboard');
  const secure = panel.slice(panel.indexOf('PasteButton('), panel.indexOf('if (this.preview)'));
  assert.ok(secure.includes('session.grantClipboardFromPasteButton(result === PasteButtonOnClickResult.SUCCESS, detail)'));
  assert.doesNotMatch(secure, /\.opacity\(|\.backgroundColor\(|\.borderRadius\(|\.shadow\(|\.gesture\(/);
  assert.ok(panel.includes('暂无剪贴板记录'));
  assert.match(panel, /item\.text\)\.maxLines\(2\)[\s\S]*\.swipeAction\(\{ end: this.actions/);
  for (const action of ['authorizeClipboard()', 'pinClipboardItem(item.id)', 'copyClipboardItem(item.id)',
    'pasteClipboardItem(item.id)', 'confirmClipboardPreview(this.lease)', 'cancelClipboardPreview(this.lease)']) {
    assert.ok(panel.includes(`session.${action}`), action);
  }
  const effects = [];
  let state;
  const imeStorage = { get: key => state[key], setOrCreate: (key, value) => { state[key] = value; } };
  const p = componentProbe(read('inputmethod/InputSession'), ['grantClipboardFromPasteButton'], { imeStorage, console: {warn() {}} });
  Object.assign(p, { fullAccess: () => state.fullAccess, clipboardLongTermGranted: () => false,
    ensureClipboardListener: () => effects.push('watch'), readClipboard: manual => effects.push(manual) });
  for (const patch of [{ success: false }, { fullAccess: false }, { connected: false }, { password: true },
    { editorVerified: false }, { pendingCommit: true }, { commitNeedsConfirmation: true }, { writeInFlight: true }, {}]) {
    state = { success: true, fullAccess: true, connected: true, editorVerified: true, ...patch };
    p.client = state.connected ? {} : undefined;
    p.grantClipboardFromPasteButton(state.success);
    if (Object.keys(patch).length) {
      assert.deepEqual(effects, [], JSON.stringify(patch));
      assert.ok(!p.clipboardSessionGranted);
    }
  }
  assert.deepEqual(effects, ['watch', true]);
  assert.equal(state.clipboardGranted, false);
});

test('current: clipboard deletion is single-use and scoped to the original editor and history', () => {
  let editor = 1, history = 1, dialog;
  const removed = [];
  const session = { bindingVersion: () => editor, clipboardHistoryEpoch: () => history,
    deleteClipboardItem: id => removed.push(id), clearClipboardHistory: ids => removed.push(...ids) };
  const p = componentProbe(read('components/ime/ImeClipboard'),
    ['confirmClipboardRemoval', 'consumePendingRemoval', 'settlePendingRemoval'], { session });
  Object.assign(p, { frontendEpoch: 1, panel: '剪贴板', clipboardHistoryReady: true,
    entries: [{ id: 'a', text: 'private text' }], getUIContext: () => ({ showAlertDialog: d => { dialog = d; } }) });
  for (const invalidate of [() => editor++, () => history++, () => p.frontendEpoch++, () => dialog.cancel(),
    () => { p.phrases = true; }, () => p.confirmClipboardRemoval('a')]) {
    p.confirmClipboardRemoval('a');
    assert.ok(!JSON.stringify(dialog).includes('private text'));
    const confirm = dialog.secondaryButton.action;
    invalidate(); confirm(); p.phrases = false; confirm();
    assert.deepEqual(removed, []);
  }
  p.confirmClipboardRemoval();
  p.entries.push({ id: 'b' });
  dialog.secondaryButton.action(); dialog.secondaryButton.action();
  assert.deepEqual(removed, ['a']);
  p.confirmClipboardRemoval('b');
  dialog.secondaryButton.action(); dialog.secondaryButton.action();
  assert.deepEqual(removed, ['a', 'b']);
});

test('current: editor commands recheck privacy and busy state after queueing', async () => {
  const state = {};
  const calls = [];
  const client = { sendExtendAction: async n => calls.push(n), moveCursor: async n => calls.push(`move${n}`),
    selectByMovement: async ({direction}) => calls.push(`extend${direction}`) };
  const imeStorage = { get: k => state[k], setOrCreate: (k, v) => { state[k] = v; } };
  const session = componentProbe(read('inputmethod/InputSession'), ['editorCommand', 'perform', 'restrictedGrant',
    'grantValid', 'moveCursor', 'selectByMovement', 'selectAll', 'copySelection', 'cutSelection', 'pasteSelection'],
    { imeStorage, console: { info() {}, error(e) { throw Error(e); } } });
  Object.assign(session, { queue: Promise.resolve(), modeEpoch: 1, generation: 1, queueEpoch: 1, pendingEdits: 0,
    reserveEdit() { this.pendingEdits++; return true; }, fullAccess: () => state.fullAccess, requireFullAccess: () => state.fullAccess });
  const panel = componentProbe(read('components/ime/ImeFunctionPanels'), ['runAction'], { session });
  for (const [action, expected, restricted] of [['copy', 4, true], ['cut', 3, true], ['paste', 5, true],
    ['selectall', 0, false], ['moveCursor', 'move2', false], ['selectByMovement', 'extend2', false]]) {
    const run = () => action.startsWith('move') || action.startsWith('selectBy') ? session[action](2) : panel.runAction(action);
    for (const patch of [{ fullAccess: false }, { editorVerified: false }, { password: true }, { pendingCommit: true },
      { commitNeedsConfirmation: true }, { writeInFlight: true }, { voicePhase: 'recording' }, { voiceHolding: true },
      { disconnected: true }, { modeChanged: true }, {}]) {
      for (const late of [true, false]) {
        Object.assign(state, { fullAccess: true, editorVerified: true, password: false, pendingCommit: false,
          commitNeedsConfirmation: false, writeInFlight: false, voicePhase: 'idle', voiceHolding: false });
        session.client = client;
        calls.length = 0;
        if (late) run();
        Object.assign(state, patch);
        if (patch.disconnected) session.client = undefined;
        if (patch.modeChanged) session.modeEpoch++;
        if (!late) run();
        await session.queue;
        const allowed = !Object.keys(patch).length || (patch.fullAccess === false && !restricted) ||
          (patch.modeChanged && (!restricted || !late));
        assert.deepEqual(calls, allowed ? [expected] : [], `${action} late=${late} ${JSON.stringify(patch)}`);
        assert.equal(session.pendingEdits, 0);
      }
    }
  }
});

test('current: emoji input and delete recheck local editing permission without requiring FULL', () => {
  let state;
  const calls = [];
  const p = componentProbe(read('components/ime/ImeEmojiPanel'), ['canEditNow', 'editEmoji'], {
    imeStorage: { get: key => state[key] }, session: { insertKaomoji: text => calls.push(text), backspace: () => calls.push('delete') },
  });
  const base = { connected: true, chinese: true, rimeReady: true, fullAccess: false, editorVerified: false, voicePhase: 'idle' };
  for (const patch of [{ connected: false }, { actorBlocked: true }, { pendingCommit: true }, { rimeReady: false },
    { voicePhase: 'recording' }, { voicePhase: 'processing' }, { voiceHolding: true }, { writeInFlight: true },
    { commitNeedsConfirmation: true }]) {
    state = { ...base, ...patch };
    p.editEmoji('😀'); p.editEmoji();
    assert.deepEqual(calls, [], JSON.stringify(patch));
  }
  for (const patch of [{}, { chinese: false, rimeReady: false }, { actorActive: true, rimeReady: false }]) {
    state = { ...base, ...patch };
    p.editEmoji(''); p.editEmoji('😀'); p.editEmoji();
    assert.deepEqual(calls.splice(0), ['😀', 'delete']);
  }
});

test('current: editor button permissions cover all flag combinations in four voice phases', () => {
  const p = componentProbe(read('components/ime/ImeFunctionPanels'), ['editAllowed']);
  const fields = ['connected', 'editorVerified', 'password', 'live', 'actorBlocked', 'pendingCommit',
    'confirmPending', 'writing', 'voiceHolding', 'fullAccess'];
  for (let mask = 0; mask < 1024; mask++) {
    fields.forEach((field, i) => { p[field] = Boolean(mask & (1 << i)); });
    for (const phase of ['idle', 'recording', 'processing', 'review']) {
      p.voicePhase = phase;
      const ready = phase === 'idle' && (mask === 3 || mask === 515);
      assert.equal(p.editAllowed(false), ready);
      assert.equal(p.editAllowed(true), ready && p.fullAccess);
    }
  }
});

test('current: tool grid preserves order and usable widths through resize and paging', () => {
  const text = read('components/ime/ImeFunctionPanels').split('export struct ImeFunctionPanels')[1];
  const ids = Array.from({ length: 10 }, (_, i) => `item${i}`);
  const stored = ['modes', ...ids, 'system'];
  const p = componentProbe(text, ['tools', 'pages', 'sizeTools'], { session: { imeToolOrder: () => stored } });
  Object.assign(p, { toolColumns: 4, toolPageIndex: 1 });
  for (let width = 160; width <= 1200; width++) {
    const first = p.pages()[p.toolPageIndex][0];
    p.sizeTools(width);
    const pages = p.pages();
    assert.ok(pages[p.toolPageIndex].includes(first));
    assert.deepEqual(Array.from(pages.flat()), ids);
    assert.ok(pages.every(page => page.length <= 2 * p.toolColumns));
    assert.ok((width - 8 - 8 * (p.toolColumns - 1)) / p.toolColumns >= 44);
    assert.equal(p.toolColumns, width < 208 ? 3 : 4);
  }
  for (const width of [0, -1, NaN, Infinity]) { p.sizeTools(width); assert.equal(p.toolColumns, 4); }
  assert.ok(text.includes('this.sizeTools(Number(area.width))'));
  assert.ok(text.includes(".columnsTemplate(this.toolColumns === 3 ? '1fr 1fr 1fr' : '1fr 1fr 1fr 1fr').rowsTemplate('1fr 1fr')"));
  assert.ok(text.includes('.index(this.toolPageIndex)') && text.includes('this.toolSwiper.changeIndex(index)'));
});

test('current: photo starts directly, toolbar cancel rolls back and confirm saves a snapshot', () => {
  const text = read('components/ime/ImeFunctionPanels').split('export struct ImeFunctionPanels')[1];
  const calls = [];
  const session = { imeToolOrder: () => ['photo', 'customize'], openPhotoCapture: () => calls.push('photo'),
    confirmToolbarEditor: (slots, tools) => calls.push([slots, tools]) };
  const p = componentProbe(text, ['selectTool', 'initToolbarDraft', 'removeDraftSlot', 'cancelToolbarEdit', 'confirmToolbarEdit'], { session });
  p.selectTool('photo');
  assert.equal(p.panel, '拍照输入');
  assert.deepEqual(calls.splice(0), ['photo']);
  p.storedSlots = ['photo', 'polish', '', ''];
  p.initToolbarDraft(); p.removeDraftSlot('photo'); p.cancelToolbarEdit();
  assert.deepEqual(p.draftSlots, p.storedSlots);
  assert.notEqual(p.draftSlots, p.storedSlots);
  assert.equal(calls.length, 0);
  p.removeDraftSlot('photo'); p.confirmToolbarEdit();
  p.draftSlots[1] = ''; p.draftTools.length = 0;
  assert.deepEqual(calls, [[['', 'polish', '', ''], ['photo', 'customize']]]);
  assert.equal(p.panel, '工具');
});

test('current: floating voice preserves navigation on rejection and requires a separate mic tap', async () => {
  let state;
  const effects = [];
  const imeStorage = { get: k => state[k], setOrCreate: k => effects.push(k) };
  const session = componentProbe(read('inputmethod/InputSession'),
    ['voiceEntryBlocked', 'voiceAllowed', 'canOpenFloatingVoice', 'async startVoice'], { imeStorage });
  Object.assign(session, { context: {}, client: {}, privacyRestricted: () => false,
    fullAccess: () => state.fullAccess, requireFullAccess: () => state.fullAccess, voiceError() {} });
  const panel = componentProbe(source, ['openFloatingVoice'], { session, panelLayout: { select: x => effects.push(x) } });
  assert.ok(source.includes('.onClick(() => this.openFloatingVoice())'));
  const ready = { connected: true, editorVerified: true, fullAccess: true, voicePhase: 'idle' };
  panel.panel = '工具';
  for (const patch of [{ fullAccess: false }, { connected: false }, { editorVerified: false }, { password: true },
    { pendingCommit: true }, { commitNeedsConfirmation: true }, { writeInFlight: true }, { preedit: 'ni hao' },
    { voiceHolding: true }, ...['starting','recording','processing','review','inserting'].map(voicePhase => ({ voicePhase }))]) {
    state = { ...ready, ...patch };
    panel.openFloatingVoice();
    await session.startVoice();
    assert.equal(panel.panel, '工具');
    assert.deepEqual(effects, [], JSON.stringify(patch));
  }
  state = ready;
  session.live = { canHandoff: () => false };
  panel.openFloatingVoice();
  assert.equal(panel.panel, '工具');
  session.live = null;
  panel.openFloatingVoice();
  assert.equal(panel.panel, '');
  assert.deepEqual(effects, ['voice']);
});

test('current: stale or denied voice holds cannot move, release or cancel a later recording', () => {
  for (const end of ['Up', 'Cancel', 'multi', 'unmount']) for (const mode of ['owned', 'denied', 'replaced']) {
    const effects = [], timers = [];
    let active = 1;
    const session = { beginVoiceHold: () => mode === 'denied' ? -1 : active,
      ownsVoiceHold: token => token === active, moveVoiceHold: dy => effects.push(dy),
      releaseVoiceHold: () => effects.push('release'), cancelVoiceHold: () => effects.push('cancel'),
      startVoice: () => effects.push('unexpected tap') };
    const p = componentProbe(read('components/ime/ImeVoicePanel'), ['touch','cancelPress','aboutToDisappear','tap','copyOnly'], {
      session, TouchType: { Down: 0, Move: 1, Up: 2, Cancel: 3 }, clearTimeout() {},
      setTimeout(fn, delay) { assert.equal(delay, 320); return timers.push(fn); } });
    Object.assign(p, { phase: 'idle', pointer: -1, voiceToken: -1, pressEpoch: 0 });
    const touch = (type, windowY, touches = []) => p.touch({ type, touches, changedTouches: [{ id: 7, windowY }] });
    touch(0, 90);
    touch(3, 90);
    touch(0, 90);
    timers[0]();
    assert.equal(p.consumed, false, 'cancelled timer cannot claim a reused pointer');
    timers[1]();
    if (mode !== 'owned') active++;
    touch(1, 50);
    if (end === 'unmount') p.aboutToDisappear();
    else if (end === 'multi') touch(1, 50, [{}, {}]);
    else touch(end === 'Up' ? 2 : 3, 45);
    p.tap();
    p.aboutToDisappear();
    assert.deepEqual(effects, mode !== 'owned' ? [] : end === 'Up' ? [-40, -45, 'release'] : [-40, 'cancel'], `${mode}/${end}`);
  }
});

test('current: floating handle shares the layout budget and ends each drag exactly once', () => {
  const layout = read('inputmethod/PanelLayout');
  assert.match(layout, /FLOAT_HANDLE_VP: number = 32;/);
  assert.match(layout, /fittedHeight = .*FLOAT_HANDLE_VP/);
  assert.ok(source.includes(".height(FLOAT_HANDLE_VP).width('100%')"));
  assert.ok(source.includes('this.floatMoveTouch(e)') && source.includes("panelLayout.select('standard')"));
  for (const end of ['up', 'empty', 'cancel', 'multi', 'resize', 'mode', 'unmount']) {
    const effects = [];
    const panelLayout = { beginMove: () => effects.push('begin'), drag: (x,y) => effects.push([x,y]), endMove: () => effects.push('end') };
    const p = componentProbe(source, ['finishFloatMove', 'floatMoveTouch', 'aboutToDisappear'], {
      panelLayout, inputSession: { unbindPresentationFrame() {} }, TouchType: { Down: 0, Move: 1, Up: 2, Cancel: 3 } });
    Object.assign(p, { mode: 'floating', movePointer: -1, cornerId: -1, panel: '', unbindHostKeyboard() {} });
    const touch = (type, x, count = 1) => p.floatMoveTouch({ type, touches: Array(count).fill({}),
      changedTouches: x === undefined ? [] : [{ id: 2, displayX: x, displayY: 100 - x }] });
    touch(0, NaN); touch(0, 20); touch(1, Infinity); touch(1, 50);
    if (end === 'unmount') p.aboutToDisappear();
    else if (end === 'up') touch(2, 50);
    else if (end === 'empty') touch(2, undefined, 0);
    else if (end === 'cancel') touch(3);
    else {
      if (end === 'mode') p.mode = 'standard';
      if (end === 'resize') p.panel = '键盘大小';
      touch(1, 60, end === 'multi' ? 2 : 1);
    }
    assert.equal(p.movePointer, -1, end);
    touch(1, 70); touch(3); p.aboutToDisappear();
    assert.deepEqual(effects, ['begin', [30, -30], 'end'], end);
  }
});

test('current: microphone ring shows only finite recording levels and never intercepts touches', () => {
  const text = read('components/ime/ImeVoicePanel');
  const p = componentProbe(text, ['levelPercent']);
  for (const phase of ['starting', 'recording', 'idle']) {
    p.phase = phase;
    for (const [level, percent] of [[NaN,0], [Infinity,0], [-Infinity,0], [-1,0], [0,0], [0.37,37], [1,100], [2,100]]) {
      p.level = level;
      assert.equal(p.levelPercent(), phase === 'recording' ? percent : 0);
    }
  }
  assert.match(text, /Progress\(\{ value: this.levelPercent\(\)[^\n]*\n\s*\.width.*'recording' \? ImeTheme.error : ImeTheme.accent\)\s*\.hitTestBehavior\(HitTestMode.None\)/);
});

test('current: compact result reserves a scrollable preview and checks voice authority before dispatch', () => {
  const text = read('components/ime/ImeVoicePanel');
  const p = componentProbe(text, ['micDiameter','close'], { panelLayout: { select: mode => assert.equal(mode,'standard') } });
  const layout = componentProbe(read('inputmethod/PanelLayout'), ['voiceWindowHeight']);
  p.compact = true;
  p.phase = 'idle';
  p.close();
  for (const density of [1,1.5,2,2.625,3,4]) for (let vp = 160; vp <= 1200; vp++) {
    const px = Math.round(vp * density);
    const height = layout.voiceWindowHeight(px, density);
    assert.ok(height <= px && height <= 148 * density + 0.5);
    p.windowHeight = height / density;
    assert.ok(p.micDiameter() >= 44 && p.windowHeight - p.micDiameter() - 6 - 12 >= 30);
  }
  assert.ok(text.includes("this.phase !== 'error' && !(this.compact && this.result())"));
  assert.match(text, /Scroll\(\) \{\s*Text\(this.phase[\s\S]*?\.layoutWeight\(1\).*\.padding\(6\)/);
  const session = read('inputmethod/InputSession');
  const confirm = member('confirmVoice', session);
  assert.ok(confirm.includes('!this.voiceAllowed() || !this.fullAccess()'));
  assert.equal(confirm.split('!this.canInsertVoice(text)').length, 3);
  assert.ok(confirm.indexOf('this.voiceWriteConsumed = true') < confirm.indexOf('grant.client.insertText(text)'));
  assert.ok(member('async startVoice', session).includes('this.voiceEntryBlocked()'));
});

#!/usr/bin/env node
/** All utility panels: source-derived policy and safety/structure contracts.
 * These tests do not render ArkUI pixels or replace eventual device validation.
 */
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import test, { before, describe } from 'node:test';
import vm from 'node:vm';
import { createRequire } from 'node:module';
const ts = createRequire(import.meta.url)('typescript');

const source = readFileSync(new URL('../../harmony/entry/src/main/ets/pages/InputMethodPanel.ets', import.meta.url), 'utf8');
function marked(name) {
  const start = source.indexOf(`// @${name} begin`);
  const end = source.indexOf(`// @${name} end`);
  assert.ok(start >= 0 && end > start, name);
  return source.slice(start, end);
}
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
function expressions(text, attribute = 'enabled') {
  const found = [];
  const pattern = new RegExp(`\\.${attribute}\\(`, 'g');
  let match;
  while ((match = pattern.exec(text))) {
    let depth = 1;
    let end = pattern.lastIndex;
    for (; end < text.length; end++) {
      if (text[end] === '(') depth++;
      if (text[end] === ')' && --depth === 0) break;
    }
    assert.ok(end < text.length);
    found.push(text.slice(pattern.lastIndex, end));
    pattern.lastIndex = end + 1;
  }
  return found;
}
const evaluate = (expression, state) => new Function(`return (${expression});`).call(state);
const api = {};
const voiceEntryEffects = [];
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
  assert.ok(body.includes('.onClick(() => session.insertKaomoji(value))'));
  assert.ok(body.includes('.onClick(() => session.backspace())'));
  assert.ok(body.includes(".width('100%').height(46)"));
});

test('current: live repeat authority expires on release and cannot revive on a new press', () => {
  const text = read('inputmethod/InputSession');
  const p = componentProbe(text, ['beginDeletePress', 'endDeletePress', 'backspace'], { imeStorage: { get: () => true } });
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
describe('original Panel contracts', () => {
before(() => {
const methods = ['localPanelEditing', 'menuSplit', 'menuTileSize', 'menuTileSelected', 'toolTabWidth', 'voiceBody',
  'voiceCanStart', 'floatingVoice', 'toolbarBrandWidth', 'clipboardEditorAllowed'].map(name => member(name)).join('\n');
vm.runInNewContext(ts.transpileModule(
  `${marked('harmony-header-geometry')}\n${marked('harmony-voice-ui')}\n${marked('harmony-panel-ui')}\nexport class PanelProbe {${methods}\n}`,
  { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } },
).outputText, {
  exports: api,
  panelLayout: { select: mode => voiceEntryEffects.push(`layout:${mode}`) },
  inputSession: { startVoice: () => voiceEntryEffects.push('start') },
});
 });
const ready = {
  fullAccess: true, connected: true, editorVerified: true, password: false, pendingCommit: false,
  commitNeedsConfirmation: false, writeInFlight: false, preedit: '', chinese: true, rimeReady: true,
  voicePhase: 'idle', voiceHolding: false, candidatesLoading: false, clipboardItems: [{ id: 'one' }],
  keyboardLayout: 'standard', keySound: false, swipeSymbols: true,
  keyboardPanelActualHeight: 244, keyboardBottomSafeInset: 24,
};
const probe = (patch = {}) => Object.assign(new api.PanelProbe(), ready, patch);

test('all settings, editing and clipboard content scrolls inside the unchanged body/header budget', () => {
  assert.deepEqual([...api.headerPartition()], [83, 42, 40]);
  for (const name of ['shortcutEditor', 'keyboardSettings', 'polishPanel', 'phrasePanel', 'fontPanel', 'clipboardPanel', 'editorPanel', 'toolPage']) {
    const body = member(name);
    assert.equal((body.match(/Scroll\(/g) || []).length, 1, `${name}: one vertical scroll owner`);
    assert.ok(body.includes(".width('100%').layoutWeight(1).scrollBar(BarState.Auto)"), name);
    assert.ok(body.includes('.panelCard()') || body.includes('.backgroundColor(PANEL_SURFACE)'), name);
    assert.ok(!/\.height\((?:220|300|360|420)\)/.test(body), `${name}: no fixed screen-sized content`);
  }
  for (const name of ['shortcutEditorHeader', 'toolTabs', 'toolbarShortcuts', 'pendingBar', 'headerNotice']) {
    assert.ok(member(name).includes('.height(HEADER_BODY_HEIGHT)'), name);
  }
  for (const name of ['shortcutEditorHeader', 'toolTabs', 'headerNotice']) {
    assert.ok(member(name).includes('.width(40).height(HEADER_BODY_HEIGHT)'), `${name}: shared return/tool touch slot`);
  }
  const build = source.slice(source.indexOf('\n  build()'));
  assert.ok(build.indexOf('this.commitNeedsConfirmation') < build.indexOf('this.utility >= 2'));
  assert.ok(build.includes('? HEADER_HEIGHT : HEADER_BODY_HEIGHT + HEADER_SEPARATOR_HEIGHT).width(this.keyboardWidth)'));
});

test('shared cards and actions use ordinary pre-23 ArkUI attributes, no material APIs', () => {
  const card = member('panelCard');
  assert.ok(card.includes('.backgroundColor(PANEL_SURFACE).borderRadius(16).padding(8)'));
  assert.ok(card.includes('.shadow({ radius: 0.5, color: KEY_SHADOW, offsetX: 0, offsetY: 1 })'));
  assert.ok(member('panelAction').includes('.backgroundColor(PANEL_ELEVATED).borderRadius(22)'));
  assert.ok(!/backgroundBlurStyle|backgroundEffect|visualEffect|LiquidGlass|materialEffect/.test(source));
  assert.ok(member('menuTile').includes('radius: 0.5, color: KEY_SHADOW, offsetX: 0, offsetY: 1'));
  assert.doesNotMatch(member('expandedCandidates'), /\.shadow\(|\.keySurface\(/);
});

test('tiles, touch cells and 40vp tool tabs fit every width from 160 to 1200vp', () => {
  for (let width = 160; width <= 1200; width++) {
    const p = probe({ keyboardWidth: width });
    const tile = p.menuTileSize();
    assert.ok(tile >= 44 && tile <= 88);
    const split = p.menuSplit(5);
    assert.ok(Math.max(split, 5 - split) * (tile + 8) <= width + 1e-9);
    const tab = p.toolTabWidth();
    assert.ok(tab > 0 && tab <= 104);
    assert.ok(tab * 3 + 16 + 80 <= width + 1e-9, 'track and two 40vp side slots fit');
    for (const maximum of [4, 6]) {
      const cell = api.panelCellWidth(width, maximum);
      const columns = Math.floor((width - 16 + 1e-8) / (cell + 6));
      assert.ok(cell >= 44 && columns >= 1 && columns <= maximum);
      assert.ok(columns * (cell + 6) + 16 <= width + 1e-8);
    }
  }
  for (const width of [NaN, Infinity, -Infinity, -10, 0]) {
    assert.equal(api.panelTileSize(width), 0);
    assert.equal(api.panelTabWidth(width), 0);
    assert.equal(api.panelCellWidth(width, 4), 0);
  }
  assert.ok(member('menuTile').includes('.margin(4)'));
  assert.ok(member('commonTools').includes('Flex({ wrap: FlexWrap.Wrap'));
  assert.ok(!member('commonTools').includes('Scroll('), 'no nested scrolling tool grid');
  assert.ok(member('toolTabs').includes("this.keyboardWidth < 300 ? ['常用', '输入', '布局']"));
});

test('tool overview retains navigation, shortcut editing, actual layout and toggle selection', () => {
  const tools = member('tools');
  for (const page of [0, 1, 2]) assert.ok(tools.includes(`this.toolPage(${page})`));
  for (const callback of ['.onChange(', '.onContentDidScroll(', '.onAnimationEnd(']) assert.ok(tools.includes(callback));
  const shortcuts = member('toolbarShortcuts');
  assert.ok(shortcuts.includes('this.runShortcut(this.toolbarActions[slot])'));
  assert.ok(shortcuts.includes('this.shortcutSlot = slot; this.utility = 3'));
  assert.ok(shortcuts.includes("this.toolbarActions[slot] !== 'settings' || this.fullAccess"));
  assert.ok(shortcuts.includes('ForEach([0, 1, 2, 3]'));
  assert.doesNotMatch(member('runShortcut'), /case 'voice'/);
  for (const [label, layout] of [['拇指模式', 'split'], ['自动适配', 'standard'], ['悬浮模式', 'floating'], ['单手模式', 'onehand'], ['悬浮语音', 'voice']]) {
    assert.equal(probe({ keyboardLayout: layout }).menuTileSelected(label), true);
    assert.equal(probe({ keyboardLayout: 'other' }).menuTileSelected(label), false);
  }
  assert.equal(probe({ keySound: true }).menuTileSelected('按键音'), true);
  assert.equal(probe({ swipeSymbols: false }).menuTileSelected('上滑输入'), false);
  assert.ok(member('menuTile').includes('.enabled(available).accessibilitySelected(this.menuTileSelected(label))'));
});

test('floating voice rejects unsafe starts before navigation or any microphone side effect', () => {
  voiceEntryEffects.length = 0;
  const navigation = { layer: 2, expanded: true, utility: 1 };
  for (const patch of [
    { fullAccess: false }, { connected: false }, { editorVerified: false }, { password: true },
    { pendingCommit: true }, { commitNeedsConfirmation: true }, { writeInFlight: true }, { preedit: 'ni hao' },
    ...['starting', 'recording', 'processing', 'review', 'inserting'].map(voicePhase => ({ voicePhase })),
  ]) {
    const p = probe({ ...navigation, ...patch });
    assert.equal(p.voiceCanStart(), false, JSON.stringify(patch));
    p.floatingVoice();
    assert.deepEqual({ layer: p.layer, expanded: p.expanded, utility: p.utility }, navigation);
    assert.equal(p.preedit, patch.preedit ?? '');
    assert.deepEqual(voiceEntryEffects, [], `no side effects for ${JSON.stringify(patch)}`);
  }
  // Also pin delegation itself, so new shared start rules cannot be bypassed.
  const delegated = probe({ ...navigation, voiceCanStart: () => false });
  delegated.floatingVoice();
  assert.deepEqual({ layer: delegated.layer, expanded: delegated.expanded, utility: delegated.utility }, navigation);
  assert.deepEqual(voiceEntryEffects, []);
  const allowed = probe(navigation);
  assert.equal(allowed.voiceCanStart(), true);
  allowed.floatingVoice();
  assert.deepEqual({ layer: allowed.layer, expanded: allowed.expanded, utility: allowed.utility },
    { layer: 0, expanded: false, utility: 0 });
  assert.deepEqual(voiceEntryEffects, ['layout:voice', 'start']);
  const entry = member('layoutTool');
  assert.ok(entry.includes("'悬浮语音', () => { this.floatingVoice(); }, this.fullAccess)"));
  assert.match(entry, /Column\(\)\s*{\s*this\.menuTile\([^\n]+'悬浮语音'[^\n]+\n\s*}\.enabled\(this\.voiceCanStart\(\)\)/);
});

test('emoji has scrolling heading/grid, bounded footer and locally guarded backspace in BASIC', () => {
  const emoji = member('emoji');
  assert.ok(emoji.includes('Scroll()'));
  assert.ok(emoji.includes("Text('表情')"));
  assert.ok(emoji.includes('panelCellWidth(this.keyboardWidth, 6)'));
  assert.ok(emoji.includes('voiceFooterHeight(this.voiceBody())'));
  assert.ok(emoji.includes('.enabled(this.localPanelEditing())'));
  assert.ok(emoji.includes('if (this.localPanelEditing()) inputSession.backspace()'));
  assert.ok(emoji.includes("Button('返回键盘')"));
  assert.equal(probe({ fullAccess: false, editorVerified: false }).localPanelEditing(), true);
  assert.equal(probe({ chinese: false, rimeReady: false }).localPanelEditing(), true);
  for (const patch of [{ connected: false }, { pendingCommit: true }, { rimeReady: false },
    { voicePhase: 'recording' }, { voicePhase: 'processing' }, { voiceHolding: true },
    { writeInFlight: true }, { commitNeedsConfirmation: true }]) {
    assert.equal(probe(patch).localPanelEditing(), false, JSON.stringify(patch));
  }
  for (const actual of [160, 200, 208, 244, 324, 384, 444]) {
    const body = probe({ keyboardPanelActualHeight: actual }).voiceBody();
    assert.ok(api.voiceFooterHeight(body) >= 0 && api.voiceFooterHeight(body) < body);
  }
  assert.ok(!emoji.slice(emoji.indexOf("Button('返回键盘')")).includes('.enabled('));
});

test('font, polish, phrases and shortcut configuration retain their real actions and selection sources', () => {
  const font = member('fontPanel');
  assert.ok(font.includes('.accessibilitySelected(this.keyFontSize === size)'));
  assert.ok(font.includes('panelCellWidth(this.keyboardWidth, 4)'));
  for (const action of ['inputSession.setKeyFontSize(size)', 'panelLayout.resizePanel(-20)', 'panelLayout.resizePanel(20)',
    'panelLayout.resizePanel(this.keyboardPanelDefaultHeight - this.keyboardPanelHeight)']) assert.ok(font.includes(action));
  for (const guard of expressions(font)) {
    assert.equal(evaluate(guard, { ...ready, keyboardPanelHeight: 300 }), true);
    assert.equal(evaluate(guard, { ...ready, keyboardPanelHeight: 300, keyboardLayout: 'floating' }), false);
    assert.equal(evaluate(guard, { ...ready, keyboardPanelHeight: 300, keyboardLayout: 'voice' }), false);
    assert.equal(evaluate(guard, { ...ready, keyboardPanelHeight: 300, fullAccess: false }), true);
  }
  const polish = member('polishPanel');
  for (const mode of ['raw', 'light', 'structured', 'formal']) assert.ok(polish.includes(`this.polishOption('${mode}'`));
  assert.ok(polish.includes('当前模式以语音配置为准'));
  assert.ok(!/selectedPolish|polishMode.*=/.test(source), 'do not fabricate persisted selection');
  assert.ok(member('polishOption').includes('inputSession.setPolishMode(mode); this.utility = 0'));
  assert.ok(member('phrasePanel').includes('inputSession.insert(phrase);'));
  assert.ok(member('phrasePanel').includes('this.utility = 0;'));
  assert.ok(member('phrasePanel').includes('this.phraseRecent = [phrase]'));
  const phraseGuard = expressions(member('phrasePanel'))[0];
  assert.equal(evaluate(phraseGuard, { ...ready, fullAccess: false }), true);
  assert.equal(evaluate(phraseGuard, { ...ready, pendingCommit: true }), false);
  const shortcut = member('shortcutEditor');
  assert.ok(shortcut.includes('.accessibilitySelected(this.shortcutSlot === slot)'));
  assert.ok(shortcut.includes('inputSession.setToolbarAction(this.shortcutSlot, action)'));
});

test('cloud/dictionary settings preserve FULL gating and visible real toggle state', () => {
  const settings = member('keyboardSettings');
  // The four legacy cloud/settings actions retain FULL gates; actor controls
  // below this boundary have their own editor/transaction capability guards.
  const legacy = settings.slice(settings.indexOf("Button('打开应用设置')"), settings.indexOf("Text(this.actorActive ? '事务输入已生效'"));
  const guards = expressions(legacy);
  assert.equal(guards.length, 4);
  for (const guard of guards) {
    assert.equal(evaluate(guard, ready), true);
    assert.equal(evaluate(guard, { ...ready, fullAccess: false }), false);
  }
  for (const state of ['cloudEnabled', 'dictionaryAuto']) {
    assert.ok(settings.includes(`.accessibilitySelected(this.${state})`));
    assert.ok(settings.includes(`this.${state} ? PANEL_SELECTED : PANEL_ELEVATED`));
  }
  assert.ok(settings.includes('密码框不查询'));
  assert.ok(settings.includes('公共词库每周检查；学习词仅保存在本机'));
});

test('clipboard keeps the native secure PasteButton, all privacy gates, empty and record cards', () => {
  const panel = member('clipboardPanel');
  assert.ok(/if \(!this\.fullAccess\)[\s\S]*else if \(this\.clipboardAutoRead\)/.test(panel));
  assert.ok(/}\s*else\s*{\s*PasteButton\(/.test(panel));
  const secure = panel.slice(panel.indexOf('PasteButton('), panel.indexOf('Text(this.clipboardStatus'));
  assert.ok(secure.includes(".width(140).height(40)"));
  assert.ok(secure.includes('PasteButtonOnClickResult.SUCCESS'));
  assert.ok(!/\.panelAction\(|\.opacity\(|\.backgroundColor\(|\.borderRadius\(|\.shadow\(|\.gesture\(/.test(secure));
  const pasteGuard = expressions(secure)[0];
  assert.equal(evaluate(pasteGuard, ready), true);
  assert.equal(evaluate(pasteGuard, { ...ready, connected: false }), false);
  assert.equal(evaluate(pasteGuard, { ...ready, pendingCommit: true }), false);
  assert.equal(evaluate(pasteGuard, { ...ready, commitNeedsConfirmation: true }), false);
  assert.equal(evaluate(pasteGuard, { ...ready, writeInFlight: true }), false);
  assert.match(secure, /PasteButtonOnClickResult\.SUCCESS && this\.fullAccess && !this\.clipboardAutoRead/);
  assert.ok(panel.includes("Text('暂无记录')"));
  assert.ok((panel.match(/\.panelCard\(\)/g) || []).length >= 2);
  assert.match(panel, /\.maxLines\(2\)[\s\S]*\.swipeAction\(\{ end: this.clipboardSwipe/);
  const swipe = member('clipboardSwipe');
  assert.ok(panel.includes('.enabled(this.fullAccess && this.connected && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight)'));
  assert.ok(swipe.includes("'复制记录', () => { inputSession.copyClipboardItem(item.id); }, false, this.fullAccess)"));
  assert.ok(swipe.includes('this.confirmClipboardRemoval(item.id)'));
  assert.ok(panel.includes('this.confirmClipboardRemoval()'));
  assert.ok(swipe.includes('inputSession.pinClipboardItem(item.id)'));
  for (const action of ['refreshClipboard()', 'authorizeClipboard()']) {
    assert.ok(panel.includes(`inputSession.${action}`));
  }
  assert.ok(member('clipboardAction').includes('.enabled(available)'));
  assert.ok(member('clipboardAction').includes('active ? PANEL_SELECTED : PANEL_ELEVATED'));
});

test('clipboard quick actions share host/busy guards at render and dispatch; only clipboard writes require FULL', () => {
  const clipboard = member('clipboardPanel');
  assert.ok(!clipboard.includes('this.clipboardEditorShortcuts()'), 'history panel does not duplicate editor toolbar');
  const strip = member('clipboardEditorShortcuts');
  const enabled = expressions(strip);
  assert.equal(enabled.length, 4);
  const handlers = [...strip.matchAll(/\.onClick\(\(\) => \{ ([^\n]+) \}\)/g)].map(match => match[1]);
  assert.equal(handlers.length, 4);
  const cases = [
    ['全选', 'selectAll', false], ['复制', 'copySelection', true],
    ['剪切', 'cutSelection', true], ['光标编辑', 'editor', false],
  ];
  for (const [index, [label, action, fullOnly]] of cases.entries()) {
    assert.ok(strip.includes(`Button('${label}'`));
    for (const patch of [{}, { fullAccess: false }, { connected: false }, { editorVerified: false },
      { password: true }, { pendingCommit: true }, { commitNeedsConfirmation: true },
      { writeInFlight: true }, { voicePhase: 'recording' }, { voiceHolding: true }]) {
      const allowed = Object.keys(patch).length === 0 || (patch.fullAccess === false && !fullOnly);
      const p = probe({ utility: 5, ...patch });
      assert.equal(evaluate(enabled[index], p), allowed, `${label}: ${JSON.stringify(patch)}`);
      const calls = [];
      const session = Object.fromEntries(['selectAll', 'copySelection', 'cutSelection'].map(key => [key, () => calls.push(key)]));
      new Function('inputSession', handlers[index]).call(p, session);
      assert.deepEqual(calls, allowed && action !== 'editor' ? [action] : []);
      assert.equal(p.utility, allowed && action === 'editor' ? 10 : 5);
    }
  }
});

test('editor maintains exact per-action host/password/pending/confirmation and FULL guards', () => {
  const editor = member('editorPanel');
  const guards = expressions(editor);
  assert.equal(guards.length, 6);
  assert.equal(guards.filter(guard => guard.includes('this.fullAccess')).length, 3);
  for (const guard of guards) {
    assert.equal(evaluate(guard, ready), true);
    for (const patch of [{ connected: false }, { editorVerified: false }, { password: true }, { pendingCommit: true }]) {
      assert.equal(evaluate(guard, { ...ready, ...patch }), false, JSON.stringify(patch));
    }
    const clipboard = guard.includes('this.fullAccess');
    assert.equal(evaluate(guard, { ...ready, fullAccess: false }), !clipboard);
    assert.equal(evaluate(guard, { ...ready, commitNeedsConfirmation: true }), false);
    assert.equal(evaluate(guard, { ...ready, writeInFlight: true }), false);
  }
  assert.ok(editor.includes('panelCellWidth(this.keyboardWidth, 4)'));
  assert.equal((editor.match(/\.height\(44\)/g) || []).length, 6);
  for (const action of ['moveCursor', 'selectAll', 'copySelection', 'cutSelection', 'pasteSelection', 'selectByMovement']) {
    assert.ok(editor.includes(`inputSession.${action}(`));
  }
});

test('number pad retains the backspace event chain with execution-time repeat authority', () => {
  const numpad = member('numberPad');
  const backspace = numpad.slice(numpad.indexOf("        Button('⌫',"), numpad.indexOf("        Button('.',"));
  assert.ok(backspace.includes(".fontColor('#FFFFFF').backgroundColor(ACTION_KEY).keySurface()"));
  // Pin the 740e21531 behavior independently of intentional keycap styling changes.
  assert.ok(backspace.includes("if (this.keyHold.repeatAllowed('backspace:numpad')) inputSession.backspace(true)"));
  const behavior = backspace.slice(backspace.indexOf('.enabled(')).replace('inputSession.backspace(true)', 'inputSession.backspace()');
  assert.equal(createHash('sha256').update(behavior.replace(/\s/g, '')).digest('hex'),
    'a2d0822b086352c5b1d2ede69eced9f4f7e8a95870e293f23482d2bc1c1a1f98');
  const enter = numpad.slice(numpad.indexOf('Button(this.enterLabel'));
  assert.ok(enter.includes(".fontColor('#FFFFFF').backgroundColor(ACTION_KEY).keySurface()"));
  assert.ok(enter.includes('inputSession.enter()'));
  const gate = expressions(enter)[0];
  assert.equal(evaluate(gate, { ...ready, fullAccess: false }), true);
  assert.equal(evaluate(gate, { ...ready, pendingCommit: true }), false);
  assert.equal(evaluate(gate, { ...ready, chinese: true, rimeReady: false }), false);
});

test('expanded candidate cards preserve selection/loading/voice safety and paging', () => {
  const expanded = member('expandedCandidates');
  assert.ok(expanded.includes(".columnsTemplate('1fr 1fr 1fr 1fr')"));
  assert.ok(expanded.includes('Grid(this.expandedScroller)'));
  assert.ok(expanded.includes('this.chooseCandidate(handle)'));
  assert.ok(source.includes('inputSession.selectCandidateHandle(captured)'));
  assert.ok(expanded.includes('else if (!this.actorActive && this.hasNext) inputSession.loadMoreCandidates()'));
  assert.ok(expanded.includes('this.visibleHandles(true)'));
  assert.ok(!expanded.includes('.onReachEnd('), 'bounded pages must not fetch endlessly');
  const gates = expressions(expanded).slice(0, 2);
  assert.equal(gates.length, 2, 'actor and legacy candidates both have dispatch guards');
  const actorGate = gates[0];
  assert.equal(evaluate(actorGate, { ...ready, actorBlocked: false }), true);
  for (const patch of [{ actorBlocked: true }, { connected: false }, { pendingCommit: true }, { candidatesLoading: true }, { voicePhase: 'recording' }, { voiceHolding: true }]) {
    assert.equal(evaluate(actorGate, { ...ready, actorBlocked: false, ...patch }), false);
  }
  const gate = gates[1];
  assert.equal(evaluate(gate, ready), true);
  assert.equal(evaluate(gate, { ...ready, fullAccess: false }), true);
  for (const patch of [{ connected: false }, { pendingCommit: true }, { candidatesLoading: true },
    { voicePhase: 'recording' }, { voiceHolding: true }, { rimeReady: false }]) {
    assert.equal(evaluate(gate, { ...ready, ...patch }), false);
  }
});

test('first expanded candidate uses INK on panel surface with WCAG AA contrast in both themes', t => {
  const expanded = member('expandedCandidates');
  for (const label of ['handle.text', 'inputSession.actorCandidateLabel(row)']) {
    assert.ok(expanded.includes(`Text(${label}).fontSize(this.candidateFont()).fontFamily(this.actorFont).fontColor(this.highContrast ? '#000000' : INK)`));
  }
  const grid = expanded.slice(expanded.indexOf('Grid(this.expandedScroller)'));
  assert.equal(grid.split('.maxLines(2)').length - 1, 2);
  assert.equal(grid.split('.textOverflow({ overflow: TextOverflow.Ellipsis })').length - 1, 2);
  assert.equal(source.split('.width(120).labelStyle({ maxLines: 1, overflow: TextOverflow.Ellipsis })').length - 1, 2);
  assert.ok(expanded.includes('.fontWeight(index === 0 ? FontWeight.Medium : FontWeight.Regular)'));
  assert.equal(expanded.match(/\.backgroundColor\(Color.Transparent\)/g)?.length, 2);
  assert.ok(expanded.includes('.backgroundColor(PANEL_SURFACE)'));
  const resourceName = symbol => {
    const alias = source.match(new RegExp(`const ${symbol}: Resource = ImeTheme\\.([a-zA-Z]+);`));
    assert.ok(alias, `${symbol} must use a semantic token`);
    const themeSource = readFileSync(new URL('../../harmony/entry/src/main/ets/inputmethod/ImeTheme.ets', import.meta.url), 'utf8');
    const declaration = themeSource.match(new RegExp(`static readonly ${alias[1]}: Resource = \\$r\\('app\\.color\\.([^']+)'\\);`));
    assert.ok(declaration, `${symbol} must resolve to an actual color resource`);
    return declaration[1];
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
    const foreground = palette.get(resourceName('INK'));
    const background = palette.get(resourceName('PANEL_SURFACE'));
    const a = luminance(foreground);
    const b = luminance(background);
    const contrast = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
    assert.ok(contrast >= 4.5, `${theme}: ${foreground} on ${background} is ${contrast.toFixed(2)}:1, requires 4.5:1`);
    t.diagnostic(`${theme}: first candidate contrast ${contrast.toFixed(2)}:1`);
  }
});

test('floating capsule uses true finite waveform, red capture, guarded start/write and bounded rows', () => {
  const capsule = member('voiceCapsule');
  assert.ok(capsule.includes("this.voicePhase === 'recording' ? VOICE_RECORDING : VOICE_PRIMARY"));
  assert.ok(capsule.includes('.focusable(false).enabled(this.fullAccess)'));
  assert.ok(capsule.includes("this.voicePhase === 'idle' && this.voiceCanStart()"));
  assert.ok(capsule.includes('if (!this.fullAccess) return;'));
  assert.ok(capsule.includes(".enabled(this.fullAccess && this.voicePhase === 'review')"));
  assert.ok(capsule.includes('if (this.voiceCanConfirm()) inputSession.confirmVoice()'));
  assert.ok(capsule.includes("Button('键盘').focusable(false)"));
  assert.ok(capsule.includes("this.selectLayout('standard')"));
  assert.ok(capsule.includes('Column({ space: capsuleRowGap(this.keyboardPanelActualHeight) })'));
  assert.ok(capsule.includes('.height(capsuleReviewHeight(this.keyboardPanelActualHeight))'));
  assert.ok(capsule.includes('.height(capsuleControlHeight(this.keyboardPanelActualHeight)).justifyContent(FlexAlign.Center)'));
  const waveform = member('capsuleWaveform');
  assert.ok(waveform.includes('voiceBarHeight(this.voiceLevel, this.voicePhase, index, 7,'));
  assert.ok(waveform.includes('.hitTestBehavior(HitTestMode.None)'));
  assert.ok(!/\.onTouch\(|\.onClick\(|\.gesture\(|setInterval|Math\.random/.test(waveform));
  for (let height = 28; height <= 148; height++) {
    const control = api.capsuleControlHeight(height);
    const review = api.capsuleReviewHeight(height);
    const gap = api.capsuleRowGap(height);
    assert.ok(control >= 0 && control <= 56);
    assert.ok(control + review + gap + 28 <= height + 1e-9);
    assert.ok(59 * Math.min(1, control / 59) <= control + 1e-9);
    for (let index = 0; index < 7; index++) {
      for (const level of [0, 0.5, 1, NaN, Infinity]) {
        const bar = api.voiceBarHeight(level, 'recording', index, 7, control * 0.52);
        assert.ok(Number.isFinite(bar) && bar >= 0 && bar <= control);
      }
    }
  }
});

test('floating handle keeps its 24vp geometry and drag terminal paths', () => {
  const handle = member('floatingHandle');
  assert.ok(handle.includes(".height(24).width('100%').backgroundColor(PANEL_SURFACE).borderRadius(12)"));
  for (const action of ['panelLayout.resize(-0.1)', 'panelLayout.resize(0.1)', "panelLayout.select('standard')",
    'panelLayout.beginMove()', 'panelLayout.drag(event.offsetX, event.offsetY)']) assert.ok(handle.includes(action));
  assert.ok(handle.includes('.onActionEnd(() => { panelLayout.endMove(); })'));
  assert.ok(handle.includes('.onActionCancel(() => { panelLayout.endMove(); })'));
});

test('Android OpenLess mark and status fit beside Harmony mode controls at every supported width', () => {
  const toolbar = member('keyboardToolbar');
  assert.ok(toolbar.includes("Text('OpenLess')"));
  assert.ok(toolbar.includes("Image($r('app.media.openless_icon'))"));
  assert.ok(toolbar.includes('.onClick(() => { this.openTools(0); })'));
  assert.ok(toolbar.includes('this.fullAccess && this.connected ? STATUS_READY : STATUS_LOCAL'));
  assert.ok(toolbar.includes("this.fullAccess ? '语音润色' : '基础模式'"));
  assert.ok(toolbar.includes('modeThumbOffset(') && toolbar.includes('收起键盘'));
  for (let width = 160; width <= 1200; width++) {
    const brand = probe({ keyboardWidth: width }).toolbarBrandWidth();
    const trailing = (width >= 300 ? 44 : 34) + (width >= 360 ? 112 : 0);
    assert.ok(brand >= (width >= 300 ? 60 : 32), `brand is legible at ${width}vp`);
    assert.ok(brand + api.modeControlWidth(width) + trailing <= width, `header fits ${width}vp`);
  }
});

test('Blank is reserved for linear spacers, not Stack thumbs or fixed-size decorations', () => {
  const spacer = /\bBlank\(\)\.(?:layoutWeight|width)\([\d.]+\)/g;
  const rowBuilders = ['keyboardToolbar', 'shortcutEditorHeader', 'keyRow', 'bottomRow', 'digitRow', 'toolTabs', 'spaceVoiceFeedback'];
  const allowed = rowBuilders.flatMap(name => [...member(name).matchAll(spacer)].map(match => match[0]));
  assert.deepEqual([...source.matchAll(/\bBlank\(\)/g)].map(match => match.index),
    [...source.matchAll(spacer)].map(match => match.index), 'only simple spacer attributes are used');
  assert.equal(allowed.length, [...source.matchAll(spacer)].length, 'all spacers are in known linear builders');
  for (const name of ['keyboardToolbar', 'toolTabs']) {
    assert.match(member(name), /Stack\(\{ alignContent: Alignment\.Start \}\) \{\s*Row\(\) \{\}\.width\(/,
      `${name}: the selection thumb is a decorative Row, not a Blank child of Stack`);
  }
  for (const name of ['voiceWaveform', 'capsuleWaveform']) {
    assert.match(member(name), /Row\(\) \{\}\.width\(/);
  }
});

test('Android stepped keycaps and centered symbol hints preserve neutral function keys and slate actions', () => {
  assert.ok(member('keySurface').includes(".border({ width: this.highContrast ? 2 : 1, color: this.highContrast ? '#000000' : KEY_STROKE, radius: 8 })"));
  assert.ok(member('keySurface').includes('offsetY: 1'));
  const character = member('characterKey');
  const hint = character.slice(character.indexOf('Text(liveSymbolHint'), character.indexOf('.hitTestBehavior(HitTestMode.None)'));
  assert.match(hint, /textAlign\(TextAlign\.Center\)[\s\S]*padding\(\{ top: 1 \}\)/);
  assert.ok(character.includes('auxiliary ? FUNCTION_KEY : KEY'));
  assert.ok(member('bottomKey').includes('.backgroundColor(FUNCTION_KEY)'));
  assert.ok(member('keyRow').includes(".fontColor('#FFFFFF').backgroundColor(ACTION_KEY).keySurface()"));
  for (const builder of ['emoji', 'voiceEditButtons']) {
    const actions = member(builder).slice(member(builder).indexOf("Button('⌫'"));
    assert.equal((actions.match(/\.fontColor\('#FFFFFF'\)\.backgroundColor\(ACTION_KEY\)/g) || []).length, 2);
    assert.ok(actions.includes('inputSession.backspace()') && actions.includes('inputSession.enter()'));
  }
});

test('Android keyboard surfaces and slate action palette resolve in both appearances', () => {
  const expected = {
    base: ['#DDE0E5', '#FFFFFF', '#C6CBD3', '#17191C', '#666B72', '#2B5EED', '#D7D7DA', '#24253140', '#374353'],
    dark: ['#1A1A1C', '#40434A', '#2D3036', '#F1F3F6', '#A6ADB8', '#3D7EFF', '#444444', '#00000000', '#52647A'],
  };
  const keys = ['ime_panel_background', 'ime_key_background', 'ime_function_background', 'ime_foreground',
    'ime_secondary', 'ime_accent', 'ime_separator', 'ime_key_shadow', 'ime_key_action'];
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

});

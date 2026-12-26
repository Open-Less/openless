import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
const read = path => readFileSync(new URL('../' + path, import.meta.url), 'utf8').replaceAll('\r\n', '\n');
const app = 'app/src/main/java/com/openless/app/';
const typing = read('kotlin/ImeTypingPanel.kt') + read('kotlin/ImeTouchArbiter.kt');
const strip = read('kotlin/ImeCandidateStrip.kt');
const host = read(app + 'ComposeImeControls.kt');
const ui = read(app + 'mainui/compose/designsystem/OpenLessImeControls.kt');
const mochi = 'mochi-adapter/src/main/java/com/openless/app/mainui/compose/designsystem/mochi/';
const adapter = read(mochi + 'ActionControls.kt');
const glyphs = read(mochi + 'KeyboardGlyph.kt');
const layouts = read('kotlin/ImeKeyboardModels.kt');
const service = read('kotlin/OpenLessImeService.kt');
const mutate = (source, before, after) => {
  const mutant = source.replace(before, after);
  assert.notEqual(mutant, source, before);
  return mutant;
};
const contract = (grid, choices, controls) => {
  const release = grid.split('fun up(pointer:')[1].split('private fun suppress')[0];
  assert.match(release, /State.PRESSED -> if \(validRelease\) effect\(s, Action.TAP\)/);
  assert.equal(release.match(/Action\.TAP/g)?.length, 1);
  assert.match(grid, /fun cancelTouch\([\s\S]*repeatValid=false[\s\S]*captures.clear\(\)[\s\S]*handler.removeCallbacks\(pulse\)/);
  assert.match(grid, /grid.invalidateActions\(\)\s+preeditControls\?\.cancelInteractions/);
  assert.match(choices, /it.label == label && \(it.forget != null\) == canForget/);
  assert.match(choices, /fun cancelInteractions\([\s\S]*candidateControls\?\.cancelInteractions\(\)/);
  assert.match(controls, /current\(\)\s+while \(true\)[\s\S]*PointerEventPass.Initial[\s\S]*change.consume\(\)/);
  assert.doesNotMatch(grid + choices + controls, /ui\.feice\.mochi|currentInputConnection|OpenLessNative\./);
};
contract(typing, strip, ui);
const repeating = mutate(typing, 'State.PRESSED -> if (validRelease) effect(s, Action.TAP)', 'State.PRESSED -> effect(s, Action.TAP)');
const staleChoice = mutate(strip, 'it.label == label', 'true');
const unconsumed = mutate(ui, 'change.consume()', 'Unit');
assert.throws(() => contract(repeating, strip, ui), assert.AssertionError);
assert.throws(() => contract(typing, staleChoice, ui), assert.AssertionError);
assert.throws(() => contract(typing, strip, unconsumed), assert.AssertionError);
assert.match(read(app + 'MainActivity.kt'), /ImeSurfaceHost.candidate = if \(hostMode == HostMode.COMPOSE\) ComposeImeControls else null/);
assert.match(read('kotlin/ImeSurfaceHost.kt'), /context is InputMethodService/);
for (const name of ['ImeModeBar', 'ImeKeyboardHeader', 'ImeTypingPanel', 'ImeCandidateStrip']) {
  assert.match(read(`kotlin/${name}.kt`), /ImeSurfaceHost.controls\(/);
}
assert.match(read('kotlin/ImeStrokePanel.kt'), /ImeCandidateStrip\(/);
// A fresh space hold must publish the service grant before returning to refreshHeldVoice.
const voiceStart = service.split('private fun buildKeyboardView()')[1]
  .split('onVoiceStart = {')[1].split('onVoiceEnd = {')[0];
const startingGrant = start => {
  assert.match(start, /toggleDictation\(holdCapture = true\).*if \(recording\) \{ viewVoiceOwner = ImeRequestOwner\(sessionEpoch, imeRequestId\) typingVoiceOwner = viewVoiceOwner renderVoiceUi\(\) \} recording/);
};
const startCode = voiceStart.replace(/\/\/[^\n]*/g, '').replace(/\s+/g, ' ');
startingGrant(startCode);
const missingGrant = mutate(startCode, 'renderVoiceUi()', '');
assert.throws(() => startingGrant(missingGrant), assert.AssertionError);
assert.match(service, /snapshot\.canCancel && typingVoiceOwner\?\.matches\(sessionEpoch, imeRequestId\) == true/);
for (const method of ['onStartInput', 'onFinishInputView', 'onFinishInput']) {
  assert.ok(service.split(`override fun ${method}(`)[1].split('override fun')[0].includes('typingPanel?.closeTransientUi()'));
}
for (const marker of ['setViewTreeLifecycleOwner', 'setViewTreeSavedStateRegistryOwner', 'setParentCompositionContext', 'disposeComposition()', 'Lifecycle.State.DESTROYED', 'generation == ticket', 'OpenLessTheme(tokens)']) assert.ok(host.includes(marker), marker);
for (const [wrapper, button] of [['MochiTextAction', 'MochiButton'], ['MochiIconAction', 'MochiIconButton']]) {
  assert.ok(ui.includes(wrapper + '('));
  assert.ok(adapter.split('fun ' + wrapper + '(')[1].split('\n}')[0].includes(button + '('));
}

const blocks = source => {
  const code = source.replace(/\/\*[\s\S]*?\*\/|\/\/[^\n]*/g, '');
  return declaration => {
    const start = code.indexOf(declaration);
    const end = code.indexOf('\n}', start);
    assert.ok(start >= 0 && end > start, declaration);
    return code.slice(start, end).replace(/\s+/g, ' ').trim();
  };
};

// Follow the live face, not its localized or temporary cursor label, into both text slots.
const keyStyles = source => {
  const block = blocks(source);
  const entry = block('fun OpenLessImeControls(');
  const faces = block('fun KeyFaces(');
  const roles = block('enum class Kind(');
  const button = block('fun ImeButton(');
  const label = block('fun ImeLabel(');
  assert.ok(entry.includes('is ImeControlContent.Keys -> KeyFaces(model, active)'));
  assert.ok(faces.includes('model.faces.forEach { face -> val spec = face.spec key(spec.id) {'));
  assert.ok(faces.includes('val kind = when { ' +
    'spec.action == ImeKeyAction.Enter -> Kind.Return ' +
    'spec.action == ImeKeyAction.Space -> Kind.Space ' +
    'glyph != null -> Kind.Icon ' +
    'spec.auxiliary -> Kind.Auxiliary else -> Kind.Letter } ' +
    'ImeButton("ime-key-${spec.id}", face.label, active, { model.activate(spec) }, ' +
    'Modifier.fillMaxSize(), description = face.description, kind = kind, ' +
    'selected = face.selected, pressed = face.pressed, enabled = model.enabled, glyph = glyph, hint = face.hint)'));
  assert.ok(roles.includes('val cap: Boolean = false'));
  for (const [role, size, weight, cap] of [
    ['Letter', 16.5, 'Normal', true], ['Space', 12, 'Normal', true],
    ['Auxiliary', 12.5, 'Medium', true], ['Return', 12.5, 'Medium', true],
    ['Icon', 12.5, 'Normal', true], ['Mode', 12.5, 'Normal'],
    ['Choice', 17, 'Normal'], ['First', 17, 'Bold'], ['Brand', 16, 'Bold'], ['VoiceCancel', 15, 'Normal'],
  ]) {
    assert.ok(roles.includes(` ${role}(${size}.sp, FontWeight.${weight}${cap ? ', cap = true' : ''}),`), role);
  }
  assert.ok(button.includes('kind: Kind = Kind.Choice,'));
  assert.ok(button.includes('kind.cap -> if (colors.isDark) Color(0xFF3D3D3D) else Color.White'));
  assert.ok(button.includes('KeyboardSymbol(glyph, ink) { ImeLabel(label, ink, kind) }'));
  assert.ok(button.includes('MochiTextAction(target, palette, enabled, 0.dp, radius, fire, keyboard = true) {'));
  assert.ok(button.includes('else if (hint != null) { Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { ' +
    'ImeLabel(label, ink, kind, Modifier.padding(top = 4.dp)) ' +
    'MochiMeasuredText(hint, TextStyle(color = colors.contentSecondary, fontSize = 9.sp), ' +
    'Modifier.align(Alignment.TopEnd).padding(end = 3.dp).clearAndSetSemantics { }) } } else ImeLabel(label, ink, kind)'));
  assert.ok(label.includes('MochiMeasuredText(label, TextStyle(color = ink, fontSize = kind.fontSize, ' +
    'fontWeight = kind.fontWeight), modifier.padding(horizontal = inset).clearAndSetSemantics { })'));
};
keyStyles(ui);
for (const [before, after] of [
  ['ImeKeyAction.Space -> Kind.Space', 'ImeKeyAction.Space -> Kind.Auxiliary'],
  ['Space(12.sp, FontWeight.Normal, cap = true)', 'Space(12.sp, FontWeight.Normal)'],
  ['Auxiliary(12.5.sp, FontWeight.Medium', 'Auxiliary(12.5.sp, FontWeight.Normal'],
  ['Return(12.5.sp, FontWeight.Medium', 'Return(12.5.sp, FontWeight.Normal'],
  ['Mode(12.5.sp, FontWeight.Normal', 'Mode(12.5.sp, FontWeight.Medium'],
  ['description = face.description, kind = kind', 'description = face.description, kind = Kind.Letter'],
  ['glyph = glyph, hint = face.hint', 'glyph = null, hint = face.hint'],
  ['ImeLabel(label, ink, kind, Modifier.padding', 'ImeLabel(label, ink, Kind.Letter, Modifier.padding'],
  ['else ImeLabel(label, ink, kind)', 'else ImeLabel(label, ink, Kind.Choice)'],
  ['fontSize = kind.fontSize', 'fontSize = 17.sp'],
  ['fontWeight = kind.fontWeight', 'fontWeight = FontWeight.Normal'],
]) {
  const mutant = mutate(ui, before, after);
  assert.throws(() => keyStyles(mutant), assert.AssertionError, before);
}

// A key's icon box is independent of the button target and the candidate strip.
const keyGlyphs = ({ layouts, ui, adapter, glyphs }) => {
  const keyboard = blocks(layouts)('object ImeKeyboardLayouts {');
  const composing = 'if(language == ImeTypingLanguage.PINYIN && composing)';
  assert.ok(keyboard.includes(`id = ${composing} "syllable_separator" else "shift", ` +
    `label = ${composing} "分词" else if (letterCase == ImeLetterCase.CAPS_LOCK) "⇪" else "⇧", ` +
    `action = ${composing} ImeKeyAction.Text("'") else ImeKeyAction.Shift,`));
  assert.ok(keyboard.includes('fun backspaceKey(): ImeKeySpec = ImeKeySpec( id = "backspace", ' +
    'label = "⌫", action = ImeKeyAction.Backspace,'));
  for (const layer of ['letters', 'numbers', 'symbols']) {
    const rows = keyboard.split(`private fun ${layer}Rows(`)[1]?.split('private fun ')[0];
    assert.ok(rows?.includes(layer === 'numbers' ? 'backspaceKey().copy(label = "删除", weight = 1f)' :
      'add(backspaceKey()) } return listOf(row1, row2, row3)'), layer);
  }
  const block = blocks(ui);
  const entry = block('fun OpenLessImeControls(');
  const candidates = block('fun CandidateRow(');
  assert.ok(block('fun KeyFaces(').includes('key(spec.id) { val glyph = when (spec.action) { ' +
    'ImeKeyAction.Shift -> if (spec.label == "⇪") KeyboardGlyph.CAPS else KeyboardGlyph.SHIFT ' +
    'ImeKeyAction.Backspace -> KeyboardGlyph.BACKSPACE else -> null } val kind = when {'));
  assert.ok(entry.includes('is ImeControlContent.Candidates -> CandidateRow(model, active)'));
  assert.ok(entry.includes('ImeButton("ime-preedit-clear", "×", active, model.clear, ' +
    'Modifier.width(44.dp).fillMaxHeight(), description = model.clearLabel, ' +
    'enabled = model.enabled, glyph = KeyboardGlyph.CLEAR)'));
  assert.ok(candidates.includes('ImeButton("ime-cand-dismiss", "×", active, model.dismiss, ' +
    'Modifier.width(44.dp).fillMaxHeight(), enabled = model.enabled, ' +
    'description = model.dismissLabel, glyph = KeyboardGlyph.CLEAR)'));
  assert.ok(candidates.includes('ImeButton("ime-cand-expand", if (model.expanded) "⌃" else "⌄", active, model.toggle, ' +
    'Modifier.width(44.dp).fillMaxHeight(), enabled = model.enabled && model.cells.isNotEmpty(), ' +
    'description = model.toggleLabel, glyph = if (model.expanded) KeyboardGlyph.COLLAPSE else KeyboardGlyph.EXPAND)'));
  assert.ok(block('fun ImeButton(').includes('if (glyph != null) { ' +
    'MochiIconAction(target, palette, enabled, 44.dp, fire, keyboardRadius = radius) { ' +
    'KeyboardSymbol(glyph, ink) { ImeLabel(label, ink, kind) } } } else {'));
  assert.match(blocks(adapter)('fun MochiIconAction('), /MochiIconButton\( .* size = target, .* content = content, \) }$/);

  const symbol = blocks(glyphs)('fun KeyboardSymbol(');
  assert.equal(symbol.slice(symbol.indexOf('val ready by ')),
    'val ready by produceState(initialValue = false, key1 = context) { ' +
    'MochiLucide.preload(context) value = true } if (!ready) { loading() return } ' +
    'val name = when (glyph) { KeyboardGlyph.SHIFT -> "arrow-big-up" KeyboardGlyph.CAPS -> "arrow-big-up-dash" ' +
    'KeyboardGlyph.BACKSPACE -> "delete" KeyboardGlyph.EXPAND -> "chevron-down" ' +
    'KeyboardGlyph.COLLAPSE -> "chevron-up" KeyboardGlyph.CLEAR -> "x" } ' +
    'val size = when (glyph) { KeyboardGlyph.SHIFT, KeyboardGlyph.CAPS, KeyboardGlyph.BACKSPACE -> 15.dp ' +
    'KeyboardGlyph.EXPAND, KeyboardGlyph.COLLAPSE, KeyboardGlyph.CLEAR -> 18.dp } ' +
    'MochiLucideIcon(name = name, tint = ink, size = size, contentDescription = null)');
};
const sources = { layouts, ui, adapter, glyphs };
keyGlyphs(sources);
for (const layer of ['letters', 'numbers', 'symbols']) {
  const start = layouts.indexOf(`private fun ${layer}Rows(`);
  const end = layouts.indexOf('private fun ', start + 1);
  assert.ok(start >= 0 && end > start, layer);
  const rows = layouts.slice(start, end);
  const mutant = mutate(layouts, rows, rows.replace('backspaceKey()', 'otherKey()'));
  assert.throws(() => keyGlyphs({ ...sources, layouts: mutant }), assert.AssertionError, layer);
}
for (const [file, before, after] of [
  ['ui', 'KeyboardGlyph.CAPS else KeyboardGlyph.SHIFT', 'KeyboardGlyph.SHIFT else KeyboardGlyph.CAPS'],
  ['ui', 'ImeKeyAction.Backspace -> KeyboardGlyph.BACKSPACE', 'ImeKeyAction.Backspace -> KeyboardGlyph.CLEAR'],
  ['ui', 'glyph = KeyboardGlyph.CLEAR', 'glyph = KeyboardGlyph.BACKSPACE'],
  ['ui', 'KeyboardGlyph.COLLAPSE else KeyboardGlyph.EXPAND', 'KeyboardGlyph.EXPAND else KeyboardGlyph.COLLAPSE'],
  ['ui', 'enabled, 44.dp, fire', 'enabled, 15.dp, fire'],
  ['ui', 'KeyboardSymbol(glyph, ink)', 'KeyboardSymbol(KeyboardGlyph.SHIFT, ink)'],
  ['adapter', 'size = target,', 'size = 15.dp,'],
  ['glyphs', '"arrow-big-up-dash"', '"arrow-big-up"'],
  ['glyphs', '"delete"', '"x"'],
  ['glyphs', '15.dp', '18.dp'],
  ['glyphs', '18.dp', '15.dp'],
  ['glyphs', '15.dp', '10.dp'],
  ['glyphs', 'KeyboardGlyph.BACKSPACE -> 15.dp\n        KeyboardGlyph.EXPAND',
    'KeyboardGlyph.EXPAND -> 15.dp\n        KeyboardGlyph.BACKSPACE'],
  ['glyphs', 'size = size,', 'size = 18.dp,'],
  ['glyphs', 'size = size,', ''],
  ['glyphs', 'loading()', 'Unit'],
]) {
  const mutant = mutate(sources[file], before, after);
  assert.throws(() => keyGlyphs({ ...sources, [file]: mutant }), assert.AssertionError, before);
}
console.log('IME source contract and negative mutations OK');

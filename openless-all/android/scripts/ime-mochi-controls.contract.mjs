import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
const read = path => readFileSync(new URL('../' + path, import.meta.url), 'utf8').replaceAll('\r\n', '\n');
const app = 'app/src/main/java/com/openless/app/';
const typing = read('kotlin/ImeTypingPanel.kt');
const strip = read('kotlin/ImeCandidateStrip.kt');
const host = read(app + 'ComposeImeControls.kt');
const ui = read(app + 'mainui/compose/designsystem/OpenLessImeControls.kt');
const adapter = read('mochi-adapter/src/main/java/com/openless/app/mainui/compose/designsystem/mochi/ActionControls.kt');
const service = read('kotlin/OpenLessImeService.kt');
const contract = (grid, choices, controls) => {
  assert.match(grid, /!didRepeat[\s\S]*else if \(!wasLongPress\)/);
  assert.match(grid, /handler.removeCallbacks\(hold\)\s+handler.removeCallbacks\(repeat\)/);
  assert.match(grid, /grid.invalidateActions\(\)\s+preeditControls\?\.cancelInteractions/);
  assert.match(choices, /it.label == label && \(it.forget != null\) == canForget/);
  assert.match(choices, /candidateControls.cancelInteractions\(\)/);
  assert.match(controls, /current\(\)\s+while \(true\)[\s\S]*PointerEventPass.Initial[\s\S]*change.consume\(\)/);
  assert.doesNotMatch(grid + choices + controls, /ui\.feice\.mochi|currentInputConnection|OpenLessNative\./);
};
contract(typing, strip, ui);
assert.throws(() => contract(typing.replace('!didRepeat', 'true'), strip, ui));
assert.throws(() => contract(typing, strip.replace('it.label == label', 'true'), ui));
assert.throws(() => contract(typing, strip, ui.replace('change.consume()', 'Unit')));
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
  assert.ok(start.includes('toggleDictation() if (recording) { ' +
    'viewVoiceOwner = ImeRequestOwner(sessionEpoch, imeRequestId) ' +
    'typingVoiceOwner = viewVoiceOwner renderVoiceUi() } recording'));
};
const startCode = voiceStart.replace(/\/\/[^\n]*/g, '').replace(/\s+/g, ' ');
startingGrant(startCode);
assert.throws(() => startingGrant(startCode.replace('renderVoiceUi()', '')));
assert.match(service, /snapshot\.canCancel && typingVoiceOwner\?\.matches\(sessionEpoch, imeRequestId\) == true/);
for (const method of ['onStartInput', 'onFinishInputView', 'onFinishInput']) {
  assert.ok(service.split(`override fun ${method}(`)[1].split('override fun')[0].includes('typingPanel?.closeTransientUi()'));
}
for (const marker of ['setViewTreeLifecycleOwner', 'setViewTreeSavedStateRegistryOwner', 'setParentCompositionContext', 'disposeComposition()', 'Lifecycle.State.DESTROYED', 'generation == ticket', 'OpenLessTheme(tokens)']) assert.ok(host.includes(marker), marker);
for (const [wrapper, button] of [['MochiTextAction', 'MochiButton'], ['MochiIconAction', 'MochiIconButton']]) {
  assert.ok(ui.includes(wrapper + '('));
  assert.ok(adapter.split('fun ' + wrapper + '(')[1].split('\n}')[0].includes(button + '('));
}
console.log('IME source contract and negative mutations OK');

import { readFileSync } from 'node:fs';
import assert from 'node:assert/strict';
import test from 'node:test';
const read=p=>readFileSync(new URL('../'+p,import.meta.url),'utf8');
const android=read('openless-all/android/kotlin/OpenLessImeService.kt');
const harmony=read('openless-all/harmony/entry/src/main/ets/inputmethod/InputSession.ets');
test('Android experimental capture waits for native speech admission and forces raw stop',()=>{
  assert.match(android,/getBoolean\("ime_speech_draft",false\)/);
  assert.match(android,/put\("raw", rawModeArmed \|\| speechDraft!=null\)/);
  assert.match(android,/if\(!beginSpeechDraft\(start\)\)start\(\)/);
  assert.match(android,/speechDraft\?\.bind\(identity\)/);
  assert.match(android,/speechDraft\?\.finalText\(event.optString\("text"\),event.optJSONArray\("wordAlternatives"\)\)/);
  assert.match(android,/p\.observeSelection\(newSelStart,newSelEnd,candidatesStart,candidatesEnd\)/);
  assert.match(android,/p\.observeExtracted\(token,text\)/);
  const beginSpeech = android.slice(android.indexOf('private fun beginSpeechDraft('), android.indexOf('private fun paintSpeechPreview('));
  // SpeechCoordinator is DraftOnly: admission may start capture, never the retired writer.
  assert.match(beginSpeech,/AndroidSpeechPreedit\([\s\S]*?enabled=false\)/);
  assert.match(beginSpeech,/speechNativeAllowed=false/);
  assert.doesNotMatch(beginSpeech,/\.acquire\s*\(|\.bindLease\s*\(/);
  assert.match(beginSpeech,/speechNativeAllowed=false\s+start\(\)/);
  assert.match(android,/isEnabled=speechPreedit\?\.touched!=true/);
});
test('Harmony feature snapshots default-off policy, only previews and explicitly confirms',()=>{
  assert.match(harmony,/speechDraftEnabled: boolean = false/);
  assert.match(harmony,/settings.get\('speechDraftEnabled', false\)/);
  assert.match(harmony,/if \(text && !this.voiceStreaming\) this.confirmVoice\(\)/);
  assert.match(harmony,/imeStorage.setOrCreate\('voiceText',frame.text\)/);
  assert.match(harmony,/this.voice.revokeDraft\(\)/);
  const voice=read('openless-all/harmony/entry/src/main/ets/inputmethod/VoiceClient.ets');
  assert.match(voice,/await run.speech.start\(generation\)/);
  assert.match(voice,/streaming: run.speech !== undefined/);
  assert.match(voice,/run.speech.finalText\(reply.value.rawText,reply.value.wordAlternatives\|\|\[\]\)/);
  assert.doesNotMatch(voice,/setPreviewText|finishTextPreview|deleteForward/);
});
test('native speech providers cannot be reached through Harmony Web IPC',()=>{
  const bridge=read('openless-all/harmony/entry/src/main/ets/HarmonyApi.ets');
  assert.equal((bridge.match(/command.startsWith\('ime_speech_'\)/g)||[]).length,2);
});

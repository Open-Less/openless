// Sherpa 1.13.8 treats every nonempty Whisper language as a model token.
// "auto" is a SenseVoice setting. In multilingual Whisper it can exit the host.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8');

for (const path of [
  '../shared/local-asr/sherpa_engine/native.rs',
  '../../windows/src-tauri/src/asr/local/sherpa_engine/native.rs',
  '../../macos/src-tauri/src/asr/local/sherpa_engine/native.rs',
]) {
  const source = read(path);
  assert.match(source, /model\.whisper\.language\s*=\s*c""\.as_ptr\(\)/, path);
  assert.match(source, /model\.sense_voice\.language\s*=\s*c"auto"\.as_ptr\(\)/, path);
}

for (const path of [
  '../src-tauri/src/asr/local/sherpa_runtime.rs',
  '../../android/rust/src/asr/sherpa_runtime.rs',
]) {
  const source = read(path);
  assert.match(
    source,
    /OfflineWhisperModelConfig\s*\{[^}]*language:\s*Some\(String::new\(\)\)/,
    path,
  );
  assert.match(source, /OfflineSenseVoiceModelConfig\s*\{[^}]*language:\s*Some\("auto"/, path);
}

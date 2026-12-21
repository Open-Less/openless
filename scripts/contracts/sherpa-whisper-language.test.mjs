// Sherpa 1.13.8 treats every nonempty Whisper language as a model token.
// "auto" is a SenseVoice setting. In multilingual Whisper it can exit the host.
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { REPO_ROOT } from '../cicd/lib/context.mjs';

const read = (rel) => readFileSync(join(REPO_ROOT, rel), 'utf8');

{
  const path = 'crates/sherpa-engine/src/native.rs';
  assert.ok(existsSync(join(REPO_ROOT, path)), `missing ${path}`);
  const source = read(path);
  assert.match(source, /model\.whisper\.language\s*=\s*c""\.as_ptr\(\)/, path);
  assert.match(source, /model\.sense_voice\.language\s*=\s*c"auto"\.as_ptr\(\)/, path);
}

const runtimePaths = [
  'openless-all/android/rust/src/asr/sherpa_runtime.rs',
];

for (const path of runtimePaths) {
  const source = read(path);
  assert.match(
    source,
    /OfflineWhisperModelConfig\s*\{[^}]*language:\s*Some\(String::new\(\)\)/,
    path,
  );
  assert.match(source, /OfflineSenseVoiceModelConfig\s*\{[^}]*language:\s*Some\("auto"/, path);
}

console.log('sherpa-whisper-language.test.mjs passed');

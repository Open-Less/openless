import assert from 'node:assert/strict';
import { readFileSync, existsSync } from 'node:fs';
const read = (p) => readFileSync(new URL('../' + p, import.meta.url), 'utf8');
const cargo = read('../macos/src-tauri/Cargo.toml');
assert.doesNotMatch(cargo, /qwen3-asr-rs\s*=|whisper-rs\s*=|tokenizers\s*=/);
const modules = read('../macos/src-tauri/src/asr/local/mod.rs');
assert.doesNotMatch(
  modules,
  /mod mlx_worker|mod qwen_engine|mod whisper_provider|mod apple_speech_provider/,
);
assert.doesNotMatch(modules, /mod retired|QwenBackend|mod models/);
assert.equal(
  existsSync(new URL('../../macos/src-tauri/src/asr/local/retired.rs', import.meta.url)),
  false,
);
const native = read('../macos/src-tauri/src/core_adapters.rs');
assert.doesNotMatch(native, /LocalAsrCache|LocalWhisperCache|LocalQwenEngine|AppleSpeechAsr/);
const worker = read('../macos/src-tauri/src/asr/local/experimental/textstream.rs');
assert.match(
  worker,
  /installed\(&directory\)[^]*?verification\.verify\(Model::TextStream[^]*?models\.check_lease[^]*?Command::new\(install::python/,
);
const verification = read(
  '../macos/src-tauri/src/asr/local/experimental/textstream/package_cache.rs',
);
assert.match(verification, /verify_package\(model, directory\)/);
assert.match(verification, /meta\.ino\(\)/);
assert.match(verification, /meta\.ctime_nsec\(\)/);
assert.match(verification, /before != after/);
assert.match(native, /with_local_startup_spawner/);
assert.match(worker, /TextStreamChunk\s*\{\s*text: finalized \+ draft\.as_str\(\),\s*offset: 0/);
const core = read('crates/openless-core/src/local_asr_service.rs');
const activate = core.match(/    fn activate\([^]*?(?=\n    fn )/)[0];
assert.doesNotMatch(activate, /\.(?:prepare|preload|preload_lease|download_native_model)\(/);
const page = read('src/features/local-asr/index.tsx');
for (const name of ['handleDownload', 'handleDownloadSherpa', 'handlePrepareFoundry']) {
  const body = page.match(new RegExp('const ' + name + ' = async[^]*?(?=\\n  const )'))[0];
  assert.doesNotMatch(body, /activateLocalAsr|activateSherpaProvider|preloadLocalAsr|handleEnable/);
}
assert.doesNotMatch(
  read('src/features/local-asr/settings/LocalModelPicker.tsx'),
  /preloadLocalAsr/,
);
console.log('local inference lifecycle and optional runtime isolation contracts passed');

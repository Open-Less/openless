import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
const read = (path) => readFileSync(new URL('../' + path, import.meta.url), 'utf8');

const adapters = read('../macos/src-tauri/src/core_adapters.rs');
assert.match(adapters, /ExperimentalNativeRuntime::new/);
assert.match(
  adapters,
  /store\.models_root_dir\(\)[^]*?default_models_root\(\)[^]*?retire_macos_local_models/,
);
assert.doesNotMatch(adapters, /register\(provider_type[^]*?qwen_cache/);
const router = adapters.slice(
  adapters.indexOf('let transcription ='),
  adapters.indexOf('let polisher ='),
);
assert.doesNotMatch(router, /LOCAL_QWEN3|LOCAL_WHISPER|Qwen|Whisper/);
assert.match(router, /apple_speech::PROVIDER_ID/);
assert.match(router, /apple_speech::AppleSpeechTranscriptionEngine/);
const apple = read('../macos/src-tauri/src/asr/apple_speech.rs');
assert.doesNotMatch(apple, /ModelStore|ExperimentalNativeRuntime|download_model/);
assert.match(read('../macos/Info.plist'), /NSSpeechRecognitionUsageDescription/);
// macOS registers Apple Speech and its own Sherpa adapter; Foundry stays in Windows.
assert.doesNotMatch(adapters, /TauriNativeTranscriptionEngine|FoundryNativeRuntime/);
assert.match(
  read('../windows/src-tauri/src/core_adapters.rs'),
  /struct TauriNativeTranscriptionEngine/,
);
const buildScript = read('../macos/src-tauri/build.rs');
assert.doesNotMatch(buildScript, /local_asr_sherpa|cfg\(target_os/);
const availability = adapters.slice(
  adapters.indexOf('fn runtime_status('),
  adapters.indexOf('fn release(', adapters.indexOf('fn runtime_status(')),
);
assert.match(availability, /LocalAsrRuntime::Generic => Err\(BackendError::new/);

// Foundry is a desktop adapter; mobile must not compile its file-manager calls.
const commands = read('../macos/src-tauri/src/commands/mod.rs');
assert.match(commands, /mod foundry_asr;/);
assert.match(commands, /pub use foundry_asr::\*;/);

const service = read('crates/openless-core/src/experimental_asr.rs');
const run = service.slice(
  service.indexOf('    async fn run('),
  service.indexOf('    pub fn release_runtime('),
);
assert.doesNotMatch(run, /runtime\.prepare/);
assert.match(service, /saved\.download_pending/);
const native = read('../macos/src-tauri/src/asr/local/experimental.rs');
assert.match(native, /models\.lease\(model\)[^]*?runtime\.prepare\(model[^]*?models\.check_lease/);

const channels = read('src/features/providers/ChannelList.tsx');
assert.match(channels, /data-retired-local-asr=/);
assert.match(channels, /disabled=\{retired\}/);
assert.match(
  read('src/features/providers/channelCatalog.ts'),
  /os === 'mac' && isRetiredMacAsrProvider/,
);
const page = read('src/features/local-asr/ExperimentalAsrSection.tsx');
assert.match(page, /experimentalAsr\.memoryHint/);
assert.match(page, /controller/);
const controller = read('src/lib/useExperimentalAsr.ts');
assert.match(controller, /deleteExperimentalAsr/);
const vault = read('../macos/src-tauri/src/persistence/credentials.rs');
assert.match(vault, /retire_macos_local_asr\(\)[^]*?ChangeOrigin::LocalOnly/);
console.log('macOS legacy ASR retirement and lazy experimental runtime contracts passed');

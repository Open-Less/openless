//! Foundry and Sherpa native speech recognition runtimes.
#[path = "../../../../native/asr_local/foundry.rs"]
pub mod foundry;
#[path = "../../../../native/asr_local/foundry_native.rs"]
pub mod foundry_native;
pub mod foundry_provider;
#[path = "../../../../native/asr_local/foundry_runtime.rs"]
pub mod foundry_runtime;
use openless_tauri_shared::asr_local::native_model_receipt;
pub use openless_tauri_shared::asr_local::sherpa;
#[path = "../../../../native/asr_local/sherpa_engine.rs"]
pub(crate) mod sherpa_engine;
#[path = "../../../../native/asr_local/sherpa_provider.rs"]
pub mod sherpa_provider;
#[path = "../../../../native/asr_local/sherpa_runtime.rs"]
pub mod sherpa_runtime;
pub use openless_tauri_shared::asr_local::test_run;

#[allow(unused_imports)]
pub use foundry_provider::FoundryLocalWhisperAsr;
#[allow(unused_imports)]
pub use foundry_runtime::FoundryLocalRuntime;
#[allow(unused_imports)]
pub use sherpa_provider::SherpaOnnxAsr;
#[allow(unused_imports)]
pub use sherpa_runtime::SherpaOnnxRuntime;

/// Retired channel IDs are used only for UI retirement and scoped cleanup.
pub const PROVIDER_ID: &str = "local-qwen3";
pub const LOCAL_QWEN3_MLX_PROVIDER_ID: &str = "local-qwen3-mlx";
pub const LOCAL_QWEN3_C_PROVIDER_ID: &str = "local-qwen3-c";

pub const LOCAL_WHISPER_PROVIDER_ID: &str = "local-whisper";

pub fn is_local_whisper(id: &str) -> bool {
    id == LOCAL_WHISPER_PROVIDER_ID
}

pub fn is_local_qwen3(id: &str) -> bool {
    matches!(
        id,
        PROVIDER_ID | LOCAL_QWEN3_MLX_PROVIDER_ID | LOCAL_QWEN3_C_PROVIDER_ID
    )
}

pub const APPLE_SPEECH_PROVIDER_ID: &str = "apple-speech";

//! Native local speech runtimes. macOS uses opt-in experimental modules only;
//! old IDs remain metadata-only and cannot link their former inference libraries.
pub mod experimental;
pub use openless_tauri_shared::asr_local::{sherpa, test_run};
pub(crate) mod sherpa_engine;

// Distinct managed-state types preserve the desktop IPC state contract.
pub(crate) struct FoundryLocalRuntime;
pub(crate) struct SherpaOnnxRuntime;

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

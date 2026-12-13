//! Foundry and Sherpa native speech recognition runtimes.
#[path = "../../../../../../windows/src-tauri/src/asr/local/foundry.rs"]
pub mod foundry;
#[path = "../../../../../../windows/src-tauri/src/asr/local/foundry_native.rs"]
pub mod foundry_native;
#[path = "foundry_provider.rs"]
pub mod foundry_provider;
#[path = "../../../../../../windows/src-tauri/src/asr/local/foundry_runtime.rs"]
pub mod foundry_runtime;
use openless_tauri_shared::asr_local::native_model_receipt;
pub use openless_tauri_shared::asr_local::sherpa;
#[path = "../../../../../../windows/src-tauri/src/asr/local/sherpa_engine.rs"]
pub(crate) mod sherpa_engine;
#[path = "../../../../../../windows/src-tauri/src/asr/local/sherpa_provider.rs"]
pub mod sherpa_provider;
#[path = "../../../../../../windows/src-tauri/src/asr/local/sherpa_runtime.rs"]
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

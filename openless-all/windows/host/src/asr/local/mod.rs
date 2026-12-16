use openless_desktop_host::asr_local::blocking_decode;
pub mod foundry;
pub mod foundry_native;
pub mod foundry_provider;
pub mod foundry_runtime;
use openless_desktop_host::asr_local::native_model_receipt;
pub use openless_desktop_host::asr_local::sherpa;
#[path = "../../../../../app/shared/local-asr/sherpa_engine/mod.rs"]
pub(crate) mod sherpa_engine;
pub mod sherpa_provider;
pub mod sherpa_runtime;
pub use openless_desktop_host::asr_local::test_run;

#[allow(unused_imports)]
pub use foundry_provider::FoundryLocalWhisperAsr;
#[allow(unused_imports)]
pub use foundry_runtime::FoundryLocalRuntime;
#[allow(unused_imports)]
pub use sherpa_provider::SherpaOnnxAsr;
#[allow(unused_imports)]
pub use sherpa_runtime::SherpaOnnxRuntime;

pub use openless_core::asr::{wav, RawTranscript};
#[path = "apple_speech.rs"]
pub mod apple_speech;
#[path = "../../../../../../macos/src-tauri/src/asr/local/mod.rs"]
pub mod local;

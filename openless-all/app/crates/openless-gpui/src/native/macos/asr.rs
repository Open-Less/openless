pub use openless_core::asr::{wav, RawTranscript};
#[path = "apple_speech.rs"]
pub mod apple_speech;
#[path = "../../../../../../macos/native/asr_local/mod.rs"]
pub mod local;

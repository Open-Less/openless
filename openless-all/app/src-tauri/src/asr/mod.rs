//! Streaming ASR providers (protocol frames in `frame.rs`, sessions in `volcengine.rs`).

#[cfg(target_os = "macos")]
pub mod apple_speech;

pub mod local;

pub use openless_core::asr::{bailian, pcm, volcengine, wav, whisper, RawTranscript};

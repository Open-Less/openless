//! Streaming ASR providers (protocol frames in `frame.rs`, sessions in `volcengine.rs`).

pub mod local;

pub use openless_core::asr::{bailian, pcm, volcengine, wav, whisper, RawTranscript};

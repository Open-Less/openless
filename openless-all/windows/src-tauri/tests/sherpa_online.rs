//! Production Sherpa queue, ownership and native recognizer tests.
pub(crate) mod recorder {
    #[allow(dead_code)]
    pub trait AudioConsumer: Send + Sync {
        fn consume_pcm_chunk(&self, pcm: &[u8]);
        fn finish_segment(&self) {}
    }
    pub fn voice_diagnostic(_: &str, _: &[&str], _: &str, _: &str, _: serde_json::Value) {}
}

pub mod pcm {
    pub use openless_core::asr::pcm::*;
}
pub(crate) mod persistence {
    use anyhow::{Context, Result};
    use std::path::PathBuf;

    #[allow(dead_code)]
    pub(crate) fn data_dir() -> Result<PathBuf> {
        let appdata = std::env::var("APPDATA").context("APPDATA not set")?;
        Ok(PathBuf::from(appdata).join("OpenLess"))
    }
}

#[allow(dead_code, unused_imports)]
#[path = "../src/polish.rs"]
pub(crate) mod polish;

#[allow(dead_code)]
#[path = "../src/asr/local/sherpa_engine/mod.rs"]
pub(crate) mod sherpa_engine;

pub use openless_tauri_shared::asr_local::blocking_decode;
pub use openless_tauri_shared::asr_local::sherpa;
#[path = "../src/asr/local/sherpa_provider.rs"]
pub mod sherpa_provider;
#[path = "../src/asr/local/sherpa_runtime.rs"]
pub mod sherpa_runtime;

pub(crate) mod asr {
    pub use crate::pcm;
    pub use openless_core::asr::RawTranscript;
    pub mod local {
        pub use openless_tauri_shared::asr_local::sherpa;
    }
}

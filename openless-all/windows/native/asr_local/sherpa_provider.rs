//! Windows sherpa-onnx provider aliases backed by `openless_core::asr::sherpa`.

#[allow(unused_imports)]
pub use openless_core::asr::sherpa::SherpaTokenHandler;

use super::sherpa_runtime::WindowsSherpaBackend;

pub type SherpaOnnxAsr = openless_core::asr::sherpa::SherpaOnnxAsr<WindowsSherpaBackend>;

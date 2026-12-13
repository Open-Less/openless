//! Network-off IME recognizer contract. Model artifacts and installation are
//! managed by the shared local ASR catalog and ModelStore.

use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::errors::BackendError;
use crate::local_asr_catalog::SHERPA_ZIPFORMER_ZH_14M_ID;
use crate::model_store::ModelStore;
use crate::{LocalAsrRuntime, LocalAsrTarget};

pub const DEFAULT_MODEL_ID: &str = SHERPA_ZIPFORMER_ZH_14M_ID;
pub const SAMPLE_RATE_HZ: u32 = 16_000;

pub fn default_target() -> LocalAsrTarget {
    LocalAsrTarget::parse(LocalAsrRuntime::SherpaOnnx, DEFAULT_MODEL_ID)
        .expect("built-in IME ASR target")
}

/// Optional staging location for Android/Harmony package installers. Publish the
/// unpacked directory here before starting the native host. Desktop does not seed.
pub fn bundled_source_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("bundled-models").join(DEFAULT_MODEL_ID)
}

/// A validated installation in the shared model root. The host must keep this
/// generation immutable and alive while constructing/using the recognizer.
#[derive(Debug)]
pub struct VerifiedPackage(PathBuf);

impl VerifiedPackage {
    /// Run on a preparation worker, not on the key/recording-start path.
    /// This only reads the shared installation; it never downloads weights.
    pub fn open(store: &ModelStore) -> Result<Self, BackendError> {
        store.verified_pinned_model_dir(&default_target()).map(Self)
    }

    pub fn directory(&self) -> &Path {
        &self.0
    }
}

/// Platform-owned sherpa-onnx adapter. Prepare/cache weights outside the IME
/// hot path. Missing engine/model is an error, not permission to use system or
/// cloud recognition. Each capture owns its own decoder state.
pub trait OfflineImeBackend {
    fn start(&self, package: &VerifiedPackage) -> Result<Box<dyn OfflineImeStream>, BackendError>;
}

/// Full-source snapshot, never a delta. Coverage uses the original capture's
/// sample clock (map any resampling/VAD first); PCM accepted by the decoder is
/// not evidence that its text covers those samples. With no alignment, emit
/// `ime_speech::Event::UnalignedHypothesis` and leave the audio gap explicit.
pub struct OfflineImeDraft {
    pub text: String,
    pub coverage: Option<Range<u64>>,
}

/// Feed signed 16-bit mono PCM in capture order at [`SAMPLE_RATE_HZ`].
/// Results are draft snapshots, not deltas or host-write commands. The caller
/// stamps them with the capture's scope/generation before passing them to Core.
/// Dropping the stream cancels it; `finish` drains it exactly once.
pub trait OfflineImeStream {
    fn accept_pcm(&mut self, samples: &[i16]) -> Result<Option<OfflineImeDraft>, BackendError>;
    fn finish(self: Box<Self>) -> Result<OfflineImeDraft, BackendError>;
}

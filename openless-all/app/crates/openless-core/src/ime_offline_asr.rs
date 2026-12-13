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
    /// Map `hotwords` to sherpa's per-stream hotwords and `hotwords_score` to
    /// its decoder config. Do not interpolate these strings into a shell/file.
    fn start(
        &self,
        package: &VerifiedPackage,
        config: &OfflineImeConfig,
    ) -> Result<Box<dyn OfflineImeStream>, BackendError>;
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

/// Capture-local, runtime-only context; no model artifacts are changed.
#[derive(Debug, Clone)]
pub struct OfflineImeConfig {
    hotwords: Vec<String>,
    preferred: std::collections::BTreeMap<String, String>,
}

impl OfflineImeConfig {
    pub const HOTWORDS_SCORE: f32 = 1.3;
    pub const MAX_HOTWORDS: usize = 100;

    pub fn from_lexicon(
        hub: &crate::ime_context_lexicon::LexiconHub,
        policy: crate::ime_transaction::PrivacyPolicy,
        learned: &crate::ime_context_lexicon::LearnedTerms,
        now: u64,
    ) -> Self {
        use crate::ime_context_lexicon::VoiceBudget;
        Self::from_hits(hub.export_voice_hotwords(
            policy,
            learned,
            now,
            VoiceBudget {
                max_words: 100,
                max_bytes: 8192,
            },
        ))
    }

    pub(crate) fn from_hits(hits: Vec<crate::ime_context_lexicon::LexiconHit>) -> Self {
        use crate::ime_context_lexicon::Source;
        let mut config = Self {
            hotwords: Vec::new(),
            preferred: [
                ("github", "GitHub"),
                ("python", "Python"),
                ("openless", "OpenLess"),
            ]
            .into_iter()
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
            .collect(),
        };
        let mut seen = std::collections::BTreeSet::new();
        for hit in hits {
            let text = hit.text.trim();
            // Reject sherpa line/score syntax, NUL and other control characters
            // rather than attempting ambiguous escaping in its text grammar.
            if text.is_empty()
                || text
                    .chars()
                    .any(|c| c.is_control() || matches!(c, ':' | '#' | '\\'))
            {
                continue;
            }
            if !seen.insert(text.to_lowercase()) {
                continue;
            }
            if config.hotwords.len() == Self::MAX_HOTWORDS {
                break;
            }
            if hit.source == Source::Dictionary
                && text.is_ascii()
                && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                config
                    .preferred
                    .insert(text.to_ascii_lowercase(), text.to_owned());
            }
            config.hotwords.push(text.to_owned());
        }
        config
    }

    pub fn hotwords(&self) -> &[String] {
        &self.hotwords
    }
    pub fn hotwords_score(&self) -> f32 {
        Self::HOTWORDS_SCORE
    }

    /// Only whole ASCII identifiers are replaced. Chinese and punctuation are
    /// copied verbatim; dictionary casing wins over the built-in technical table.
    pub fn normalize(&self, text: &str) -> String {
        let mut result = String::with_capacity(text.len());
        let mut start = 0;
        for (index, c) in text.char_indices() {
            if !(c.is_ascii_alphanumeric() || c == '_') {
                self.append_token(&text[start..index], &mut result);
                result.push(c);
                start = index + c.len_utf8();
            }
        }
        self.append_token(&text[start..], &mut result);
        result
    }

    fn append_token(&self, token: &str, output: &mut String) {
        output.push_str(
            self.preferred
                .get(&token.to_ascii_lowercase())
                .map_or(token, String::as_str),
        );
    }

    /// Start a capture with exactly this context snapshot and normalize every
    /// result before it can enter the speech transaction/commit pipeline.
    pub fn start(
        &self,
        backend: &impl OfflineImeBackend,
        package: &VerifiedPackage,
    ) -> Result<Box<dyn OfflineImeStream>, BackendError> {
        Ok(Box::new(NormalizedStream {
            inner: backend.start(package, self)?,
            config: self.clone(),
        }))
    }
}

struct NormalizedStream {
    inner: Box<dyn OfflineImeStream>,
    config: OfflineImeConfig,
}

impl OfflineImeStream for NormalizedStream {
    fn accept_pcm(&mut self, samples: &[i16]) -> Result<Option<OfflineImeDraft>, BackendError> {
        Ok(self.inner.accept_pcm(samples)?.map(|mut draft| {
            draft.text = self.config.normalize(&draft.text);
            draft
        }))
    }
    fn finish(self: Box<Self>) -> Result<OfflineImeDraft, BackendError> {
        let mut draft = self.inner.finish()?;
        draft.text = self.config.normalize(&draft.text);
        Ok(draft)
    }
}

#[cfg(test)]
mod bias_tests {
    use super::*;
    use crate::ime_context_lexicon::{LexiconHit, Source};
    fn hit(text: &str) -> LexiconHit {
        LexiconHit {
            text: text.into(),
            source: Source::Dictionary,
            sources: vec![Source::Dictionary],
            strength: 1,
        }
    }
    #[test]
    fn stream_normalizes_partial_and_final_without_changing_coverage() {
        struct Stream;
        impl OfflineImeStream for Stream {
            fn accept_pcm(&mut self, _: &[i16]) -> Result<Option<OfflineImeDraft>, BackendError> {
                Ok(Some(OfflineImeDraft {
                    text: "github".into(),
                    coverage: Some(0..160),
                }))
            }
            fn finish(self: Box<Self>) -> Result<OfflineImeDraft, BackendError> {
                Ok(OfflineImeDraft {
                    text: "python".into(),
                    coverage: None,
                })
            }
        }
        let mut stream = Box::new(NormalizedStream {
            inner: Box::new(Stream),
            config: OfflineImeConfig::from_hits(vec![]),
        });
        let partial = stream.accept_pcm(&[0; 160]).unwrap().unwrap();
        assert_eq!(partial.text, "GitHub");
        assert_eq!(partial.coverage, Some(0..160));
        let final_result = stream.finish().unwrap();
        assert_eq!(final_result.text, "Python");
        assert_eq!(final_result.coverage, None);
    }

    #[test]
    fn bounded_deduplicated_and_safe() {
        let mut hits = vec![
            hit(" GitHub "),
            hit("github"),
            hit("bad\nword"),
            hit("bad:9"),
            hit("bad#9"),
            hit("bad\0word"),
            hit("bad\\word"),
        ];
        hits.extend((0..150).map(|n| hit(&format!("term{n}"))));
        let config = OfflineImeConfig::from_hits(hits);
        assert_eq!(config.hotwords().len(), 100);
        assert_eq!(config.hotwords()[0], "GitHub");
        assert_eq!(config.hotwords()[99], "term98");
        assert_eq!(config.hotwords_score(), 1.3);
    }
    #[test]
    fn hub_snapshot_keeps_priority_expiry_and_privacy() {
        use crate::ime_context_lexicon::*;
        use crate::ime_transaction::{FieldKind, PrivacyPolicy};
        let now = 1_800_000_000;
        let mut hub = LexiconHub::default();
        hub.update_dictionary(
            vec![crate::types::DictionaryEntry {
                id: "1".into(),
                phrase: "Always".into(),
                note: None,
                enabled: true,
                hits: 0,
                created_at: String::new(),
            }],
            Default::default(),
        )
        .unwrap();
        let term = |text: &str| ContextTerm {
            text: text.into(),
            readings: vec![],
        };
        hub.update_contacts_context(vec![ContactContext {
            name: term("Contact"),
            nickname: None,
            note: None,
        }])
        .unwrap();
        hub.update_calendar_context(
            vec![
                CalendarContext {
                    starts_at_unix_secs: now,
                    title: term("Meeting"),
                    location: None,
                },
                CalendarContext {
                    starts_at_unix_secs: now - CALENDAR_WINDOW_SECS - 1,
                    title: term("Expired"),
                    location: None,
                },
            ],
            now,
        )
        .unwrap();
        let mut learned = LearnedTerms::default();
        learned.add("Learned", 99);
        let policy = PrivacyPolicy {
            field: FieldKind::Normal,
            allow_personalization: true,
        };
        let config = OfflineImeConfig::from_lexicon(&hub, policy, &learned, now);
        assert_eq!(
            config.hotwords(),
            &["Always", "Learned", "Contact", "Meeting"]
        );
        assert_eq!(config.normalize("always"), "Always");
        let private = PrivacyPolicy {
            field: FieldKind::Password,
            ..policy
        };
        assert!(OfflineImeConfig::from_lexicon(&hub, private, &learned, now)
            .hotwords()
            .is_empty());
    }

    #[test]
    fn dictionary_casing_and_chinese_boundaries() {
        let config = OfflineImeConfig::from_hits(vec![hit("Always"), hit("PYTHON")]);
        assert_eq!(
            config.normalize("请用github和python打开openless，always。"),
            "请用GitHub和PYTHON打开OpenLess，Always。"
        );
        assert_eq!(
            config.normalize("githubish python3 my_github 正常中文"),
            "githubish python3 my_github 正常中文"
        );
    }
}

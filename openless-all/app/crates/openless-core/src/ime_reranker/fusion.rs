//! Opt-in, on-device candidate fusion. Only the model's eight little-endian floats
//! are written to disk; candidate text, context and undo history are never serialized.
use std::{
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use super::*;
use crate::ime_learning::{EntryKey, EventId};
use crate::ime_transaction::{self as tx, FusionFeedback, PressLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppScene {
    Chat,
    Code,
    Search,
    Email,
    Url,
    Password,
}

#[derive(Clone, Copy)]
pub struct AppContext<'a> {
    /// Optional host metadata. Scene classification is the host's responsibility;
    /// package IDs are not hashed, looked up or retained by the model.
    pub package: Option<&'a str>,
    pub scene: AppScene,
}

#[derive(Clone, Copy)]
pub struct CursorContext<'a> {
    pub before: &'a str,
    pub after: &'a str,
}

#[derive(Clone, Copy, Default)]
pub struct LiveContext<'a> {
    /// Per-candidate confidence derived from touch coordinates and keyboard geometry.
    /// Values outside [0, 1] are clamped; non-finite values are ignored.
    pub tap_proximity: Option<&'a [(CandidateId, f32)]>,
    pub app_context: Option<AppContext<'a>>,
    pub cursor_context: Option<CursorContext<'a>>,
}

pub const DIMENSIONS: usize = 8;
pub type Vector = [f32; DIMENSIONS];

/// Stable on-disk order: native prior, decayed bigram, lexicon/contact, rejection,
/// tap, scene, left cursor boundary, right cursor boundary. Positive bounds prevent
/// sign flips, including turning an explicit rejection into a reward.
pub const DEFAULT_WEIGHTS: Vector = [1., 0.6, 0.45, 1., 0.75, 0.35, 0.3, 0.3];
pub const MIN_WEIGHTS: Vector = [0.25, 0., 0., 0.5, 0., 0., 0., 0.];
pub const MAX_WEIGHTS: Vector = [2., 1.5, 1.5, 2., 1.5, 1., 1., 1.];
const LR: f32 = 0.01;

fn bounded(i: usize, value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(MIN_WEIGHTS[i], MAX_WEIGHTS[i])
    } else {
        DEFAULT_WEIGHTS[i]
    }
}

fn step(weights: Vector, delta: Vector) -> Vector {
    std::array::from_fn(|i| bounded(i, weights[i] + delta[i]))
}

pub(crate) struct Model {
    path: PathBuf,
    baseline: Vector,
    weights: Vector,
    // At most one entry per bounded local learning record. Kept in memory only:
    // after restart, old editor writes no longer have an undo receipt.
    steps: Vec<(EventId, Vector)>,
}

impl Model {
    /// One writer per device-private path. Do not put this file under a sync root.
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        let mut bytes = [0; DIMENSIONS * 4];
        let weights = match crate::fs_ops::open_file(path) {
            Ok(mut file) => {
                file.read_exact(&mut bytes)?;
                if file.read(&mut [0])? != 0 {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                std::array::from_fn(|i| {
                    bounded(
                        i,
                        f32::from_le_bytes(bytes[i * 4..][..4].try_into().unwrap()),
                    )
                })
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => DEFAULT_WEIGHTS,
            Err(e) => return Err(e),
        };
        Ok(Self {
            path: path.to_owned(),
            baseline: weights,
            weights,
            steps: Vec::new(),
        })
    }

    pub(crate) fn weights(&self) -> Vector {
        self.weights
    }

    pub(crate) fn learn(&mut self, id: EventId, difference: Vector) -> io::Result<()> {
        // Gradient of log(1 + exp(-w·(chosen - displayed_top))).
        let scale = LR / (1. + dot(self.weights, difference).exp());
        let delta = difference.map(|x| x * scale);
        let next = step(self.weights, delta);
        if next != self.weights {
            self.save(next)?;
            self.steps.push((id, delta));
            self.weights = next;
        }
        Ok(())
    }

    pub(crate) fn undo(&mut self, id: EventId) -> io::Result<()> {
        self.retain(|event| event != id)
    }

    pub(crate) fn retain(&mut self, keep: impl Fn(EventId) -> bool) -> io::Result<()> {
        if self.steps.iter().all(|(id, _)| keep(*id)) {
            return Ok(());
        }
        let next = self
            .steps
            .iter()
            .filter(|(id, _)| keep(*id))
            .fold(self.baseline, |weights, (_, delta)| step(weights, *delta));
        self.save(next)?;
        self.steps.retain(|(id, _)| keep(*id));
        self.weights = next;
        Ok(())
    }

    pub(crate) fn reset(&mut self) -> io::Result<()> {
        match crate::fs_ops::remove_file(&self.path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        self.baseline = DEFAULT_WEIGHTS;
        self.weights = DEFAULT_WEIGHTS;
        self.steps.clear();
        Ok(())
    }

    fn save(&self, weights: Vector) -> io::Result<()> {
        self.save_with_directory_sync(weights, crate::fs_ops::sync_directory)
    }

    fn save_with_directory_sync(
        &self,
        weights: Vector,
        sync_directory: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut bytes = [0; DIMENSIONS * 4];
        for (chunk, weight) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(weights) {
            *chunk = weight.to_le_bytes();
        }
        let temporary = self
            .path
            .with_file_name(format!(".fusion-{}.tmp", uuid::Uuid::new_v4()));
        let mut file = crate::fs_ops::create_private_file(&temporary)?;
        let result = file.write_all(&bytes).and_then(|()| file.sync_all());
        drop(file);
        if let Err(error) = result {
            let _ = crate::fs_ops::remove_file(&temporary);
            return Err(error);
        }
        match crate::fs_ops::rename(&temporary, &self.path) {
            Ok(()) => {
                let parent = self.path.parent().expect("model path must have a parent");
                sync_directory(if parent.as_os_str().is_empty() {
                    Path::new(".")
                } else {
                    parent
                })
            }
            Err(error) => {
                let _ = crate::fs_ops::remove_file(&temporary);
                Err(error)
            }
        }
    }
}

fn dot(weights: Vector, row: Vector) -> f32 {
    weights.into_iter().zip(row).map(|(w, x)| w * x).sum()
}

/// Render/publish `output` in order, preserving the candidate IDs and the raw escape.
/// Use `press` for an explicit candidate tap, not for Space/Enter or auto-commit.
pub struct FusedRanking {
    pub output: RerankOutput,
    scope: Scope,
    sensitive: bool,
    // ID/text and order are checked against the actual pointer-down snapshot.
    // Keep the training IDs/order private even if callers customize the output.
    rows: Vec<(CandidateId, [u8; 32], Vector)>,
}

impl FusedRanking {
    pub fn press(
        &self,
        ime: &ImeTransaction,
        revision: u64,
        id: CandidateId,
    ) -> Result<PressLock, tx::Error> {
        let mut lock = ime.press(revision, id)?;
        let Some(snapshot) = ime.snapshot().filter(|s| s.scope() == self.scope) else {
            return Ok(lock);
        };
        if self.sensitive {
            lock.set_fusion_feedback(FusionFeedback::SuppressLearning);
            return Ok(lock);
        }
        let mut rows = self.rows.iter().filter(|(id, _, _)| id.0 != 0);
        let Some((top, top_text, baseline)) = rows.next() else {
            return Ok(lock);
        };
        let Some((_, chosen_text, chosen)) = rows.find(|(candidate, _, _)| *candidate == id) else {
            return Ok(lock);
        };
        let preferred = snapshot.preferred();
        if preferred.id() == *top
            && fingerprint(preferred.text()) == *top_text
            && snapshot
                .candidates()
                .iter()
                .any(|c| c.id() == id && fingerprint(c.text()) == *chosen_text)
        {
            lock.set_fusion_feedback(FusionFeedback::Pair(std::array::from_fn(|i| {
                chosen[i] - baseline[i]
            })));
        }
        Ok(lock)
    }
}

fn fingerprint(text: &str) -> [u8; 32] {
    Sha256::digest(text.as_bytes()).into()
}

impl LearningStore {
    /// Run the eight-dimensional ranker instead of the legacy weighted or Rank32 ranker.
    /// Use the current composition to bind feedback and enforce its editor privacy policy.
    pub fn rank_fused(
        &self,
        ime: &ImeTransaction,
        request: &RerankRequest<'_>,
        live: &LiveContext<'_>,
    ) -> Result<FusedRanking, Error> {
        validate(request)?;
        if request.input.is_empty() || request.input.chars().take(4097).count() > 4096 {
            return Err(Error::InputTooLong);
        }
        let snapshot = ime
            .snapshot()
            .filter(|s| s.raw().text() == request.input)
            .ok_or(Error::StaleScope)?;
        let scope = snapshot.scope();
        let signals = request.signals;
        let scene = live.app_context.as_ref().map(|app| app.scene);
        let contextual = ime.policy().permits(DataUse::Context)
            && signals.policy.permits(DataUse::Context)
            && scene != Some(AppScene::Password);
        let personal = contextual
            && ime.policy().permits(DataUse::Learning)
            && signals.policy.permits(DataUse::Learning)
            && !self.is_erased();
        let weights = if personal {
            self.fusion_weights()
        } else {
            DEFAULT_WEIGHTS
        };
        let editor_cursor = if contextual {
            ime.context()
                .map(|(before, after)| CursorContext { before, after })
        } else {
            None
        };
        let cursor = live
            .cursor_context
            .as_ref()
            .or(editor_cursor.as_ref())
            .filter(|_| contextual);
        let lm = cursor.and_then(|_| crate::ime_compact_lm::snapshot());
        let previous = if personal && !self.is_paused(Class::Association) {
            signals
                .context
                .or_else(|| cursor.map(|c| c.before))
                .filter(|text| text.chars().take(129).count() <= 128 && !text.trim().is_empty())
        } else {
            None
        };
        let now = crate::ime_learning::unix_seconds();
        let protected = crate::ime_mixed::protected_tokens(request.input);
        let mut ranked: Vec<_> = request
            .candidates
            .iter()
            .enumerate()
            .map(|(index, c)| {
                let raw = c.origin == Origin::Raw;
                let native = c.native.filter(|e| {
                    c.origin == Origin::Local
                        && e.rank < 32
                        && e.consume_start == 0
                        && e.consume_end == request.input.len()
                });
                let prior = native.map_or_else(
                    || match c.origin {
                        Origin::Local => 0.8 / (1. + index as f32 * 0.15),
                        Origin::Learned => 0.4,
                        Origin::Fuzzy | Origin::Initial | Origin::Touch => 0.2,
                        Origin::Cloud | Origin::Raw => 0.1,
                    },
                    |e| 1. / (1. + e.rank as f32 * 0.15),
                );
                let bigram = if !raw {
                    previous
                        .and_then(|context| {
                            EntryKey::new(
                                Class::Association,
                                Some(context.to_owned()),
                                c.text.clone(),
                            )
                            .ok()
                        })
                        .map_or(0., |key| {
                            (self.decayed_frequency(&key, now) / 4.).min(1.) as f32
                        })
                } else {
                    0.
                };
                let lexicon = if contextual && !raw {
                    use crate::ime_context_lexicon::Source;
                    signals
                        .lexicon
                        .iter()
                        .filter(|hit| hit.text.eq_ignore_ascii_case(&c.text))
                        .filter_map(|hit| match hit.source {
                            Source::Dictionary => Some(1_f32),
                            Source::Contacts if personal => Some(0.85),
                            Source::Learned if personal => Some(0.7),
                            _ => None,
                        })
                        .fold(if c.lexicon_hit { 1. } else { 0. }, f32::max)
                } else {
                    0.
                };
                let rejected = personal
                    && !raw
                    && signals
                        .rejection
                        .is_some_and(|lookup| lookup.rejection_count(request.input, &c.text) > 0);
                let tap = if contextual {
                    live.tap_proximity
                        .unwrap_or_default()
                        .iter()
                        .take(32)
                        .find(|(id, _)| id.0 == c.id)
                        .map_or(0., |(_, value)| {
                            if value.is_finite() {
                                value.clamp(0., 1.)
                            } else {
                                0.
                            }
                        })
                } else {
                    0.
                };
                let scene_score = if contextual {
                    scene.map_or(0., |s| app_score(s, request.input, &c.text))
                } else {
                    0.
                };
                let (left, right) = cursor.map_or((0., 0.), |cursor| {
                    cursor_scores(cursor, &c.text, lm.as_deref())
                });
                let row = [
                    prior,
                    bigram,
                    lexicon,
                    if rejected { -1. } else { 0. },
                    tap,
                    scene_score,
                    left,
                    right,
                ];
                // The legacy explainability envelope uses integers. Values and weights
                // are milli-units; scores/contributions are micro-units.
                let features = [
                    Feature::FusionNative,
                    Feature::Frequency,
                    Feature::ContextLexicon,
                    Feature::Rejection,
                    Feature::TapProximity,
                    Feature::AppScene,
                    Feature::CursorBefore,
                    Feature::CursorAfter,
                ]
                .into_iter()
                .enumerate()
                .map(|(i, feature)| FeatureContribution {
                    feature,
                    value: (row[i] * 1000.).round() as i32,
                    weight: (weights[i] * 1000.).round() as i32,
                    contribution: (row[i] * weights[i] * 1_000_000.).round() as i64,
                })
                .collect::<Vec<_>>();
                let total = features.iter().map(|f| f.contribution).sum();
                let candidate = RankedCandidate {
                    id: c.id,
                    text: c.text.clone(),
                    origin: c.origin,
                    original_index: index,
                    score: total,
                    explanation: Explanation {
                        features,
                        total,
                        rejected,
                    },
                };
                (candidate, row)
            })
            .collect();
        ranked.sort_by(|(a, _), (b, _)| {
            let guard = |r: &RankedCandidate| {
                (
                    request.candidates[r.original_index].raw_fidelity,
                    crate::ime_mixed::preserves_tokens(&protected, &r.text),
                )
            };
            guard(b)
                .cmp(&guard(a))
                .then(b.score.cmp(&a.score))
                .then(a.original_index.cmp(&b.original_index))
        });
        let rows = if personal && self.fusion_active() {
            ranked
                .iter()
                .map(|(c, row)| (CandidateId(c.id), fingerprint(&c.text), *row))
                .collect()
        } else {
            Vec::new()
        };
        Ok(FusedRanking {
            scope,
            sensitive: scene == Some(AppScene::Password),
            rows,
            output: RerankOutput {
                ranked: ranked.into_iter().map(|(candidate, _)| candidate).collect(),
                external: ExternalStatus::NotConfigured,
                raw_preserved: true,
            },
        })
    }
}

fn app_score(scene: AppScene, input: &str, text: &str) -> f32 {
    let matches = match scene {
        AppScene::Chat => text.chars().any(|c| !c.is_ascii() && c.is_alphanumeric()),
        AppScene::Code => text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.$:()[]<>-".contains(&b)),
        AppScene::Search => text.eq_ignore_ascii_case(input),
        AppScene::Email => {
            text.is_ascii()
                && text
                    .split_once('@')
                    .is_some_and(|(local, domain)| !local.is_empty() && domain.contains('.'))
                && !text.contains(char::is_whitespace)
        }
        AppScene::Url => {
            text.is_ascii()
                && !text.contains(char::is_whitespace)
                && (text.contains("://") || text.contains('.'))
        }
        AppScene::Password => false,
    };
    if matches {
        1.
    } else {
        0.
    }
}

const WINDOW: usize = 8;
fn cursor_scores(
    cursor: &CursorContext<'_>,
    text: &str,
    lm: Option<&crate::ime_compact_lm::CompactLm>,
) -> (f32, f32) {
    let left_start = cursor
        .before
        .char_indices()
        .rev()
        .nth(WINDOW - 1)
        .map_or(0, |(i, _)| i);
    let right_end = cursor
        .after
        .char_indices()
        .nth(WINDOW)
        .map_or(cursor.after.len(), |(i, _)| i);
    let left = &cursor.before[left_start..];
    let right = &cursor.after[..right_end];
    let candidate_start = text
        .char_indices()
        .rev()
        .nth(WINDOW - 1)
        .map_or(0, |(i, _)| i);
    let candidate_end = text
        .char_indices()
        .nth(WINDOW)
        .map_or(text.len(), |(i, _)| i);
    let score = |before: &str, after: &str| {
        if before.is_empty() || after.is_empty() {
            return 0.;
        }
        // Avoid duplicating separators when inserting into the middle of a sentence,
        // even when an optional local LM has not been installed.
        if before.chars().next_back().is_some_and(|c| {
            (c.is_ascii_punctuation() || "。，、？！；：".contains(c)) && after.starts_with(c)
        }) {
            return -1.;
        }
        lm.map_or(0., |lm| {
            let (_, gain, _) = lm.features(before, after);
            let (_, neutral, _) = lm.features("", after);
            ((gain - neutral) / 8.).clamp(-0.5, 0.5)
        })
    };
    (
        score(left, &text[..candidate_end]),
        score(&text[candidate_start..], right),
    )
}

#[cfg(test)]
mod tests;

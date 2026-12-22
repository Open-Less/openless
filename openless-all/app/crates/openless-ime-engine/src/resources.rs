//! resources
//! resource versions, generation management, hot reload / switch rollback and
//! missing-model degradation (plan §2, §3.1, §6, §14, Appendix A.2).
//!
//! The resource manager models the lifecycle of immutable resource snapshots
//! (dictionary `OLXD`, character/pinyin n-gram models, ranking model and
//! entity dictionary) without any `unsafe` code or external crates:
//!
//! * every committed switch produces a monotonically increasing
//!   [`ResourceGeneration`] that callers stamp into
//!   [`SessionId::resource_generation`]; stale results carrying an older
//!   generation are rejected upstream;
//! * hot reload is atomic: a batch is staged and committed as one generation
//!   switch, or it fails without touching the active generation;
//! * previous committed states are kept in a bounded history so a bad reload
//!   can be rolled back to the last good resource set (the rollback also gets
//!   a fresh monotonic generation so cached results are invalidated);
//! * missing models never crash the engine: [`ResourceManager::resolve`] and
//!   [`ResourceManager::load_or_degrade`] return a [`ResourceResolution`] with
//!   an explicit per-kind [`FallbackStrategy`] instead of panicking, and a
//!   failed reload keeps the previously active resource loaded.
//!
//! Resource payloads are reference-counted immutable buffers; dropping a
//! snapshot (history trimming, [`ResourceManager::clear_history`]) reclaims
//! the backing payload once no caller holds it.

use std::collections::BTreeMap;
use std::fmt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

use crate::protocol::SessionId;

/// Maximum number of previous committed generations kept for rollback.
pub const MAX_HISTORY_GENERATIONS: usize = 4;

/// Semantic version of a resource artifact.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResourceVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl ResourceVersion {
    /// Version `0.0.0`.
    pub const ZERO: Self = Self {
        major: 0,
        minor: 0,
        patch: 0,
    };

    /// Builds a version from explicit components.
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }
}

impl fmt::Display for ResourceVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Monotonic resource generation stamped into session ids.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResourceGeneration(u64);

impl ResourceGeneration {
    /// Initial generation before any resource has been committed.
    pub const INITIAL: Self = Self(0);

    /// Creates a generation from a raw value.
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Raw generation value.
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Next monotonic generation, or `None` on `u64::MAX`.
    pub fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

impl From<ResourceGeneration> for u64 {
    fn from(generation: ResourceGeneration) -> Self {
        generation.0
    }
}

impl fmt::Display for ResourceGeneration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Kind of loadable resource (Appendix A.1.2 / A.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ResourceKind {
    /// Public dictionary (`OLXD`).
    Lexicon,
    /// Character 6-gram language model (`OLLM`).
    CharNgram,
    /// Pinyin 4-gram path model.
    PinyinNgram,
    /// Ranking tree model (`OLRT`).
    RankingModel,
    /// Mixed-script entity dictionary.
    EntityDictionary,
}

impl ResourceKind {
    /// All kinds in canonical order.
    pub const ALL: [Self; 5] = [
        Self::Lexicon,
        Self::CharNgram,
        Self::PinyinNgram,
        Self::RankingModel,
        Self::EntityDictionary,
    ];

    /// Stable resource name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lexicon => "lexicon",
            Self::CharNgram => "char_ngram",
            Self::PinyinNgram => "pinyin_ngram",
            Self::RankingModel => "ranking_model",
            Self::EntityDictionary => "entity_dictionary",
        }
    }

    /// `true` for model resources as opposed to the dictionary.
    pub const fn is_model(self) -> bool {
        matches!(
            self,
            Self::CharNgram | Self::PinyinNgram | Self::RankingModel
        )
    }

    /// Degradation strategy used when this resource is missing (plan §6:
    /// every model and lexicon can fall back so typing stays available).
    pub const fn fallback_strategy(self) -> FallbackStrategy {
        match self {
            Self::Lexicon => FallbackStrategy::EmptyLexicon,
            Self::CharNgram => FallbackStrategy::NoCharacterNgram,
            Self::PinyinNgram => FallbackStrategy::NoPinyinNgram,
            Self::RankingModel => FallbackStrategy::RuleOnlyRanking,
            Self::EntityDictionary => FallbackStrategy::NoEntityDictionary,
        }
    }
}

/// What the engine does when a resource is missing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FallbackStrategy {
    /// Public dictionary missing: use user words + raw pinyin only.
    EmptyLexicon,
    /// Character n-gram missing: skip language-model scoring.
    NoCharacterNgram,
    /// Pinyin n-gram missing: plain syllable segmentation.
    NoPinyinNgram,
    /// Ranking model missing: rule-only stage-1 ranking.
    RuleOnlyRanking,
    /// Entity dictionary missing: disable mixed-script entity recall.
    NoEntityDictionary,
}

impl FallbackStrategy {
    /// Stable fallback label.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyLexicon => "empty_lexicon",
            Self::NoCharacterNgram => "no_character_ngram",
            Self::NoPinyinNgram => "no_pinyin_ngram",
            Self::RuleOnlyRanking => "rule_only_ranking",
            Self::NoEntityDictionary => "no_entity_dictionary",
        }
    }
}

/// Advisory metadata for a missing resource.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MissingFallback {
    /// Missing resource kind.
    pub kind: ResourceKind,
    /// Strategy the engine must use instead.
    pub strategy: FallbackStrategy,
}

/// Errors from resource construction, switching and rollback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResourceError {
    /// Resource payload was empty.
    EmptyPayload,
    /// Stored checksum did not match the expected checksum.
    ChecksumMismatch { expected: u64, actual: u64 },
    /// A batch contained two resources of the same kind.
    DuplicateStagedKind(ResourceKind),
    /// Commit was requested without any staged resource.
    NoStagedResources,
    /// No previous generation is available for rollback.
    NoRollbackTarget,
    /// The monotonic generation counter is exhausted.
    GenerationExhausted,
    /// Loader returned a resource of a different kind than requested.
    KindMismatch {
        expected: ResourceKind,
        actual: ResourceKind,
    },
    /// Loader panicked; treated as a load failure instead of crashing.
    LoaderPanicked,
}

impl fmt::Display for ResourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPayload => f.write_str("resource payload is empty"),
            Self::ChecksumMismatch { expected, actual } => {
                write!(
                    f,
                    "resource checksum mismatch: expected {expected}, got {actual}"
                )
            }
            Self::DuplicateStagedKind(kind) => {
                write!(f, "duplicate staged resource kind: {}", kind.as_str())
            }
            Self::NoStagedResources => f.write_str("no staged resources to commit"),
            Self::NoRollbackTarget => f.write_str("no previous resource generation to roll back"),
            Self::GenerationExhausted => f.write_str("resource generation counter exhausted"),
            Self::KindMismatch { expected, actual } => write!(
                f,
                "loader returned {} for requested {}",
                actual.as_str(),
                expected.as_str()
            ),
            Self::LoaderPanicked => f.write_str("resource loader panicked"),
        }
    }
}

impl std::error::Error for ResourceError {}

/// FNV-1a 64-bit checksum used to validate resource payloads without any
/// external hashing dependency.
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = OFFSET_BASIS;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

/// Public metadata header of a resource artifact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ResourceHeader {
    pub kind: ResourceKind,
    pub version: ResourceVersion,
    pub byte_len: u64,
    pub checksum: u64,
}

/// Immutable resource payload with kind, version and checksum.
#[derive(Clone)]
pub struct Resource {
    kind: ResourceKind,
    version: ResourceVersion,
    payload: Arc<[u8]>,
    checksum: u64,
}

impl Resource {
    /// Creates a validated resource; rejects empty payloads.
    pub fn new(
        kind: ResourceKind,
        version: ResourceVersion,
        payload: impl AsRef<[u8]>,
    ) -> Result<Self, ResourceError> {
        let bytes = payload.as_ref();
        if bytes.is_empty() {
            return Err(ResourceError::EmptyPayload);
        }
        let payload: Arc<[u8]> = Arc::from(bytes.to_vec());
        let checksum = fnv1a64(&payload);
        Ok(Self {
            kind,
            version,
            payload,
            checksum,
        })
    }

    /// Creates a resource and verifies the payload against `expected`.
    pub fn with_expected_checksum(
        kind: ResourceKind,
        version: ResourceVersion,
        payload: impl AsRef<[u8]>,
        expected: u64,
    ) -> Result<Self, ResourceError> {
        let resource = Self::new(kind, version, payload)?;
        if resource.checksum != expected {
            return Err(ResourceError::ChecksumMismatch {
                expected,
                actual: resource.checksum,
            });
        }
        Ok(resource)
    }

    /// Resource kind.
    pub const fn kind(&self) -> ResourceKind {
        self.kind
    }

    /// Resource version.
    pub const fn version(&self) -> ResourceVersion {
        self.version
    }

    /// Resource header metadata.
    pub fn header(&self) -> ResourceHeader {
        ResourceHeader {
            kind: self.kind,
            version: self.version,
            byte_len: self.payload.len() as u64,
            checksum: self.checksum,
        }
    }

    /// Read-only payload bytes.
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// Payload length in bytes.
    pub fn byte_len(&self) -> usize {
        self.payload.len()
    }

    /// Stored payload checksum.
    pub const fn checksum(&self) -> u64 {
        self.checksum
    }

    /// Recomputes the payload checksum and verifies it matches.
    pub fn verify(&self) -> Result<(), ResourceError> {
        let actual = fnv1a64(&self.payload);
        if actual == self.checksum {
            Ok(())
        } else {
            Err(ResourceError::ChecksumMismatch {
                expected: self.checksum,
                actual,
            })
        }
    }
}

impl fmt::Debug for Resource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Resource")
            .field("kind", &self.kind)
            .field("version", &self.version)
            .field("byte_len", &self.payload.len())
            .field("checksum", &self.checksum)
            .finish()
    }
}

/// Outcome of resolving a resource kind, including degraded fallback.
#[derive(Clone, Debug)]
pub enum ResourceResolution {
    /// Resource is loaded and active.
    Loaded(Arc<Resource>),
    /// Resource is missing; the engine must use the fallback strategy.
    Degraded(MissingFallback),
}

impl ResourceResolution {
    /// `true` when a resource is loaded.
    pub fn is_loaded(&self) -> bool {
        matches!(self, Self::Loaded(_))
    }

    /// `true` when the resolution is a degraded fallback.
    pub fn is_degraded(&self) -> bool {
        matches!(self, Self::Degraded(_))
    }

    /// Borrow the loaded resource, if any.
    pub fn resource(&self) -> Option<&Resource> {
        match self {
            Self::Loaded(resource) => Some(resource.as_ref()),
            Self::Degraded(_) => None,
        }
    }

    /// Clone the loaded resource handle, if any.
    pub fn loaded_arc(&self) -> Option<Arc<Resource>> {
        match self {
            Self::Loaded(resource) => Some(Arc::clone(resource)),
            Self::Degraded(_) => None,
        }
    }

    /// Missing-resource fallback metadata, if degraded.
    pub fn fallback(&self) -> Option<MissingFallback> {
        match self {
            Self::Degraded(fallback) => Some(fallback.clone()),
            Self::Loaded(_) => None,
        }
    }
}

/// Versioned resource registry with atomic hot reload and rollback.
#[derive(Clone, Debug, Default)]
pub struct ResourceManager {
    generation: ResourceGeneration,
    active: BTreeMap<ResourceKind, Arc<Resource>>,
    staged: BTreeMap<ResourceKind, Arc<Resource>>,
    history: Vec<BTreeMap<ResourceKind, Arc<Resource>>>,
    last_error: Option<ResourceError>,
}

impl ResourceManager {
    /// Creates an empty manager at [`ResourceGeneration::INITIAL`].
    ///
    /// Every kind resolves to its degraded fallback until installed.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a manager from an initial resource batch.
    pub fn from_resources<I>(resources: I) -> Result<Self, ResourceError>
    where
        I: IntoIterator<Item = Resource>,
    {
        let mut manager = Self::new();
        manager.hot_reload(resources)?;
        Ok(manager)
    }

    /// Current active resource generation.
    pub const fn generation(&self) -> ResourceGeneration {
        self.generation
    }

    /// Stamps the current resource generation into `session`.
    pub fn session_id(&self, mut session: SessionId) -> SessionId {
        session.resource_generation = self.generation.get();
        session
    }

    /// Active resource handle for `kind`, if loaded.
    pub fn active(&self, kind: ResourceKind) -> Option<Arc<Resource>> {
        self.active.get(&kind).cloned()
    }

    /// Active version for `kind`, if loaded.
    pub fn active_version(&self, kind: ResourceKind) -> Option<ResourceVersion> {
        self.active.get(&kind).map(|resource| resource.version())
    }

    /// `true` when `kind` is currently loaded.
    pub fn has_active(&self, kind: ResourceKind) -> bool {
        self.active.contains_key(&kind)
    }

    /// Active kinds in canonical order.
    pub fn active_kinds(&self) -> Vec<ResourceKind> {
        self.active.keys().copied().collect()
    }

    /// Number of resources waiting in the staging area.
    pub fn staged_count(&self) -> usize {
        self.staged.len()
    }

    /// `true` when a staged batch has not been committed yet.
    pub fn has_staged(&self) -> bool {
        !self.staged.is_empty()
    }

    /// Number of previous generations retained for rollback.
    pub fn history_len(&self) -> usize {
        self.history.len()
    }

    /// Last error recorded by a failed switch/load (cleared on success).
    pub fn last_error(&self) -> Option<&ResourceError> {
        self.last_error.as_ref()
    }

    /// Stages one resource for the next atomic switch.
    ///
    /// A previously staged resource of the same kind is replaced.
    pub fn stage(&mut self, resource: Resource) -> Result<(), ResourceError> {
        resource.verify()?;
        let kind = resource.kind();
        self.staged.insert(kind, Arc::new(resource));
        Ok(())
    }

    /// Stages a batch atomically: duplicate kinds within the batch fail
    /// without changing the existing staging area.
    pub fn stage_many<I>(&mut self, resources: I) -> Result<usize, ResourceError>
    where
        I: IntoIterator<Item = Resource>,
    {
        let mut batch: BTreeMap<ResourceKind, Arc<Resource>> = BTreeMap::new();
        for resource in resources {
            resource.verify()?;
            let kind = resource.kind();
            if batch.insert(kind, Arc::new(resource)).is_some() {
                return Err(ResourceError::DuplicateStagedKind(kind));
            }
        }
        let count = batch.len();
        self.staged.extend(batch);
        Ok(count)
    }

    /// Discards all staged resources and returns how many were dropped.
    pub fn discard_staged(&mut self) -> usize {
        let count = self.staged.len();
        self.staged.clear();
        count
    }

    /// Commits the staged batch as one new generation.
    ///
    /// The previous active set is pushed into rollback history first.
    pub fn commit_staged(&mut self) -> Result<ResourceGeneration, ResourceError> {
        if self.staged.is_empty() {
            return self.fail(ResourceError::NoStagedResources);
        }
        let Some(next) = self.generation.next() else {
            return self.fail(ResourceError::GenerationExhausted);
        };
        let batch = std::mem::take(&mut self.staged);
        self.record_snapshot();
        for (kind, resource) in batch {
            self.active.insert(kind, resource);
        }
        self.generation = next;
        self.last_error = None;
        Ok(next)
    }

    /// Atomically hot-reloads a resource batch in a single generation switch.
    ///
    /// The batch is applied all-or-nothing: duplicate kinds, an empty batch or
    /// an exhausted generation leave the active set and generation untouched.
    /// Pending staged resources are not modified.
    pub fn hot_reload<I>(&mut self, resources: I) -> Result<ResourceGeneration, ResourceError>
    where
        I: IntoIterator<Item = Resource>,
    {
        let mut batch: BTreeMap<ResourceKind, Arc<Resource>> = BTreeMap::new();
        for resource in resources {
            resource.verify()?;
            let kind = resource.kind();
            if batch.insert(kind, Arc::new(resource)).is_some() {
                return self.fail(ResourceError::DuplicateStagedKind(kind));
            }
        }
        if batch.is_empty() {
            return self.fail(ResourceError::NoStagedResources);
        }
        let Some(next) = self.generation.next() else {
            return self.fail(ResourceError::GenerationExhausted);
        };
        self.record_snapshot();
        for (kind, resource) in batch {
            self.active.insert(kind, resource);
        }
        self.generation = next;
        self.last_error = None;
        Ok(next)
    }

    /// Rolls back to the previous committed resource set.
    ///
    /// The rollback itself produces a fresh monotonic generation so results
    /// cached under the bad generation are invalidated. Pending staged
    /// resources are discarded.
    pub fn rollback(&mut self) -> Result<ResourceGeneration, ResourceError> {
        if self.history.is_empty() {
            return self.fail(ResourceError::NoRollbackTarget);
        }
        let Some(next) = self.generation.next() else {
            return self.fail(ResourceError::GenerationExhausted);
        };
        let Some(snapshot) = self.history.pop() else {
            return self.fail(ResourceError::NoRollbackTarget);
        };
        self.active = snapshot;
        self.staged.clear();
        self.generation = next;
        self.last_error = None;
        Ok(next)
    }

    /// Clears rollback history and returns the number of snapshots dropped.
    pub fn clear_history(&mut self) -> usize {
        let count = self.history.len();
        self.history.clear();
        count
    }

    /// Resolves one resource kind, returning a non-panicking fallback when
    /// the resource is missing.
    pub fn resolve(&self, kind: ResourceKind) -> ResourceResolution {
        match self.active.get(&kind) {
            Some(resource) => ResourceResolution::Loaded(Arc::clone(resource)),
            None => ResourceResolution::Degraded(MissingFallback {
                kind,
                strategy: kind.fallback_strategy(),
            }),
        }
    }

    /// All currently missing resources with their fallback strategies,
    /// in canonical [`ResourceKind::ALL`] order.
    pub fn degradation_report(&self) -> Vec<MissingFallback> {
        ResourceKind::ALL
            .iter()
            .filter(|&&kind| !self.active.contains_key(&kind))
            .map(|&kind| MissingFallback {
                kind,
                strategy: kind.fallback_strategy(),
            })
            .collect()
    }

    /// Missing model kinds (dictionary excluded) in canonical order.
    pub fn missing_models(&self) -> Vec<ResourceKind> {
        ResourceKind::ALL
            .iter()
            .copied()
            .filter(|kind| kind.is_model() && !self.active.contains_key(kind))
            .collect()
    }

    /// Attempts to load one resource via `loader` and switch to it.
    ///
    /// This method never returns an error and never panics:
    /// * a loader error or panic records [`last_error`](Self::last_error) and
    ///   returns the current resolution (the old resource stays active if one
    ///   exists, otherwise a degraded fallback);
    /// * a kind mismatch is treated as a failed reload;
    /// * a successful load commits a new generation.
    pub fn load_or_degrade<F>(&mut self, kind: ResourceKind, loader: F) -> ResourceResolution
    where
        F: FnOnce() -> Result<Resource, ResourceError>,
    {
        let loaded = catch_unwind(AssertUnwindSafe(loader))
            .unwrap_or_else(|_| Err(ResourceError::LoaderPanicked));
        match loaded {
            Ok(resource) => {
                let actual = resource.kind();
                if actual != kind {
                    self.last_error = Some(ResourceError::KindMismatch {
                        expected: kind,
                        actual,
                    });
                    return self.resolve(kind);
                }
                if self.hot_reload([resource]).is_err() {
                    return self.resolve(kind);
                }
                self.resolve(kind)
            }
            Err(error) => {
                self.last_error = Some(error);
                self.resolve(kind)
            }
        }
    }

    fn record_snapshot(&mut self) {
        if self.history.len() >= MAX_HISTORY_GENERATIONS {
            let excess = self.history.len() + 1 - MAX_HISTORY_GENERATIONS;
            self.history.drain(..excess);
        }
        self.history.push(self.active.clone());
    }

    fn fail<T>(&mut self, error: ResourceError) -> Result<T, ResourceError> {
        self.last_error = Some(error.clone());
        Err(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(major: u32, minor: u32, patch: u32) -> ResourceVersion {
        ResourceVersion::new(major, minor, patch)
    }

    fn resource(kind: ResourceKind, tag: &str, major: u32) -> Resource {
        Resource::new(kind, version(major, 0, 0), tag.as_bytes()).unwrap()
    }

    #[test]
    fn version_and_generation_basics() {
        assert_eq!(version(2, 1, 0).to_string(), "2.1.0");
        assert!(version(1, 9, 0) < version(2, 0, 0));
        assert_eq!(ResourceGeneration::INITIAL.get(), 0);
        assert_eq!(
            ResourceGeneration::new(7).next(),
            Some(ResourceGeneration::new(8))
        );
        assert_eq!(ResourceGeneration::new(u64::MAX).next(), None);
        assert_eq!(u64::from(ResourceGeneration::new(42)), 42);
    }

    #[test]
    fn resource_validates_payload_and_checksum() {
        assert!(matches!(
            Resource::new(ResourceKind::Lexicon, version(1, 0, 0), b""),
            Err(ResourceError::EmptyPayload)
        ));
        let created = Resource::new(ResourceKind::Lexicon, version(1, 0, 0), b"payload").unwrap();
        let expected = fnv1a64(b"payload");
        assert_eq!(created.checksum(), expected);
        assert_eq!(created.byte_len(), 7);
        assert_eq!(created.payload(), b"payload");
        assert_eq!(created.header().byte_len, 7);
        assert!(created.verify().is_ok());

        let verified = Resource::with_expected_checksum(
            ResourceKind::Lexicon,
            version(1, 0, 0),
            b"payload",
            expected,
        )
        .unwrap();
        assert_eq!(verified.checksum(), expected);

        let mismatch = Resource::with_expected_checksum(
            ResourceKind::Lexicon,
            version(1, 0, 0),
            b"payload",
            expected ^ 1,
        )
        .unwrap_err();
        assert_eq!(
            mismatch,
            ResourceError::ChecksumMismatch {
                expected: expected ^ 1,
                actual: expected,
            }
        );
    }

    #[test]
    fn debug_output_redacts_payload() {
        let resource = resource(ResourceKind::CharNgram, "secret-model-bytes", 1);
        let debug = format!("{resource:?}");
        assert!(!debug.contains("secret"));
        assert!(debug.contains("byte_len"));
        assert!(debug.contains("checksum"));
    }

    #[test]
    fn hot_reload_bumps_generation_and_stamps_session_id() {
        let mut manager = ResourceManager::new();
        assert_eq!(manager.generation(), ResourceGeneration::INITIAL);
        assert!(manager.active_kinds().is_empty());

        let generation = manager
            .hot_reload([resource(ResourceKind::Lexicon, "lex-1", 1)])
            .unwrap();
        assert_eq!(generation, ResourceGeneration::new(1));
        assert_eq!(manager.generation(), generation);
        assert_eq!(
            manager.active_version(ResourceKind::Lexicon),
            Some(version(1, 0, 0))
        );
        assert!(manager.has_active(ResourceKind::Lexicon));
        assert_eq!(manager.active_kinds(), vec![ResourceKind::Lexicon]);

        let session = SessionId::new(1, 2, 3, 4, 0);
        let stamped = manager.session_id(session);
        assert_eq!(stamped.resource_generation, 1);
        assert_eq!(stamped.editor_epoch, 1);
        assert_eq!(stamped.composition_id, 2);
        assert_eq!(stamped.input_revision, 3);
        assert_eq!(stamped.layout_generation, 4);
    }

    #[test]
    fn stage_commit_switches_multiple_resources_atomically() {
        let mut manager = ResourceManager::new();
        manager
            .stage(resource(ResourceKind::Lexicon, "lex-1", 1))
            .unwrap();
        manager
            .stage(resource(ResourceKind::CharNgram, "char-1", 1))
            .unwrap();
        assert_eq!(manager.staged_count(), 2);
        assert!(manager.has_staged());

        let generation = manager.commit_staged().unwrap();
        assert_eq!(generation, ResourceGeneration::new(1));
        assert_eq!(manager.generation(), generation);
        assert_eq!(manager.staged_count(), 0);
        assert!(!manager.has_staged());
        assert_eq!(
            manager.active_version(ResourceKind::Lexicon),
            Some(version(1, 0, 0))
        );
        assert_eq!(
            manager.active_version(ResourceKind::CharNgram),
            Some(version(1, 0, 0))
        );

        assert_eq!(
            manager.commit_staged().unwrap_err(),
            ResourceError::NoStagedResources
        );
        manager
            .stage(resource(ResourceKind::RankingModel, "rank-1", 1))
            .unwrap();
        assert_eq!(manager.discard_staged(), 1);
        assert_eq!(
            manager.commit_staged().unwrap_err(),
            ResourceError::NoStagedResources
        );
        assert!(!manager.has_active(ResourceKind::RankingModel));
    }

    #[test]
    fn hot_reload_rejects_bad_batches_without_mutating_state() {
        let mut manager = ResourceManager::new();
        let first = manager
            .hot_reload([resource(ResourceKind::Lexicon, "lex-1", 1)])
            .unwrap();

        let duplicate = manager
            .hot_reload([
                resource(ResourceKind::Lexicon, "lex-2", 2),
                resource(ResourceKind::Lexicon, "lex-3", 3),
            ])
            .unwrap_err();
        assert_eq!(
            duplicate,
            ResourceError::DuplicateStagedKind(ResourceKind::Lexicon)
        );
        assert_eq!(manager.generation(), first);
        assert_eq!(
            manager.active_version(ResourceKind::Lexicon),
            Some(version(1, 0, 0))
        );

        let empty = manager.hot_reload(Vec::new()).unwrap_err();
        assert_eq!(empty, ResourceError::NoStagedResources);
        assert_eq!(manager.generation(), first);
        assert_eq!(
            manager.last_error(),
            Some(&ResourceError::NoStagedResources)
        );
    }

    #[test]
    fn stage_many_is_atomic_on_duplicate_kind() {
        let mut manager = ResourceManager::new();
        manager
            .stage(resource(ResourceKind::EntityDictionary, "entity-1", 1))
            .unwrap();
        let error = manager
            .stage_many([
                resource(ResourceKind::Lexicon, "lex-1", 1),
                resource(ResourceKind::Lexicon, "lex-2", 2),
            ])
            .unwrap_err();
        assert_eq!(
            error,
            ResourceError::DuplicateStagedKind(ResourceKind::Lexicon)
        );
        assert_eq!(manager.staged_count(), 1);
        assert_eq!(manager.active_version(ResourceKind::EntityDictionary), None);
    }

    #[test]
    fn rollback_restores_previous_generation_with_monotonic_counter() {
        let mut manager = ResourceManager::new();
        let gen1 = manager
            .hot_reload([resource(ResourceKind::Lexicon, "lex-1", 1)])
            .unwrap();
        let gen2 = manager
            .hot_reload([
                resource(ResourceKind::Lexicon, "lex-2", 2),
                resource(ResourceKind::CharNgram, "char-2", 2),
            ])
            .unwrap();
        assert_eq!(gen1, ResourceGeneration::new(1));
        assert_eq!(gen2, ResourceGeneration::new(2));

        let rolled = manager.rollback().unwrap();
        assert_eq!(rolled, ResourceGeneration::new(3));
        assert_eq!(manager.generation(), rolled);
        assert_eq!(
            manager.active_version(ResourceKind::Lexicon),
            Some(version(1, 0, 0))
        );
        assert!(!manager.has_active(ResourceKind::CharNgram));
    }

    #[test]
    fn rollback_with_empty_history_errors_without_change() {
        let mut manager = ResourceManager::new();
        let generation = manager
            .hot_reload([resource(ResourceKind::Lexicon, "lex-1", 1)])
            .unwrap();
        manager.clear_history();
        assert_eq!(
            manager.rollback().unwrap_err(),
            ResourceError::NoRollbackTarget
        );
        assert_eq!(manager.generation(), generation);
        assert_eq!(
            manager.active_version(ResourceKind::Lexicon),
            Some(version(1, 0, 0))
        );
    }

    #[test]
    fn rollback_stack_walks_back_multiple_generations_and_clears_staged() {
        let mut manager = ResourceManager::new();
        manager
            .hot_reload([resource(ResourceKind::Lexicon, "lex-1", 1)])
            .unwrap();
        manager
            .hot_reload([resource(ResourceKind::Lexicon, "lex-2", 2)])
            .unwrap();
        manager
            .hot_reload([resource(ResourceKind::Lexicon, "lex-3", 3)])
            .unwrap();
        assert_eq!(
            manager.active_version(ResourceKind::Lexicon),
            Some(version(3, 0, 0))
        );

        manager
            .stage(resource(ResourceKind::CharNgram, "char-staged", 1))
            .unwrap();
        assert_eq!(manager.rollback().unwrap(), ResourceGeneration::new(4));
        assert_eq!(
            manager.active_version(ResourceKind::Lexicon),
            Some(version(2, 0, 0))
        );
        assert_eq!(manager.staged_count(), 0);

        assert_eq!(manager.rollback().unwrap(), ResourceGeneration::new(5));
        assert_eq!(
            manager.active_version(ResourceKind::Lexicon),
            Some(version(1, 0, 0))
        );

        // The oldest history entry is the pre-install empty resource set.
        assert_eq!(manager.rollback().unwrap(), ResourceGeneration::new(6));
        assert!(!manager.has_active(ResourceKind::Lexicon));
        assert_eq!(
            manager.rollback().unwrap_err(),
            ResourceError::NoRollbackTarget
        );
    }

    #[test]
    fn history_is_bounded_and_clear_history_reclaims_old_resources() {
        let mut manager = ResourceManager::new();
        for index in 0..(MAX_HISTORY_GENERATIONS + 2) {
            manager
                .hot_reload([resource(
                    ResourceKind::Lexicon,
                    &format!("lex-{index}"),
                    (index + 1) as u32,
                )])
                .unwrap();
        }
        assert_eq!(manager.history_len(), MAX_HISTORY_GENERATIONS);

        let current = manager.active(ResourceKind::Lexicon).unwrap();
        assert_eq!(
            manager.active_version(ResourceKind::Lexicon),
            Some(version((MAX_HISTORY_GENERATIONS + 2) as u32, 0, 0))
        );
        manager.clear_history();
        assert_eq!(manager.history_len(), 0);
        assert_eq!(manager.clear_history(), 0);

        // Reclaim test: replacing the active resource keeps the old handle
        // alive only through rollback history until it is cleared.
        let mut manager = ResourceManager::new();
        manager
            .hot_reload([resource(ResourceKind::Lexicon, "old", 1)])
            .unwrap();
        let old_handle = manager.active(ResourceKind::Lexicon).unwrap();
        assert_eq!(Arc::strong_count(&old_handle), 2);
        manager
            .hot_reload([resource(ResourceKind::Lexicon, "new", 2)])
            .unwrap();
        assert_eq!(Arc::strong_count(&old_handle), 2);
        assert_eq!(manager.clear_history(), 2);
        assert_eq!(Arc::strong_count(&old_handle), 1);
        assert_eq!(
            manager.active_version(ResourceKind::Lexicon),
            Some(version(2, 0, 0))
        );
        assert_eq!(Arc::strong_count(&old_handle), 1);
        drop(current);
    }

    #[test]
    fn missing_resources_degrade_with_strategy_instead_of_panicking() {
        let manager = ResourceManager::new();
        assert_eq!(manager.generation(), ResourceGeneration::INITIAL);
        assert_eq!(manager.degradation_report().len(), ResourceKind::ALL.len());
        assert_eq!(
            manager.missing_models(),
            vec![
                ResourceKind::CharNgram,
                ResourceKind::PinyinNgram,
                ResourceKind::RankingModel
            ]
        );

        let resolution = manager.resolve(ResourceKind::CharNgram);
        assert!(resolution.is_degraded());
        assert!(resolution.resource().is_none());
        assert_eq!(
            resolution.fallback(),
            Some(MissingFallback {
                kind: ResourceKind::CharNgram,
                strategy: FallbackStrategy::NoCharacterNgram,
            })
        );

        assert_eq!(
            ResourceKind::Lexicon.fallback_strategy(),
            FallbackStrategy::EmptyLexicon
        );
        assert_eq!(
            ResourceKind::PinyinNgram.fallback_strategy(),
            FallbackStrategy::NoPinyinNgram
        );
        assert_eq!(
            ResourceKind::RankingModel.fallback_strategy(),
            FallbackStrategy::RuleOnlyRanking
        );
        assert_eq!(
            ResourceKind::EntityDictionary.fallback_strategy(),
            FallbackStrategy::NoEntityDictionary
        );

        // Installing only the dictionary leaves models degraded but safe.
        let mut manager = ResourceManager::new();
        manager
            .hot_reload([resource(ResourceKind::Lexicon, "lex-1", 1)])
            .unwrap();
        assert!(manager.resolve(ResourceKind::Lexicon).is_loaded());
        assert!(manager.resolve(ResourceKind::RankingModel).is_degraded());
        let report = manager.degradation_report();
        assert_eq!(report.len(), ResourceKind::ALL.len() - 1);
        assert!(report.iter().all(|item| item.kind != ResourceKind::Lexicon));
    }

    #[test]
    fn load_or_degrade_never_panics_and_keeps_previous_resource() {
        let mut manager = ResourceManager::new();
        let degraded =
            manager.load_or_degrade(ResourceKind::Lexicon, || Err(ResourceError::EmptyPayload));
        assert!(degraded.is_degraded());
        assert_eq!(manager.generation(), ResourceGeneration::INITIAL);
        assert_eq!(manager.last_error(), Some(&ResourceError::EmptyPayload));

        let loaded = manager.load_or_degrade(ResourceKind::Lexicon, || {
            Ok(resource(ResourceKind::Lexicon, "lex-1", 1))
        });
        assert!(loaded.is_loaded());
        assert_eq!(
            loaded.resource().map(Resource::version),
            Some(version(1, 0, 0))
        );
        assert_eq!(manager.generation(), ResourceGeneration::new(1));
        assert!(manager.last_error().is_none());

        // Failed reload keeps the old resource active and generation stable.
        let kept =
            manager.load_or_degrade(ResourceKind::Lexicon, || Err(ResourceError::EmptyPayload));
        assert!(kept.is_loaded());
        assert_eq!(
            kept.resource().map(Resource::version),
            Some(version(1, 0, 0))
        );
        assert_eq!(manager.generation(), ResourceGeneration::new(1));
        assert_eq!(manager.last_error(), Some(&ResourceError::EmptyPayload));

        // Wrong kind is rejected without replacing the active resource.
        let mismatched = manager.load_or_degrade(ResourceKind::Lexicon, || {
            Ok(resource(ResourceKind::CharNgram, "char-1", 1))
        });
        assert!(mismatched.is_loaded());
        assert_eq!(
            mismatched.resource().map(Resource::version),
            Some(version(1, 0, 0))
        );
        assert_eq!(manager.generation(), ResourceGeneration::new(1));
        assert_eq!(
            manager.last_error(),
            Some(&ResourceError::KindMismatch {
                expected: ResourceKind::Lexicon,
                actual: ResourceKind::CharNgram,
            })
        );

        // Missing model loads normally once the loader succeeds.
        let model = manager.load_or_degrade(ResourceKind::RankingModel, || {
            Ok(resource(ResourceKind::RankingModel, "rank-1", 1))
        });
        assert!(model.is_loaded());
        assert_eq!(manager.generation(), ResourceGeneration::new(2));
        assert!(!manager
            .missing_models()
            .contains(&ResourceKind::RankingModel));
    }

    #[test]
    fn loader_panic_is_caught_and_degrades() {
        let mut manager = ResourceManager::new();
        let resolution = manager.load_or_degrade::<fn() -> Result<Resource, ResourceError>>(
            ResourceKind::CharNgram,
            || panic!("broken resource loader"),
        );
        assert!(resolution.is_degraded());
        assert_eq!(manager.generation(), ResourceGeneration::INITIAL);
        assert_eq!(manager.last_error(), Some(&ResourceError::LoaderPanicked));
    }
}

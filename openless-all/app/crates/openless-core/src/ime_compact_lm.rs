//! OLZHNG1 reader. No native runtime or additional dependencies. Scores are log2.
use crate::ime_resources::{ResourceKey, ResourceOwner, ResourceRegistry};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    io::Read,
    sync::{Arc, Mutex, OnceLock},
};

#[derive(serde::Deserialize)]
struct Header {
    format: String,
    version: u32,
    order: u32,
    vocabulary: Vec<String>,
    counts: [usize; 3],
    quantization_bits: u32,
    backoff_penalty_log2: f32,
}
pub struct CompactLm {
    owner: Arc<ResourceOwner>,
    ids: HashMap<String, u32>,
    counts: [usize; 3],
    offsets: [usize; 3],
}
fn invalid() -> String {
    "invalid OLZHNG1 model".into()
}
impl CompactLm {
    pub fn parse(owner: Arc<ResourceOwner>) -> Result<Self, String> {
        let b = owner.bytes(0, owner.len()).ok_or_else(invalid)?;
        if b.get(..8) != Some(b"OLZHNG1\0") {
            return Err(invalid());
        }
        let size = u32::from_le_bytes(
            b.get(8..12)
                .ok_or_else(invalid)?
                .try_into()
                .map_err(|_| invalid())?,
        ) as usize;
        let end = 12usize.checked_add(size).ok_or_else(invalid)?;
        let h: Header =
            serde_json::from_slice(b.get(12..end).ok_or_else(invalid)?).map_err(|_| invalid())?;
        if h.format != "OLZHNG1"
            || h.version != 1
            || h.order != 3
            || h.quantization_bits != 8
            || h.backoff_penalty_log2 != 1.0
            || h.vocabulary.is_empty()
            || h.vocabulary.len() > (1 << 21)
        {
            return Err(invalid());
        }
        let mut ids = HashMap::new();
        for (i, word) in h.vocabulary.into_iter().enumerate() {
            if ids.insert(word, i as u32).is_some() {
                return Err(invalid());
            }
        }
        let mut off = end;
        let mut offsets = [0; 3];
        for (order, count) in h.counts.iter().copied().enumerate() {
            offsets[order] = off;
            let next = off
                .checked_add(count.checked_mul(9).ok_or_else(invalid)?)
                .ok_or_else(invalid)?;
            let records = b.get(off..next).ok_or_else(invalid)?;
            let mut previous = None;
            for record in records.as_chunks::<9>().0 {
                let key = u64::from_le_bytes(record[..8].try_into().map_err(|_| invalid())?);
                if previous.is_some_and(|p| p >= key) || key >> ((order + 1) * 21) != 0 {
                    return Err(invalid());
                }
                let mut rest = key;
                for _ in 0..=order {
                    if (rest & ((1 << 21) - 1)) as usize >= ids.len() {
                        return Err(invalid());
                    }
                    rest >>= 21;
                }
                previous = Some(key);
            }
            off = next;
        }
        if off != b.len() {
            return Err(invalid());
        }
        Ok(Self {
            owner,
            ids,
            counts: h.counts,
            offsets,
        })
    }
    /// Unknown words map to vocabulary ID zero, as in the reference reader.
    pub fn score_token(&self, context: &[&str], word: &str) -> (f32, u8) {
        let mut tokens = [0u32; 3];
        let context = &context[context.len().saturating_sub(2)..];
        for (i, word) in context
            .iter()
            .copied()
            .chain(std::iter::once(word))
            .enumerate()
        {
            tokens[i] = self.ids.get(word).copied().unwrap_or(0);
        }
        self.score_ids(&tokens[..context.len() + 1])
    }

    fn score_ids(&self, tokens: &[u32]) -> (f32, u8) {
        let len = tokens.len();
        let b = self
            .owner
            .bytes(0, self.owner.len())
            .expect("validated owned resource");
        let mut penalty = 0;
        for n in (1..=len).rev() {
            let key = tokens[len - n..len]
                .iter()
                .fold(0u64, |key, id| (key << 21) | u64::from(*id));
            let at = |i: usize| self.offsets[n - 1] + i * 9;
            let get = |i: usize| {
                u64::from_le_bytes(b[at(i)..at(i) + 8].try_into().expect("validated record"))
            };
            let (mut lo, mut hi) = (0, self.counts[n - 1]);
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                if get(mid) < key {
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
            }
            if lo < self.counts[n - 1] && get(lo) == key {
                return (-(b[at(lo) + 8] as f32) / 8.0 - f32::from(penalty), penalty);
            }
            penalty += 1;
        }
        (-32.0 - f32::from(penalty), penalty)
    }
    /// Greedy longest vocabulary segmentation (at most two Unicode scalars per token).
    /// Deliberately bounded and deterministic; no jieba dependency or hidden I/O.
    fn tokens<'a>(&self, text: &'a str) -> Vec<&'a str> {
        let mut out = Vec::new();
        let mut rest = text;
        while !rest.is_empty() {
            let (token, tail) = self.split_token(rest);
            out.push(token);
            rest = tail;
        }
        out
    }
    pub(crate) fn word_history<'a>(&self, mut text: &'a str) -> [&'a str; 2] {
        let mut words = ["", ""];
        while !text.is_empty() {
            let (token, tail) = self.split_token(text);
            words = [words[1], token];
            text = tail;
        }
        words
    }

    fn split_token<'a>(&self, rest: &'a str) -> (&'a str, &'a str) {
        let one = rest.chars().next().expect("nonempty").len_utf8();
        let two = one + rest[one..].chars().next().map_or(0, char::len_utf8);
        rest.split_at(if two > one && self.ids.contains_key(&rest[..two]) {
            two
        } else {
            one
        })
    }

    pub(crate) fn composition(&self) -> CompositionLm<'_> {
        CompositionLm {
            model: self,
            transitions: vec![([NO_TOKEN; 3], 0); TRANSITION_SLOTS].into_boxed_slice(),
            unigrams: HashMap::new(),
        }
    }

    pub fn features(&self, before: &str, text: &str) -> (f32, f32, f32) {
        let mut context = self.tokens(before);
        if context.is_empty() {
            context.push("<s>");
        }
        let (mut sum, mut gain, mut backoff, mut count) = (0., 0., 0., 0usize);
        for token in self.tokens(text) {
            let (score, depth) = self.score_token(&context, token);
            sum += score;
            gain += score - self.score_token(&[], token).0;
            backoff += f32::from(depth);
            count += 1;
            context.push(token);
            if context.len() > 2 {
                context.remove(0);
            }
        }
        (
            sum * std::f32::consts::LN_2,
            gain * std::f32::consts::LN_2,
            backoff / count.max(1) as f32 / 3.,
        )
    }
}
// Decode-local cache: paths with the same two-token history share transitions
// without retokenizing their rendered prefixes at each new edge.
const NO_TOKEN: u32 = u32::MAX;
const TRANSITION_SLOTS: usize = 2048;
pub(crate) struct CompositionLm<'a> {
    model: &'a CompactLm,
    transitions: Box<[([u32; 3], i64)]>,
    unigrams: HashMap<u32, f32>,
}
impl CompositionLm<'_> {
    pub(crate) const EMPTY: [u32; 2] = [NO_TOKEN; 2];

    pub(crate) fn start(&self) -> [u32; 2] {
        [
            NO_TOKEN,
            self.model.ids.get("<s>").copied().unwrap_or(NO_TOKEN),
        ]
    }

    // The composition lexicon accepts at most 12 Han characters per edge.
    pub(crate) fn tokens(&self, mut text: &str) -> ([u32; 12], usize) {
        let mut ids = [NO_TOKEN; 12];
        let mut len = 0;
        for id in &mut ids {
            if text.is_empty() {
                break;
            }
            let (token, rest) = self.model.split_token(text);
            *id = self.model.ids.get(token).copied().unwrap_or(NO_TOKEN);
            text = rest;
            len += 1;
        }
        debug_assert!(text.is_empty());
        (ids, len)
    }

    pub(crate) fn advance(&mut self, mut ctx: [u32; 2], ids: &[u32]) -> (i64, [u32; 2]) {
        let mut score = 0;
        for &id in ids {
            if id == NO_TOKEN {
                score -= 26;
                ctx = Self::EMPTY;
                continue;
            }
            let key = [ctx[0], ctx[1], id];
            // Direct-mapped cache with full-key verification. Collisions replace an
            // entry and cannot change the score or increase the memory budget.
            const MASK21: u32 = (1 << 21) - 1;
            let packed = (u64::from(key[0] & MASK21) << 42)
                | (u64::from(key[1] & MASK21) << 21)
                | u64::from(id);
            let slot = (packed.wrapping_mul(0xa24baed4963ee407) ^ (packed >> 21)).rotate_right(17)
                as usize
                & (TRANSITION_SLOTS - 1);
            let entry = &mut self.transitions[slot];
            if entry.0 != key {
                let unigram = *self
                    .unigrams
                    .entry(id)
                    .or_insert_with(|| self.model.score_ids(&[id]).0);
                let start = key.iter().take_while(|&&i| i == NO_TOKEN).count();
                let (conditional, backoff) = if start == 2 {
                    (unigram, 0)
                } else {
                    self.model.score_ids(&key[start..])
                };
                // Downweight an isolated unigram relative to attested context;
                // cap the gain and avoid the full unknown-token backoff cost.
                let gain = (conditional - unigram).clamp(-2.0, 9.0);
                let value = (unigram.max(-15.0) * 1.5 + gain * 3.0 + f32::from(backoff) * 0.5)
                    .round() as i64;
                *entry = (key, value);
            }
            score += entry.1;
            ctx = [ctx[1], id];
        }
        (score, ctx)
    }
}

#[derive(Clone)]
pub struct CompactLmBundle {
    pub chars: Arc<CompactLm>,
    pub words: Arc<CompactLm>,
    pub manifest_id: String,
    pub generation: u64,
}

/// A single publication snapshot preserves the model roles across replacement.
#[derive(Clone)]
pub enum ActiveModels {
    Legacy(Arc<CompactLm>),
    Bundle(Arc<CompactLmBundle>),
}

static ACTIVE: OnceLock<Mutex<Option<ActiveModels>>> = OnceLock::new();
static NEXT_BUNDLE_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub(crate) fn active_guard() -> std::sync::MutexGuard<'static, Option<ActiveModels>> {
    ACTIVE
        .get_or_init(Default::default)
        .lock()
        .expect("LM lock")
}

pub fn snapshot_active() -> Option<ActiveModels> {
    active_guard().clone()
}

pub fn bundle_snapshot() -> Option<Arc<CompactLmBundle>> {
    match snapshot_active()? {
        ActiveModels::Bundle(bundle) => Some(bundle),
        ActiveModels::Legacy(_) => None,
    }
}

/// Validates both models completely before publishing a single immutable bundle.
pub fn install_bundle(
    registry: &ResourceRegistry,
    chars_path: &std::path::Path,
    chars_hash: &str,
    words_path: &std::path::Path,
    words_hash: &str,
    manifest_id: impl Into<String>,
) -> Result<Arc<CompactLmBundle>, String> {
    let ticket = registry
        .optional_ticket(true, 200, false, true)
        .ok_or_else(|| "compact LM disabled under memory pressure".to_string())?;
    let chars = load_model(registry, ticket, chars_path, chars_hash)?;
    let words = load_model(registry, ticket, words_path, words_hash)?;
    let manifest_id = manifest_id.into();
    if manifest_id.is_empty() {
        return Err("compact LM manifest id must not be empty".into());
    }
    registry.publish_optional(ticket, || {
        let generation = NEXT_BUNDLE_GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let bundle = Arc::new(CompactLmBundle {
            chars,
            words,
            manifest_id,
            generation,
        });
        *active_guard() = Some(ActiveModels::Bundle(bundle.clone()));
        Ok(bundle)
    })
}

fn load_model(
    registry: &ResourceRegistry,
    ticket: crate::ime_resources::OptionalTicket,
    path: &std::path::Path,
    content_hash: &str,
) -> Result<Arc<CompactLm>, String> {
    if content_hash.len() != 64 || !content_hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("compact LM content hash must be a SHA-256 hex digest".into());
    }
    let file = crate::fs_ops::open_file(path).map_err(|e| e.to_string())?;
    if file.metadata().map_err(|e| e.to_string())?.len() > MAX_MODEL_BYTES {
        return Err("compact LM exceeds 64 MiB size limit".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_MODEL_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_MODEL_BYTES {
        return Err("compact LM exceeds 64 MiB size limit".into());
    }
    let actual_hash = hex::encode(Sha256::digest(&bytes));
    if !actual_hash.eq_ignore_ascii_case(content_hash) {
        return Err("compact LM content hash mismatch".into());
    }
    let key = ResourceKey {
        kind: "compact_lm".into(),
        locale: "zh".into(),
        content_hash: actual_hash,
        format_version: 1,
    };
    let validated = CompactLm::parse(Arc::new(ResourceOwner::owned(key.clone(), bytes)))?;
    let owner = registry.load(key, Some(ticket), || {
        Arc::try_unwrap(validated.owner).map_err(|_| "shared unpublished model".to_string())
    })?;
    Ok(Arc::new(CompactLm {
        owner,
        ids: validated.ids,
        counts: validated.counts,
        offsets: validated.offsets,
    }))
}

/// Android stages this exact manifest only for BuildConfig.DEBUG (the JNI
/// library itself is optimized). Never publish a debug model to other actors.
/// Native word evidence is off by default: don't parse a second unused table.
#[cfg(any(feature = "staged-ime-char-lm", test))]
pub(crate) fn staged_android_chars(
    dir: &std::path::Path,
) -> Result<Option<Arc<CompactLm>>, String> {
    const MANIFEST_SHA256: &str =
        "9d84a0aff2f6cef4e2ed65149567e350bb0910a17441f4584933e7062621200c";
    let file = match crate::fs_ops::open_file(dir.join("native-lm-manifest.json")) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let mut bytes = Vec::new();
    file.take(16 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if hex::encode(Sha256::digest(&bytes)) != MANIFEST_SHA256 {
        return Err("unexpected Android debug LM manifest".into());
    }
    let manifest: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let hash = manifest["models"]["chars"]["sha256"]
        .as_str()
        .ok_or_else(invalid)?;
    let registry = crate::ime_resources::shared_registry();
    let ticket = registry
        .optional_ticket(true, 200, false, true)
        .ok_or_else(|| "compact LM disabled under memory pressure".to_string())?;
    let chars = load_model(registry, ticket, &dir.join("char-3gram.olzhng1"), hash)?;
    registry.publish_optional(ticket, || Ok(Some(chars)))
}

const MAX_MODEL_BYTES: u64 = 64 * 1024 * 1024;

pub fn snapshot() -> Option<Arc<CompactLm>> {
    match snapshot_active()? {
        ActiveModels::Legacy(model) => Some(model),
        ActiveModels::Bundle(bundle) => Some(bundle.chars.clone()),
    }
}
/// Explicit host I/O-worker installation. Missing files preserve the current model.
/// Content identity must be the SHA-256 digest of the installed file.
pub fn install(
    registry: &ResourceRegistry,
    path: &std::path::Path,
    content_hash: String,
) -> Result<bool, String> {
    if content_hash.len() != 64 || !content_hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("compact LM content hash must be a SHA-256 hex digest".into());
    }
    let ticket = registry
        .optional_ticket(true, 200, false, true)
        .ok_or_else(|| "compact LM disabled under memory pressure".to_string())?;
    let file = match crate::fs_ops::open_file(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.to_string()),
    };
    if file.metadata().map_err(|e| e.to_string())?.len() > MAX_MODEL_BYTES {
        return Err("compact LM exceeds 64 MiB size limit".into());
    }
    let mut bytes = Vec::new();
    // Bound reads as well because the opened file can grow after metadata inspection.
    file.take(MAX_MODEL_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_MODEL_BYTES {
        return Err("compact LM exceeds 64 MiB size limit".into());
    }
    let actual_hash = hex::encode(Sha256::digest(&bytes));
    if !actual_hash.eq_ignore_ascii_case(&content_hash) {
        return Err("compact LM content hash mismatch".into());
    }
    let key = ResourceKey {
        kind: "compact_lm".into(),
        locale: "zh".into(),
        content_hash: actual_hash,
        format_version: 1,
    };
    // Validate before publication, including every sorted packed record.
    let validated = CompactLm::parse(Arc::new(ResourceOwner::owned(key.clone(), bytes)))?;
    let owner = registry.load(key, Some(ticket), || {
        Arc::try_unwrap(validated.owner).map_err(|_| "shared unpublished model".to_string())
    })?;
    let model = CompactLm {
        owner,
        ids: validated.ids,
        counts: validated.counts,
        offsets: validated.offsets,
    };
    registry.publish_optional(ticket, || {
        *active_guard() = Some(ActiveModels::Legacy(Arc::new(model)));
        Ok(true)
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub(crate) static ACTIVE_TEST_LOCK: Mutex<()> = Mutex::new(());

    fn active_test_lock() -> std::sync::MutexGuard<'static, ()> {
        ACTIVE_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn composition_model() -> CompactLm {
        parse(fixture()).unwrap()
    }
    pub(crate) fn word_model() -> CompactLm {
        parse(word_fixture()).unwrap()
    }

    fn word_fixture() -> Vec<u8> {
        let mut bytes = fixture();
        // Give the word fixture a distinct unigram score for 丙.
        let header_len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        bytes[12 + header_len + 17] = 64;
        bytes
    }

    #[test]
    fn snapshot_remains_present_across_legacy_bundle_publication() {
        let _test_lock = active_test_lock();
        let _restore = ActiveRestore(snapshot_active());
        let registry = ResourceRegistry::default();
        let root =
            std::env::temp_dir().join(format!("openless-lm-switch-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("model.olzhng1");
        let bytes = fixture();
        std::fs::write(&path, &bytes).unwrap();
        let hash = hex::encode(Sha256::digest(&bytes));
        install(&registry, &path, hash.clone()).unwrap();
        let held = snapshot_active().unwrap();
        assert!(matches!(held, ActiveModels::Legacy(_)));
        // Hold the publication lock so the reader must take its snapshot after
        // the complete legacy-to-bundle replacement.
        let ticket = registry.optional_ticket(true, 200, false, true).unwrap();
        let chars = load_model(&registry, ticket, &path, &hash).unwrap();
        let words = Arc::new(word_model());
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let reader = registry
            .publish_optional(ticket, || {
                let mut active = active_guard();
                let reader = std::thread::spawn(move || {
                    started_tx.send(()).unwrap();
                    snapshot().expect("replacement must preserve an active model")
                });
                started_rx.recv().unwrap();
                *active = Some(ActiveModels::Bundle(Arc::new(CompactLmBundle {
                    chars: chars.clone(),
                    words,
                    manifest_id: "switch".into(),
                    generation: NEXT_BUNDLE_GENERATION
                        .fetch_add(1, std::sync::atomic::Ordering::SeqCst),
                })));
                Ok(reader)
            })
            .unwrap();
        assert!(Arc::ptr_eq(&reader.join().unwrap(), &chars));
        assert!(snapshot().is_some());
        if let ActiveModels::Legacy(model) = held {
            assert_eq!(model.score_token(&[], "丙"), (-4., 0));
        }
        // Exercise the public installer replacement in both directions too.
        install_bundle(&registry, &path, &hash, &path, &hash, "installed").unwrap();
        assert!(snapshot().is_some());
        install(&registry, &path, hash).unwrap();
        assert!(matches!(snapshot_active(), Some(ActiveModels::Legacy(_))));
        std::fs::remove_dir_all(root).unwrap();
    }

    fn fixture() -> Vec<u8> {
        let h = serde_json::json!({"format":"OLZHNG1","version":1,"order":3,"vocabulary":["<unk>","甲","乙","丙"],"counts":[2,1,1],"quantization_bits":8,"backoff_penalty_log2":1.0});
        let h = serde_json::to_vec(&h).unwrap();
        let mut b = b"OLZHNG1\0".to_vec();
        b.extend((h.len() as u32).to_le_bytes());
        b.extend(h);
        for (key, q) in [
            (0u64, 80u8),
            (3, 32),
            ((2 << 21) | 3, 16),
            ((1 << 42) | (2 << 21) | 3, 8),
        ] {
            b.extend(key.to_le_bytes());
            b.push(q);
        }
        b
    }
    fn parse(b: Vec<u8>) -> Result<CompactLm, String> {
        CompactLm::parse(Arc::new(ResourceOwner::owned(
            ResourceKey {
                kind: "test".into(),
                locale: "zh".into(),
                content_hash: "fixture".into(),
                format_version: 1,
            },
            b,
        )))
    }
    #[test]
    fn scores_and_fallback() {
        let m = parse(fixture()).unwrap();
        assert_eq!(m.score_token(&["甲", "乙"], "丙"), (-1., 0));
        assert_eq!(m.score_token(&["乙"], "丙"), (-2., 0));
        assert_eq!(m.score_token(&["乙", "甲"], "丙"), (-6., 2));
        assert_eq!(m.score_token(&[], "丙"), (-4., 0));
        assert_eq!(m.score_token(&[], "未知"), (-10., 0));
        assert_eq!(m.score_token(&[], "甲"), (-33., 1));
    }
    #[test]
    fn composition_carries_history_across_edges_and_backs_off_on_unknowns() {
        let model = parse(fixture()).unwrap();
        let mut lm = model.composition();
        let start = lm.start();
        let (prefix, len) = lm.tokens("甲乙");
        let (_, history) = lm.advance(start, &prefix[..len]);
        let (last, len) = lm.tokens("丙");
        let (with_history, _) = lm.advance(history, &last[..len]);
        let (alone, _) = lm.advance(start, &last[..len]);
        assert!(with_history > alone);
        assert_eq!(lm.advance(history, &last[..len]).0, with_history);
        let (unknown, len) = lm.tokens("丁");
        assert_eq!(lm.advance(history, &unknown[..len]).1, CompositionLm::EMPTY);
    }

    #[test]
    fn corrupt_rejected() {
        let b = fixture();
        for n in 0..b.len() {
            assert!(parse(b[..n].to_vec()).is_err());
        }
        let mut bad = b.clone();
        bad[0] = 0;
        assert!(parse(bad).is_err());
        let mut bad = b.clone();
        bad[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse(bad).is_err());
        let mut bad = b.clone();
        bad.push(0);
        assert!(parse(bad).is_err());
        let size = u32::from_le_bytes(b[8..12].try_into().unwrap()) as usize;
        let header = std::str::from_utf8(&b[12..12 + size]).unwrap();
        for changed in [
            header.replace("\"version\":1", "\"version\":2"),
            header.replace("\"order\":3", "\"order\":4"),
        ] {
            let mut bad = b.clone();
            bad[12..12 + size].copy_from_slice(changed.as_bytes());
            assert!(parse(bad).is_err());
        }
        let mut bad = b;
        bad[12 + size..20 + size].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(parse(bad).is_err());
    }
    #[test]
    fn rank32_features_are_real_and_optional() {
        use crate::ime_reranker::rank32::{Evidence, Row};
        let absent = Row::extract("丙", &Evidence::default(), false);
        assert_eq!(absent.get(8), None);
        assert_eq!(absent.get(9), None);
        assert_eq!(absent.get(10), None);
        let model = parse(fixture()).unwrap();
        let (sum, gain, backoff) = model.features("甲乙", "丙");
        assert!((sum + std::f32::consts::LN_2).abs() < 0.0001);
        assert!(gain > 0.);
        let row = Row::extract(
            "丙",
            &Evidence {
                char3_sum: Some(sum),
                char3_context_gain_sum: Some(gain),
                char3_backoff: Some(backoff),
                ..Default::default()
            },
            false,
        );
        assert!(row.get(8).is_some());
        assert!(row.get(9).is_some());
        assert!(row.get(10).is_some());
    }
    // Export a one-document JSONL corpus {"text":"甲乙丙"} with the training tools.
    #[test]
    #[ignore = "set OPENLESS_TEST_TRAINED_FIXTURE to the exported one-document model"]
    fn trained_olzhng1_scores() {
        let path = std::env::var("OPENLESS_TEST_TRAINED_FIXTURE").unwrap();
        let model = parse(std::fs::read(path).unwrap()).unwrap();
        // P(丙)=1/4 including <unk>, P(丙|乙)=5/8, P(丙|甲乙)=13/16.
        assert_eq!(model.score_token(&[], "丙"), (-2., 0));
        assert_eq!(model.score_token(&["乙"], "丙"), (-0.625, 0));
        assert_eq!(model.score_token(&["甲", "乙"], "丙"), (-0.25, 0));
        assert_eq!(model.score_token(&["丙", "乙"], "丙"), (-1.625, 1));
        assert_eq!(model.score_token(&["乙", "甲"], "丙"), (-4., 2));
        assert_eq!(model.score_token(&[], "丁"), (-2., 0));
    }
    #[test]
    fn external_reference_model() {
        let Ok(path) = std::env::var("OPENLESS_TEST_COMPACT_LM") else {
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let model = parse(bytes).unwrap();
        assert!(model.features("床前", "明月光").0.is_finite());
    }
    #[test]
    fn install_requires_sha256_identity_and_rejects_mismatch_before_publication() {
        use sha2::{Digest, Sha256};
        let _test_lock = active_test_lock();
        let previous = snapshot_active();
        let _restore = ActiveRestore(previous);
        let mut path = std::env::temp_dir();
        path.push(format!("openless-lm-hash-{}.olzhng1", uuid::Uuid::new_v4()));
        std::fs::write(&path, fixture()).unwrap();
        let registry = ResourceRegistry::default();
        assert!(install(&registry, &path, "not-a-hash".into()).is_err());
        assert!(install(&registry, &path, "0".repeat(64)).is_err());
        let digest = hex::encode(Sha256::digest(std::fs::read(&path).unwrap()));
        assert!(install(&registry, &path, digest).unwrap());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn legacy_snapshot_tracks_bundle_chars_and_legacy_install_replaces_bundle() {
        use sha2::{Digest, Sha256};
        let _test_lock = active_test_lock();
        let _restore = ActiveRestore(snapshot_active());
        let root =
            std::env::temp_dir().join(format!("openless-lm-compat-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("model.olzhng1");
        let bytes = fixture();
        std::fs::write(&path, &bytes).unwrap();
        let digest = hex::encode(Sha256::digest(&bytes));
        let registry = ResourceRegistry::default();
        let bundle = install_bundle(&registry, &path, &digest, &path, &digest, "compat").unwrap();
        assert!(Arc::ptr_eq(&snapshot().unwrap(), &bundle.chars));
        assert!(install(&registry, &path, digest).unwrap());
        assert!(bundle_snapshot().is_none());
        assert!(snapshot().is_some());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn pressure_trim_invalidates_optional_publication_ticket() {
        let registry = ResourceRegistry::default();
        let ticket = registry.optional_ticket(true, 200, false, true).unwrap();
        registry.trim(crate::ime_resources::MemorySignal::Critical);
        let mut published = false;
        assert!(registry
            .publish_optional(ticket, || {
                published = true;
                Ok(())
            })
            .is_err());
        assert!(!published);
    }

    #[test]
    fn android_chars_absent_or_untrusted_manifest_is_not_loaded() {
        let dir = std::env::temp_dir().join(format!("openless-lm-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        assert!(staged_android_chars(&dir).unwrap().is_none());
        std::fs::write(dir.join("native-lm-manifest.json"), b"{}").unwrap();
        assert!(staged_android_chars(&dir).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "requires local Android R5 debug assets"]
    fn android_chars_real_r5_is_actor_local() {
        let _test_lock = active_test_lock();
        let _restore = ActiveRestore(snapshot_active());
        *active_guard() = None;
        let dir = std::path::PathBuf::from(std::env::var_os("OPENLESS_R5_DIR").unwrap());
        let chars = staged_android_chars(&dir).unwrap().unwrap();
        assert!(chars.ids.contains_key("你") && chars.ids.contains_key("好"));
        assert!(snapshot_active().is_none());
    }

    #[test]
    fn bundle_install_is_atomic_checks_both_files_and_keeps_old_snapshots_alive() {
        use sha2::{Digest, Sha256};
        let _test_lock = active_test_lock();
        let _restore = ActiveRestore(snapshot_active());
        let root =
            std::env::temp_dir().join(format!("openless-lm-bundle-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let chars_path = root.join("chars.olzhng1");
        let words_path = root.join("words.olzhng1");
        let chars = fixture();
        let words = word_fixture();
        std::fs::write(&chars_path, &chars).unwrap();
        std::fs::write(&words_path, &words).unwrap();
        let digest = |b: &[u8]| hex::encode(Sha256::digest(b));
        let registry = ResourceRegistry::default();
        let first = install_bundle(
            &registry,
            &chars_path,
            &digest(&chars),
            &words_path,
            &digest(&words),
            "manifest-a",
        )
        .unwrap();
        let active = bundle_snapshot().expect("bundle installer publishes one active snapshot");
        assert!(Arc::ptr_eq(&active, &first));
        assert_ne!(
            active.chars.score_token(&[], "丙"),
            active.words.score_token(&[], "丙")
        );
        assert_eq!(active.chars.score_token(&[], "丙"), (-4., 0));
        assert_eq!(active.words.score_token(&[], "丙"), (-8., 0));
        assert_eq!(first.generation, active.generation);
        let held = active;

        std::fs::write(&words_path, b"bad bundle member").unwrap();
        assert!(install_bundle(
            &registry,
            &chars_path,
            &digest(&chars),
            &words_path,
            &digest(b"bad bundle member"),
            "manifest-b"
        )
        .is_err());
        assert_eq!(bundle_snapshot().unwrap().generation, first.generation);
        assert_eq!(
            held.words.score_token(&[], "丙"),
            first.words.score_token(&[], "丙")
        );
        std::fs::write(&words_path, &words).unwrap();
        assert!(install_bundle(
            &registry,
            &chars_path,
            &"0".repeat(64),
            &words_path,
            &digest(&words),
            "manifest-c"
        )
        .is_err());
        assert_eq!(bundle_snapshot().unwrap().generation, first.generation);
        let second = install_bundle(
            &registry,
            &chars_path,
            &digest(&chars),
            &words_path,
            &digest(&words),
            "manifest-d",
        )
        .unwrap();
        assert!(second.generation > first.generation);
        assert_eq!(second.manifest_id, "manifest-d");
        assert_eq!(held.words.score_token(&[], "丙"), (-8., 0));
        std::fs::remove_dir_all(root).unwrap();
    }

    pub(crate) struct ActiveRestore(pub(crate) Option<ActiveModels>);
    impl Drop for ActiveRestore {
        fn drop(&mut self) {
            let mut active = ACTIVE
                .get_or_init(Default::default)
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *active = self.0.take();
        }
    }

    #[test]
    fn install_rejects_oversized_file_before_checksum_or_publication() {
        let _test_lock = active_test_lock();
        let path = std::env::temp_dir().join(format!(
            "openless-lm-oversized-{}.olzhng1",
            uuid::Uuid::new_v4()
        ));
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(MAX_MODEL_BYTES + 1).unwrap();
        drop(file);
        let registry = ResourceRegistry::default();
        let result = install(&registry, &path, "0".repeat(64));
        std::fs::remove_file(path).unwrap();
        assert_eq!(result.unwrap_err(), "compact LM exceeds 64 MiB size limit");
    }

    #[test]
    fn missing_is_optional() {
        let _test_lock = active_test_lock();
        assert!(!install(
            &ResourceRegistry::default(),
            std::path::Path::new("/nonexistent/openless-lm-test/model"),
            "0".repeat(64),
        )
        .unwrap());
    }
}

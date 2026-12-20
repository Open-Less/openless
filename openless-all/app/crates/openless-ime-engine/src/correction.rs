//! correction
//! pinyin correction and touch-point correction paths (plan §7)
//!
//! Two independent correction paths converge only at the candidate layer
//! (plan §7.1):
//!
//! ```text
//! raw keys          -> raw pinyin path (always preserved)
//! touch samples     -> neighbor-key / touch-sequence path
//! pinyin string     -> missing-letter / transposition / adjacent-replacement / fuzzy-sound path
//! ```
//!
//! The safety boundary from plan §7.2 is enforced by
//! [`evaluate_correction_safety`] and [`CorrectionPolicy`]: password, URL,
//! email, code fields, detected URL/email/code context, and the user's
//! "disable correction" switch block all automatic correction candidates. The
//! original raw input candidate is always kept, is marked `protected`, and is
//! never replaced by a correction candidate.

use std::collections::HashSet;

use crate::protocol::{
    Candidate, CandidateId, CandidateSource, FieldKind, InputRange, TouchSample,
};

/// Upper bound of pinyin-correction candidates (matches the §4.1 budget).
pub const MAX_PINYIN_CORRECTIONS: usize = 16;
/// Upper bound of touch-correction candidates (matches the §4.1 budget).
pub const MAX_TOUCH_CORRECTIONS: usize = 12;
/// Touch samples below this platform quality score are ignored.
pub const MIN_TOUCH_QUALITY: f32 = 0.10;

/// Edit cost of a fuzzy-sound replacement.
pub const FUZZY_SOUND_COST: f32 = 0.60;
/// Edit cost of an adjacent transposition.
pub const TRANSPOSITION_COST: f32 = 0.90;
/// Edit cost of a QWERTY adjacent-key replacement.
pub const ADJACENT_REPLACEMENT_COST: f32 = 1.10;
/// Edit cost of inserting a missing letter.
pub const MISSING_LETTER_COST: f32 = 1.40;

/// Base touch cost before quality / edge-proximity adjustment.
pub const TOUCH_BASE_COST: f32 = 0.25;
/// Extra touch cost per neighbor rank.
pub const TOUCH_NEIGHBOR_STEP: f32 = 0.05;
/// Extra touch cost for a two-key touch sequence correction.
pub const TOUCH_SEQUENCE_PENALTY: f32 = 0.25;

/// Why automatic correction is blocked (plan §7.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CorrectionBlockReason {
    /// Focused field is a password field.
    Password,
    /// Focused field is a URL field.
    Url,
    /// Focused field is an email field.
    Email,
    /// Focused field is a code field.
    Code,
    /// Focused field classification is unknown (conservative: block).
    UnknownField,
    /// The user explicitly disabled auto-correction.
    UserDisabled,
    /// Surrounding text looks like a URL.
    DetectedUrl,
    /// Surrounding text looks like an email address.
    DetectedEmail,
    /// Surrounding text looks like source code.
    DetectedCode,
}

/// Result of the §7.2 safety check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CorrectionSafety {
    /// `true` only when automatic correction is allowed.
    pub allowed: bool,
    /// Set when `allowed` is `false`.
    pub reason: Option<CorrectionBlockReason>,
}

impl CorrectionSafety {
    /// Correction allowed.
    pub const fn allowed() -> Self {
        Self {
            allowed: true,
            reason: None,
        }
    }

    /// Correction blocked for `reason`.
    pub const fn blocked(reason: CorrectionBlockReason) -> Self {
        Self {
            allowed: false,
            reason: Some(reason),
        }
    }
}

/// Returns `true` when `text` contains an obvious URL pattern.
pub fn text_looks_like_url(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.contains("://")
        || lower.contains("http:/")
        || lower.contains("https:/")
        || lower.contains("www.")
        || lower.contains("ftp.")
    {
        return true;
    }
    false
}

/// Returns `true` when `text` contains an obvious email address pattern.
pub fn text_looks_like_email(text: &str) -> bool {
    let is_separator = |c: char| {
        c.is_whitespace()
            || matches!(
                c,
                ',' | ';' | '<' | '>' | '(' | ')' | '"' | '\'' | '，' | '。'
            )
    };
    for token in text.split(is_separator) {
        let Some(at) = token.find('@') else {
            continue;
        };
        if token[at + 1..].contains('@') {
            continue;
        }
        let local = &token[..at];
        let domain = &token[at + 1..];
        let local_ok = !local.is_empty()
            && local
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '%' | '+' | '-'));
        let domain_parts: Vec<&str> = domain.split('.').collect();
        let domain_ok = domain_parts.len() >= 2
            && domain_parts.iter().all(|part| {
                !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            })
            && domain_parts
                .last()
                .is_some_and(|tld| tld.chars().any(|c| c.is_ascii_alphabetic()));
        if local_ok && domain_ok {
            return true;
        }
    }
    false
}

/// Returns `true` when `text` contains obvious source-code syntax.
pub fn text_looks_like_code(text: &str) -> bool {
    const MARKERS: &[&str] = &[
        "{",
        "}",
        "=>",
        "->",
        "::",
        ";",
        "#include",
        "<?",
        "</",
        "==",
        "!=",
        "&&",
        "||",
        "fn ",
        "def ",
        "class ",
        "function ",
        "import ",
        "const ",
        "let ",
        "var ",
        "return ",
    ];
    MARKERS.iter().any(|marker| text.contains(marker))
}

/// Evaluates the §7.2 safety boundary.
///
/// Protected field kinds (all non-`Normal` kinds, including `Password`,
/// `Url`, `Email`, `Code` and conservatively `Unknown`), the user switch, and
/// URL/email/code context all disable automatic correction.
pub fn evaluate_correction_safety(
    field_kind: FieldKind,
    user_enabled: bool,
    context_text: &str,
) -> CorrectionSafety {
    match field_kind {
        FieldKind::Password => return CorrectionSafety::blocked(CorrectionBlockReason::Password),
        FieldKind::Url => return CorrectionSafety::blocked(CorrectionBlockReason::Url),
        FieldKind::Email => return CorrectionSafety::blocked(CorrectionBlockReason::Email),
        FieldKind::Code => return CorrectionSafety::blocked(CorrectionBlockReason::Code),
        FieldKind::Unknown => {
            return CorrectionSafety::blocked(CorrectionBlockReason::UnknownField)
        }
        FieldKind::Normal => {}
    }
    if !user_enabled {
        return CorrectionSafety::blocked(CorrectionBlockReason::UserDisabled);
    }
    if text_looks_like_url(context_text) {
        return CorrectionSafety::blocked(CorrectionBlockReason::DetectedUrl);
    }
    if text_looks_like_email(context_text) {
        return CorrectionSafety::blocked(CorrectionBlockReason::DetectedEmail);
    }
    if text_looks_like_code(context_text) {
        return CorrectionSafety::blocked(CorrectionBlockReason::DetectedCode);
    }
    CorrectionSafety::allowed()
}

/// Convenience boolean form of [`evaluate_correction_safety`].
pub fn correction_allowed(field_kind: FieldKind, user_enabled: bool, context_text: &str) -> bool {
    evaluate_correction_safety(field_kind, user_enabled, context_text).allowed
}

/// Input policy for correction paths (plan §7.2).
#[derive(Clone, Debug, PartialEq)]
pub struct CorrectionPolicy {
    /// Focused editor field classification.
    pub field_kind: FieldKind,
    /// User's explicit auto-correction switch.
    pub user_enabled: bool,
    /// Text around the cursor used for URL/email/code detection.
    pub context_text: String,
}

impl CorrectionPolicy {
    /// Policy for a normal field with auto-correction enabled.
    pub fn normal() -> Self {
        Self {
            field_kind: FieldKind::Normal,
            user_enabled: true,
            context_text: String::new(),
        }
    }

    /// Policy with explicit field kind and user switch.
    pub fn new(field_kind: FieldKind, user_enabled: bool) -> Self {
        Self {
            field_kind,
            user_enabled,
            context_text: String::new(),
        }
    }

    /// Attaches context text for pattern detection.
    pub fn with_context_text(mut self, text: impl Into<String>) -> Self {
        self.context_text = text.into();
        self
    }

    /// Evaluates the safety boundary for this policy.
    pub fn safety(&self) -> CorrectionSafety {
        evaluate_correction_safety(self.field_kind, self.user_enabled, &self.context_text)
    }

    /// `true` when automatic corrections are allowed.
    pub fn is_allowed(&self) -> bool {
        self.safety().allowed
    }
}

impl Default for CorrectionPolicy {
    fn default() -> Self {
        Self::normal()
    }
}

/// Pinyin correction kind (plan §4.1: missing, transposition, adjacent
/// replacement, fuzzy sound).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PinyinCorrectionKind {
    /// A letter was dropped from the typed pinyin.
    MissingLetter,
    /// Two adjacent letters were swapped.
    Transposition,
    /// One letter was replaced by a QWERTY neighbor key.
    AdjacentReplacement,
    /// A fuzzy-sound pair (zh/z, ch/c, sh/s, n/l, an/ang, ...) was confused.
    FuzzySound,
}

/// One pinyin correction proposal before candidate materialization.
#[derive(Clone, Debug, PartialEq)]
pub struct PinyinCorrection {
    /// Corrected pinyin key string.
    pub corrected: String,
    /// Which pinyin error kind produced this proposal.
    pub kind: PinyinCorrectionKind,
    /// Edit cost used by ranking.
    pub edit_cost: f32,
}

/// Pinyin error-correction path: pinyin string -> missing/transposition/
/// adjacent-replacement/fuzzy-sound variants.
///
/// This path never looks at touch samples and never mutates the raw path.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PinyinCorrectionPath;

impl PinyinCorrectionPath {
    /// Creates the stateless pinyin correction path.
    pub const fn new() -> Self {
        Self
    }

    /// Generates bounded correction proposals for `raw_pinyin`.
    pub fn propose(&self, raw_pinyin: &str) -> Vec<PinyinCorrection> {
        propose_pinyin_corrections(raw_pinyin)
    }
}

/// Touch correction kind (plan §4.1: neighbor key and touch sequence).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TouchCorrectionKind {
    /// One key was replaced by a neighboring key.
    NeighborKey,
    /// Two keys in a touch sequence were replaced by neighboring keys.
    TouchSequence,
}

/// One touch correction proposal before candidate materialization.
#[derive(Clone, Debug, PartialEq)]
pub struct TouchCorrection {
    /// Corrected key string (one character per valid touch sample).
    pub corrected: String,
    /// Which touch error kind produced this proposal.
    pub kind: TouchCorrectionKind,
    /// Touch cost used by ranking.
    pub touch_cost: f32,
    /// Index of the first changed key.
    pub key_index: usize,
    /// Original key at `key_index`.
    pub original_key: char,
    /// Replacement key applied at `key_index`.
    pub replacement: char,
}

/// Touch error-correction path: touch samples -> neighbor-key / sequence
/// variants.
///
/// This path never mutates pinyin strings and never replaces the raw path.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TouchCorrectionPath;

impl TouchCorrectionPath {
    /// Creates the stateless touch correction path.
    pub const fn new() -> Self {
        Self
    }

    /// Generates bounded correction proposals for `samples`.
    pub fn propose(&self, samples: &[TouchSample]) -> Vec<TouchCorrection> {
        propose_touch_corrections(samples)
    }
}

/// Returns QWERTY neighbor keys for `key` (ASCII letters and digits).
pub fn qwerty_neighbors(key: char) -> &'static [char] {
    match key.to_ascii_lowercase() {
        'q' => &['w', 'a'],
        'w' => &['q', 'e', 'a', 's'],
        'e' => &['w', 'r', 's', 'd'],
        'r' => &['e', 't', 'd', 'f'],
        't' => &['r', 'y', 'f', 'g'],
        'y' => &['t', 'u', 'g', 'h'],
        'u' => &['y', 'i', 'h', 'j'],
        'i' => &['u', 'o', 'j', 'k'],
        'o' => &['i', 'p', 'k', 'l'],
        'p' => &['o', 'l'],
        'a' => &['q', 'w', 's', 'z'],
        's' => &['a', 'w', 'e', 'd', 'z', 'x'],
        'd' => &['s', 'e', 'r', 'f', 'x', 'c'],
        'f' => &['d', 'r', 't', 'g', 'c', 'v'],
        'g' => &['f', 't', 'y', 'h', 'v', 'b'],
        'h' => &['g', 'y', 'u', 'j', 'b', 'n'],
        'j' => &['h', 'u', 'i', 'k', 'n', 'm'],
        'k' => &['j', 'i', 'o', 'l', 'm'],
        'l' => &['k', 'o', 'p'],
        'z' => &['a', 's', 'x'],
        'x' => &['z', 's', 'd', 'c'],
        'c' => &['x', 'd', 'f', 'v'],
        'v' => &['c', 'f', 'g', 'b'],
        'b' => &['v', 'g', 'h', 'n'],
        'n' => &['b', 'h', 'j', 'm'],
        'm' => &['n', 'j', 'k'],
        '1' => &['2', 'q'],
        '2' => &['1', '3', 'w'],
        '3' => &['2', '4', 'e'],
        '4' => &['3', '5', 'r'],
        '5' => &['4', '6', 't'],
        '6' => &['5', '7', 'y'],
        '7' => &['6', '8', 'u'],
        '8' => &['7', '9', 'i'],
        '9' => &['8', '0', 'o'],
        '0' => &['9', 'p'],
        _ => &[],
    }
}

fn char_len(text: &str) -> u32 {
    text.chars().count().min(u32::MAX as usize) as u32
}

fn sanitize_quality(quality: f32) -> f32 {
    if quality.is_finite() {
        quality.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Pinyin fuzzy-sound pairs (both directions are generated).
const FUZZY_PAIRS: &[(&str, &str)] = &[
    ("zh", "z"),
    ("ch", "c"),
    ("sh", "s"),
    ("iang", "ian"),
    ("uang", "uan"),
    ("ang", "an"),
    ("eng", "en"),
    ("ing", "in"),
    ("ong", "on"),
    ("n", "l"),
    ("l", "n"),
    ("f", "h"),
    ("h", "f"),
    ("r", "l"),
    ("l", "r"),
];

/// Common letters tried first when inserting a missing pinyin letter.
const MISSING_LETTER_PRIORITY: &[char] = &[
    'a', 'e', 'i', 'o', 'u', 'n', 'g', 'h', 'l', 's', 'r', 't', 'd', 'm', 'z', 'c', 'b', 'p', 'f',
    'k', 'j', 'x', 'q', 'w', 'y', 'v',
];

struct ProposalCollector {
    raw: String,
    seen: HashSet<String>,
    proposals: Vec<PinyinCorrection>,
    kind_counts: [usize; 4],
}

impl ProposalCollector {
    fn new(raw: String) -> Self {
        Self {
            raw,
            seen: HashSet::new(),
            proposals: Vec::new(),
            kind_counts: [0; 4],
        }
    }

    fn kind_slot(kind: PinyinCorrectionKind) -> usize {
        match kind {
            PinyinCorrectionKind::FuzzySound => 0,
            PinyinCorrectionKind::Transposition => 1,
            PinyinCorrectionKind::AdjacentReplacement => 2,
            PinyinCorrectionKind::MissingLetter => 3,
        }
    }

    fn kind_limit(kind: PinyinCorrectionKind) -> usize {
        match kind {
            PinyinCorrectionKind::FuzzySound => 5,
            PinyinCorrectionKind::Transposition => 3,
            PinyinCorrectionKind::AdjacentReplacement => 4,
            PinyinCorrectionKind::MissingLetter => 4,
        }
    }

    fn push(&mut self, corrected: String, kind: PinyinCorrectionKind, edit_cost: f32) {
        if corrected.is_empty() || corrected == self.raw {
            return;
        }
        if self.proposals.len() >= MAX_PINYIN_CORRECTIONS {
            return;
        }
        let slot = Self::kind_slot(kind);
        if self.kind_counts[slot] >= Self::kind_limit(kind) {
            return;
        }
        if !self.seen.insert(corrected.clone()) {
            return;
        }
        self.kind_counts[slot] += 1;
        self.proposals.push(PinyinCorrection {
            corrected,
            kind,
            edit_cost,
        });
    }
}

fn replacement_variant(chars: &[char], start: usize, old_len: usize, replacement: &str) -> String {
    let mut variant = Vec::with_capacity(chars.len() + replacement.len());
    variant.extend_from_slice(&chars[..start]);
    variant.extend(replacement.chars());
    variant.extend_from_slice(&chars[start + old_len..]);
    variant.into_iter().collect()
}

fn generate_fuzzy(chars: &[char], out: &mut ProposalCollector) {
    for (left, right) in FUZZY_PAIRS {
        for (from, to) in [(*left, *right), (*right, *left)] {
            let from_chars: Vec<char> = from.chars().collect();
            let to_chars: Vec<char> = to.chars().collect();
            if from_chars.is_empty() || chars.len() < from_chars.len() {
                continue;
            }
            let restrict_initial = from_chars.len() == 1 && to_chars.len() == 1;
            for start in 0..=chars.len() - from_chars.len() {
                if restrict_initial && start != 0 {
                    continue;
                }
                if chars[start..start + from_chars.len()] != from_chars[..] {
                    continue;
                }
                // Do not expand "z" inside an already-correct "zh".
                if to_chars.len() > from_chars.len() && chars[start..].starts_with(&to_chars[..]) {
                    continue;
                }
                let variant = replacement_variant(chars, start, from_chars.len(), to);
                out.push(variant, PinyinCorrectionKind::FuzzySound, FUZZY_SOUND_COST);
            }
        }
    }
}

fn generate_transpositions(chars: &[char], out: &mut ProposalCollector) {
    for index in 0..chars.len().saturating_sub(1) {
        let a = chars[index];
        let b = chars[index + 1];
        if a == b || !a.is_ascii_alphabetic() || !b.is_ascii_alphabetic() {
            continue;
        }
        let mut variant = chars.to_vec();
        variant.swap(index, index + 1);
        let corrected: String = variant.into_iter().collect();
        out.push(
            corrected,
            PinyinCorrectionKind::Transposition,
            TRANSPOSITION_COST,
        );
    }
}

fn generate_adjacent_replacements(chars: &[char], out: &mut ProposalCollector) {
    for (index, key) in chars.iter().enumerate() {
        for neighbor in qwerty_neighbors(*key) {
            if neighbor == key {
                continue;
            }
            let mut variant = chars.to_vec();
            variant[index] = *neighbor;
            let corrected: String = variant.into_iter().collect();
            out.push(
                corrected,
                PinyinCorrectionKind::AdjacentReplacement,
                ADJACENT_REPLACEMENT_COST,
            );
        }
    }
}

fn generate_missing_letters(chars: &[char], out: &mut ProposalCollector) {
    for &letter in MISSING_LETTER_PRIORITY {
        for gap in 0..=chars.len() {
            let mut variant = Vec::with_capacity(chars.len() + 1);
            variant.extend_from_slice(&chars[..gap]);
            variant.push(letter);
            variant.extend_from_slice(&chars[gap..]);
            let corrected: String = variant.into_iter().collect();
            out.push(
                corrected,
                PinyinCorrectionKind::MissingLetter,
                MISSING_LETTER_COST,
            );
            if out.kind_counts[ProposalCollector::kind_slot(PinyinCorrectionKind::MissingLetter)]
                >= ProposalCollector::kind_limit(PinyinCorrectionKind::MissingLetter)
            {
                return;
            }
        }
    }
}

/// Generates pinyin correction proposals for `raw_pinyin` (plan §7.1).
///
/// Only ASCII pinyin letters participate; separators/spaces are stripped for
/// the correction query. The output is bounded by [`MAX_PINYIN_CORRECTIONS`]
/// and never contains the original string.
pub fn propose_pinyin_corrections(raw_pinyin: &str) -> Vec<PinyinCorrection> {
    let normalized: String = raw_pinyin
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if normalized.is_empty() {
        return Vec::new();
    }
    let chars: Vec<char> = normalized.chars().collect();
    let mut out = ProposalCollector::new(normalized);
    generate_fuzzy(&chars, &mut out);
    generate_transpositions(&chars, &mut out);
    generate_adjacent_replacements(&chars, &mut out);
    generate_missing_letters(&chars, &mut out);
    out.proposals.sort_by(|a, b| {
        a.edit_cost
            .total_cmp(&b.edit_cost)
            .then_with(|| a.corrected.cmp(&b.corrected))
    });
    out.proposals.truncate(MAX_PINYIN_CORRECTIONS);
    out.proposals
}

fn raw_key_char(raw_key: u8) -> Option<char> {
    if raw_key.is_ascii_alphanumeric() {
        Some((raw_key as char).to_ascii_lowercase())
    } else {
        None
    }
}

fn touch_sample_is_valid(sample: &TouchSample) -> bool {
    sample.x.is_finite()
        && sample.y.is_finite()
        && sample.key_width.is_finite()
        && sample.key_width > 0.0
        && sample.key_height.is_finite()
        && sample.key_height > 0.0
        && sample.quality.is_finite()
        && sample.quality >= MIN_TOUCH_QUALITY
        && raw_key_char(sample.raw_key).is_some()
}

fn touch_key_string(samples: &[TouchSample]) -> String {
    samples
        .iter()
        .filter(|sample| touch_sample_is_valid(sample))
        .filter_map(|sample| raw_key_char(sample.raw_key))
        .collect()
}

fn axis_edge_proximity(value: f32, size: f32) -> f32 {
    if !(size > 0.0) || !value.is_finite() {
        return 0.0;
    }
    let t = (value / size).rem_euclid(1.0);
    ((t - 0.5).abs() * 2.0).clamp(0.0, 1.0)
}

fn touch_edge_proximity(sample: &TouchSample) -> f32 {
    let x = axis_edge_proximity(sample.x, sample.key_width);
    let y = axis_edge_proximity(sample.y, sample.key_height);
    (0.5 * (x + y)).clamp(0.0, 1.0)
}

fn touch_neighbor_cost(sample: &TouchSample, rank: usize) -> f32 {
    let quality = sanitize_quality(sample.quality);
    // Low-quality taps make a neighbor correction more plausible (lower cost);
    // a confident, centered tap makes it expensive.
    let base = TOUCH_BASE_COST + quality * (1.0 - TOUCH_BASE_COST);
    let edge = touch_edge_proximity(sample);
    let adjusted = base * (1.0 - 0.35 * edge);
    (adjusted + TOUCH_NEIGHBOR_STEP * rank as f32).clamp(0.0, 2.0)
}

/// Generates touch correction proposals for `samples` (plan §7.1, §7.3).
///
/// Each valid sample contributes one key; invalid/low-quality samples are
/// skipped. Single-key neighbor replacements are produced first and a
/// bounded number of two-key sequence corrections are added. Output is
/// bounded by [`MAX_TOUCH_CORRECTIONS`] and never contains the original key
/// sequence.
pub fn propose_touch_corrections(samples: &[TouchSample]) -> Vec<TouchCorrection> {
    let keys = touch_key_string(samples);
    if keys.is_empty() {
        return Vec::new();
    }
    let chars: Vec<char> = keys.chars().collect();
    let valid_samples: Vec<&TouchSample> = samples
        .iter()
        .filter(|sample| touch_sample_is_valid(sample))
        .collect();
    if valid_samples.len() != chars.len() {
        return Vec::new();
    }

    let mut seen: HashSet<String> = HashSet::new();
    let mut singles: Vec<TouchCorrection> = Vec::new();
    for (index, key) in chars.iter().enumerate() {
        let sample = valid_samples[index];
        for (rank, neighbor) in qwerty_neighbors(*key).iter().enumerate() {
            if neighbor == key {
                continue;
            }
            let mut variant = chars.clone();
            variant[index] = *neighbor;
            let corrected: String = variant.into_iter().collect();
            if corrected == keys || !seen.insert(corrected.clone()) {
                continue;
            }
            singles.push(TouchCorrection {
                corrected,
                kind: TouchCorrectionKind::NeighborKey,
                touch_cost: touch_neighbor_cost(sample, rank),
                key_index: index,
                original_key: *key,
                replacement: *neighbor,
            });
        }
    }
    singles.sort_by(|a, b| {
        a.touch_cost
            .total_cmp(&b.touch_cost)
            .then_with(|| a.corrected.cmp(&b.corrected))
    });
    singles.truncate(MAX_TOUCH_CORRECTIONS);

    let mut pairs: Vec<TouchCorrection> = Vec::new();
    if chars.len() >= 2 {
        let mut pair_seen: HashSet<String> = HashSet::new();
        'outer: for (i, first) in singles.iter().enumerate() {
            for second in singles.iter().skip(i + 1) {
                if first.key_index == second.key_index {
                    continue;
                }
                let (low, high) = if first.key_index < second.key_index {
                    (first, second)
                } else {
                    (second, first)
                };
                let mut variant = chars.clone();
                variant[low.key_index] = low.replacement;
                variant[high.key_index] = high.replacement;
                let corrected: String = variant.into_iter().collect();
                if corrected == keys || !pair_seen.insert(corrected.clone()) {
                    continue;
                }
                let cost =
                    (low.touch_cost + high.touch_cost + TOUCH_SEQUENCE_PENALTY).clamp(0.0, 2.0);
                pairs.push(TouchCorrection {
                    corrected,
                    kind: TouchCorrectionKind::TouchSequence,
                    touch_cost: cost,
                    key_index: low.key_index,
                    original_key: low.original_key,
                    replacement: low.replacement,
                });
                if pairs.len() >= 2 {
                    break 'outer;
                }
            }
        }
    }
    pairs.sort_by(|a, b| {
        a.touch_cost
            .total_cmp(&b.touch_cost)
            .then_with(|| a.corrected.cmp(&b.corrected))
    });

    let reserved_pairs = pairs.len().min(2);
    let max_singles = MAX_TOUCH_CORRECTIONS.saturating_sub(reserved_pairs);
    let mut selected: Vec<TouchCorrection> = Vec::new();
    selected.extend(singles.iter().take(max_singles).cloned());
    selected.extend(pairs.iter().take(reserved_pairs).cloned());
    if selected.len() < MAX_TOUCH_CORRECTIONS {
        for single in singles.iter().skip(max_singles) {
            if selected.len() >= MAX_TOUCH_CORRECTIONS {
                break;
            }
            selected.push(single.clone());
        }
    }
    if selected.len() < MAX_TOUCH_CORRECTIONS {
        for pair in pairs.iter().skip(reserved_pairs) {
            if selected.len() >= MAX_TOUCH_CORRECTIONS {
                break;
            }
            selected.push(pair.clone());
        }
    }
    selected.sort_by(|a, b| {
        a.touch_cost
            .total_cmp(&b.touch_cost)
            .then_with(|| a.corrected.cmp(&b.corrected))
    });
    selected.truncate(MAX_TOUCH_CORRECTIONS);
    selected
}

fn raw_candidate(id: u64, raw_input: &str) -> Candidate {
    let mut candidate = Candidate::new(
        CandidateId(id),
        raw_input,
        CandidateSource::RawPinyin,
        InputRange::new(0, char_len(raw_input)),
    );
    candidate.raw_score = 1.0;
    candidate.edit_cost = 0.0;
    candidate.touch_cost = 0.0;
    candidate.protected = true;
    candidate
}

/// Request passed to [`run_correction`].
#[derive(Clone, Debug, PartialEq)]
pub struct CorrectionRequest<'a> {
    /// Original raw input; always materialized as the first candidate.
    pub raw_input: &'a str,
    /// Optional pinyin string for the pinyin path (defaults to `raw_input`).
    pub pinyin_input: Option<&'a str>,
    /// Touch samples for the independent touch path.
    pub touch_samples: &'a [TouchSample],
    /// Field / user safety policy.
    pub policy: CorrectionPolicy,
    /// First candidate id used for generated candidates.
    pub id_start: u64,
}

impl<'a> CorrectionRequest<'a> {
    /// Creates a request with raw input and policy only.
    pub fn new(raw_input: &'a str, policy: CorrectionPolicy) -> Self {
        Self {
            raw_input,
            pinyin_input: None,
            touch_samples: &[],
            policy,
            id_start: 1,
        }
    }

    /// Overrides the pinyin string fed to the pinyin path.
    pub fn with_pinyin_input(mut self, pinyin_input: &'a str) -> Self {
        self.pinyin_input = Some(pinyin_input);
        self
    }

    /// Attaches touch samples for the touch path.
    pub fn with_touch_samples(mut self, touch_samples: &'a [TouchSample]) -> Self {
        self.touch_samples = touch_samples;
        self
    }

    /// Sets the first candidate id.
    pub fn with_id_start(mut self, id_start: u64) -> Self {
        self.id_start = id_start;
        self
    }
}

/// Result of running the two independent correction paths and merging at the
/// candidate layer.
#[derive(Clone, Debug, PartialEq)]
pub struct CorrectionOutcome {
    /// Evaluated §7.2 safety boundary.
    pub safety: CorrectionSafety,
    /// Original input candidate (always present, `protected == true`).
    pub raw_candidate: Candidate,
    /// Pinyin-path candidates (source `PinyinCorrection`).
    pub pinyin: Vec<Candidate>,
    /// Touch-path candidates (source `TouchCorrection`).
    pub touch: Vec<Candidate>,
    /// Merged candidates: raw candidate first, then pinyin path, then touch path.
    pub candidates: Vec<Candidate>,
}

/// Merges independently produced pinyin and touch candidates at the candidate
/// layer, always keeping the raw candidate first.
pub fn merge_correction_paths(
    raw_candidate: Candidate,
    pinyin_candidates: Vec<Candidate>,
    touch_candidates: Vec<Candidate>,
) -> Vec<Candidate> {
    let mut merged = Vec::with_capacity(1 + pinyin_candidates.len() + touch_candidates.len());
    merged.push(raw_candidate);
    merged.extend(pinyin_candidates);
    merged.extend(touch_candidates);
    merged
}

/// Runs both independent correction paths under the §7.2 safety boundary.
///
/// When correction is blocked, both correction paths are skipped and only
/// the raw candidate is returned. When allowed, pinyin and touch paths are
/// evaluated independently and merged at the candidate layer; the raw
/// candidate is always first and remains selectable.
pub fn run_correction(request: &CorrectionRequest<'_>) -> CorrectionOutcome {
    let safety = request.policy.safety();
    let raw = raw_candidate(request.id_start, request.raw_input);
    let mut pinyin = Vec::new();
    let mut touch = Vec::new();
    let mut next_id = request.id_start.saturating_add(1);

    if safety.allowed {
        let pinyin_input = request.pinyin_input.unwrap_or(request.raw_input);
        let pinyin_len = if char_len(request.raw_input) > 0 {
            char_len(request.raw_input)
        } else {
            char_len(pinyin_input)
        };
        for proposal in propose_pinyin_corrections(pinyin_input) {
            let mut candidate = Candidate::new(
                CandidateId(next_id),
                proposal.corrected,
                CandidateSource::PinyinCorrection,
                InputRange::new(0, pinyin_len),
            );
            candidate.raw_score = 1.0 / (1.0 + proposal.edit_cost);
            candidate.edit_cost = proposal.edit_cost;
            candidate.touch_cost = 0.0;
            candidate.protected = false;
            pinyin.push(candidate);
            next_id = next_id.saturating_add(1);
        }

        let touch_len = char_len(&touch_key_string(request.touch_samples));
        for proposal in propose_touch_corrections(request.touch_samples) {
            let mut candidate = Candidate::new(
                CandidateId(next_id),
                proposal.corrected,
                CandidateSource::TouchCorrection,
                InputRange::new(0, touch_len),
            );
            candidate.raw_score = 1.0 / (1.0 + proposal.touch_cost);
            candidate.edit_cost = 0.0;
            candidate.touch_cost = proposal.touch_cost;
            candidate.protected = false;
            touch.push(candidate);
            next_id = next_id.saturating_add(1);
        }
    }

    let candidates = merge_correction_paths(raw.clone(), pinyin.clone(), touch.clone());
    CorrectionOutcome {
        safety,
        raw_candidate: raw,
        pinyin,
        touch,
        candidates,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::TouchSample;

    fn sample(key: char, quality: f32) -> TouchSample {
        TouchSample {
            x: 0.5,
            y: 0.5,
            key_width: 1.0,
            key_height: 1.0,
            raw_key: key as u8,
            layout_id: 7,
            timestamp_ms: 100,
            quality,
        }
    }

    #[test]
    fn pinyin_path_produces_four_error_kinds_without_original() {
        // transposition, fuzzy sound, adjacent replacement and missing letter
        let proposals = propose_pinyin_corrections("niho");
        assert!(proposals.len() <= MAX_PINYIN_CORRECTIONS);
        assert!(proposals.iter().all(|p| p.corrected != "niho"));
        assert!(proposals
            .iter()
            .any(|p| p.kind == PinyinCorrectionKind::Transposition));
        assert!(proposals
            .iter()
            .any(|p| p.kind == PinyinCorrectionKind::AdjacentReplacement));
        assert!(proposals
            .iter()
            .any(|p| p.corrected == "nihao" && p.kind == PinyinCorrectionKind::MissingLetter));
    }

    #[test]
    fn pinyin_fuzzy_sounds_cover_zh_z_ch_c_sh_s_and_an_ang() {
        let zong = propose_pinyin_corrections("zong");
        assert!(zong
            .iter()
            .any(|p| p.corrected == "zhong" && p.kind == PinyinCorrectionKind::FuzzySound));

        let zhong = propose_pinyin_corrections("zhong");
        assert!(zhong
            .iter()
            .any(|p| p.corrected == "zong" && p.kind == PinyinCorrectionKind::FuzzySound));

        let si = propose_pinyin_corrections("si");
        assert!(si
            .iter()
            .any(|p| p.corrected == "shi" && p.kind == PinyinCorrectionKind::FuzzySound));

        let ang = propose_pinyin_corrections("ang");
        assert!(ang
            .iter()
            .any(|p| p.corrected == "an" && p.kind == PinyinCorrectionKind::FuzzySound));
    }

    #[test]
    fn pinyin_path_is_bounded_and_handles_empty_or_symbols() {
        assert!(propose_pinyin_corrections("").is_empty());
        assert!(propose_pinyin_corrections("123 !@#").is_empty());
        let long = propose_pinyin_corrections("zhongguorenmin");
        assert!(long.len() <= MAX_PINYIN_CORRECTIONS);
        let mut seen = HashSet::new();
        for proposal in &long {
            assert!(seen.insert(proposal.corrected.clone()));
        }
    }

    #[test]
    fn pinyin_path_strips_separators_and_lowercases() {
        let proposals = propose_pinyin_corrections("Ni Hao");
        assert!(!proposals.is_empty());
        assert!(proposals
            .iter()
            .all(|p| p.corrected.chars().all(|c| c.is_ascii_lowercase())));
    }

    #[test]
    fn touch_path_produces_neighbor_and_sequence_candidates() {
        let samples = [sample('n', 0.7), sample('j', 0.6)];
        let proposals = propose_touch_corrections(&samples);
        assert!(!proposals.is_empty());
        assert!(proposals.len() <= MAX_TOUCH_CORRECTIONS);
        assert!(proposals
            .iter()
            .any(|p| p.kind == TouchCorrectionKind::NeighborKey));
        assert!(proposals
            .iter()
            .any(|p| p.kind == TouchCorrectionKind::TouchSequence));
        assert!(proposals.iter().all(|p| p.corrected != "nj"));
        assert!(proposals.iter().any(|p| p.corrected.chars().count() == 2));
    }

    #[test]
    fn touch_cost_is_lower_for_low_quality_and_skips_invalid_samples() {
        let low = [sample('s', 0.25)];
        let high = [sample('s', 0.95)];
        let low_cost = propose_touch_corrections(&low)[0].touch_cost;
        let high_cost = propose_touch_corrections(&high)[0].touch_cost;
        assert!(low_cost < high_cost);

        let mut bad = sample('s', 0.5);
        bad.quality = 0.01;
        assert!(propose_touch_corrections(&[bad]).is_empty());

        let mut zero = sample('s', 0.5);
        zero.key_width = 0.0;
        assert!(propose_touch_corrections(&[zero]).is_empty());
    }

    #[test]
    fn safety_blocks_protected_fields_user_disabled_and_sensitive_context() {
        for (field, expected) in [
            (FieldKind::Password, CorrectionBlockReason::Password),
            (FieldKind::Url, CorrectionBlockReason::Url),
            (FieldKind::Email, CorrectionBlockReason::Email),
            (FieldKind::Code, CorrectionBlockReason::Code),
            (FieldKind::Unknown, CorrectionBlockReason::UnknownField),
        ] {
            let safety = evaluate_correction_safety(field, true, "");
            assert!(!safety.allowed);
            assert_eq!(safety.reason, Some(expected));
        }

        let disabled = evaluate_correction_safety(FieldKind::Normal, false, "");
        assert!(!disabled.allowed);
        assert_eq!(disabled.reason, Some(CorrectionBlockReason::UserDisabled));

        let url = evaluate_correction_safety(FieldKind::Normal, true, "看这个 https://a.b/c");
        assert_eq!(url.reason, Some(CorrectionBlockReason::DetectedUrl));
        let email = evaluate_correction_safety(FieldKind::Normal, true, "mail me a@b.com");
        assert_eq!(email.reason, Some(CorrectionBlockReason::DetectedEmail));
        let code = evaluate_correction_safety(FieldKind::Normal, true, "fn main() {}");
        assert_eq!(code.reason, Some(CorrectionBlockReason::DetectedCode));

        assert!(evaluate_correction_safety(FieldKind::Normal, true, "今天天气不错").allowed);
    }

    #[test]
    fn blocked_policy_returns_only_raw_candidate() {
        let policy = CorrectionPolicy::new(FieldKind::Password, true);
        let samples = [sample('n', 0.5)];
        let request = CorrectionRequest::new("nihao", policy)
            .with_touch_samples(&samples)
            .with_id_start(10);
        let outcome = run_correction(&request);
        assert!(!outcome.safety.allowed);
        assert_eq!(outcome.raw_candidate.id, CandidateId(10));
        assert_eq!(outcome.raw_candidate.text, "nihao");
        assert!(outcome.raw_candidate.protected);
        assert!(outcome.pinyin.is_empty());
        assert!(outcome.touch.is_empty());
        assert_eq!(outcome.candidates.len(), 1);
        assert_eq!(outcome.candidates[0].id, CandidateId(10));
    }

    #[test]
    fn allowed_policy_keeps_raw_first_and_merges_both_independent_paths() {
        let policy = CorrectionPolicy::normal();
        let samples = [sample('n', 0.5), sample('h', 0.5)];
        let request = CorrectionRequest::new("niho", policy)
            .with_touch_samples(&samples)
            .with_id_start(100);
        let outcome = run_correction(&request);
        assert!(outcome.safety.allowed);
        assert_eq!(outcome.raw_candidate.source, CandidateSource::RawPinyin);
        assert!(outcome.raw_candidate.protected);
        assert_eq!(outcome.candidates[0].id, CandidateId(100));
        assert_eq!(outcome.candidates[0].source, CandidateSource::RawPinyin);

        assert!(!outcome.pinyin.is_empty());
        assert!(outcome
            .pinyin
            .iter()
            .all(|c| c.source == CandidateSource::PinyinCorrection));
        assert!(outcome
            .pinyin
            .iter()
            .all(|c| c.edit_cost > 0.0 && c.touch_cost == 0.0));

        assert!(!outcome.touch.is_empty());
        assert!(outcome
            .touch
            .iter()
            .all(|c| c.source == CandidateSource::TouchCorrection));
        assert!(outcome
            .touch
            .iter()
            .all(|c| c.touch_cost > 0.0 && c.edit_cost == 0.0));

        assert_eq!(
            outcome.candidates.len(),
            1 + outcome.pinyin.len() + outcome.touch.len()
        );
        assert_eq!(
            &outcome.candidates[1..1 + outcome.pinyin.len()],
            &outcome.pinyin[..]
        );
        assert_eq!(
            &outcome.candidates[1 + outcome.pinyin.len()..],
            &outcome.touch[..]
        );
    }

    #[test]
    fn same_text_from_pinyin_and_touch_remains_distinct_at_candidate_layer() {
        let yin = Candidate::new(
            CandidateId(2),
            "ni",
            CandidateSource::PinyinCorrection,
            InputRange::new(0, 2),
        );
        let chu = Candidate::new(
            CandidateId(3),
            "ni",
            CandidateSource::TouchCorrection,
            InputRange::new(0, 2),
        );
        let raw = raw_candidate(1, "ni");
        let merged = merge_correction_paths(raw, vec![yin], vec![chu]);
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0].source, CandidateSource::RawPinyin);
        assert_eq!(merged[1].source, CandidateSource::PinyinCorrection);
        assert_eq!(merged[2].source, CandidateSource::TouchCorrection);
    }

    #[test]
    fn raw_candidate_is_preserved_even_without_any_correction_inputs() {
        let request = CorrectionRequest::new("", CorrectionPolicy::normal());
        let outcome = run_correction(&request);
        assert!(outcome.safety.allowed);
        assert!(outcome.pinyin.is_empty());
        assert!(outcome.touch.is_empty());
        assert_eq!(outcome.candidates.len(), 1);
        assert_eq!(outcome.candidates[0].source, CandidateSource::RawPinyin);
        assert!(outcome.candidates[0].protected);
    }
}

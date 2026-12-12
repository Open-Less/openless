//! OL-RANK-32 v1. Numeric inference only; std only, no Rime/userdb/file I/O.
//! Models must come from independently licensed training, never vendor resources.
use std::sync::Arc;

pub const SCHEMA_ID: u32 = 1;
pub const PERSONAL: u32 =
    (1 << 18) | (1 << 19) | (1 << 20) | (1 << 21) | (1 << 24) | (1 << 25) | (1 << 31);
pub const POLICY: u32 = (1 << 22) | (1 << 23);
pub const BASE: u32 = !(PERSONAL | POLICY);
pub const NAMES: [&str; 32] = [
    "origin_rr",
    "public_logfreq",
    "public_oov_ratio",
    "scalar_len",
    "raw_coverage",
    "exact_full",
    "whole_phrase",
    "segment_parts",
    "char3_mean",
    "char3_context_gain",
    "char3_backoff",
    "edit_cost",
    "physical_cost",
    "repair_ops",
    "abbrev_ratio",
    "completion_ratio",
    "initial_hit_ratio",
    "valid_pinyin_path",
    "user_freq30",
    "user_exact30",
    "user_context14",
    "user_recency7",
    "reject_reading7",
    "reject_context3",
    "user_phrase_match",
    "contact_match",
    "english_word",
    "mixed_script",
    "case_compatible",
    "literal_match",
    "field_compatible",
    "personal_support",
];
const RANGES: [(f32, f32); 32] = [
    (0., 1.),
    (0., 16.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (-24., 0.),
    (-8., 8.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
    (0., 1.),
];
#[derive(Clone, Copy, Debug, Default)]
pub struct Row {
    x: [f32; 32],
    present: u32,
}
impl Row {
    /// Values are already transformed according to the named schema (not raw counts).
    /// Non-finite observations become missing, never an observed zero.
    pub fn set(&mut self, feature: usize, value: f32) {
        if feature >= 32 {
            return;
        }
        if value.is_finite() {
            self.x[feature] = value.clamp(RANGES[feature].0, RANGES[feature].1);
            self.present |= 1 << feature;
        } else {
            self.present &= !(1 << feature);
            self.x[feature] = 0.;
        }
    }
    pub fn get(&self, feature: usize) -> Option<f32> {
        (feature < 32 && self.present & (1 << feature) != 0).then(|| self.x[feature])
    }
    pub fn mask(&self) -> u32 {
        self.present
    }
    pub fn clear_personal(&mut self) {
        self.present &= !(PERSONAL | POLICY);
        for i in [18, 19, 20, 21, 22, 23, 24, 25, 31] {
            self.x[i] = 0.;
        }
    }
    pub fn neutral() -> Self {
        Self {
            x: [0.; 32],
            present: PERSONAL,
        }
    }
    /// Only facts available without decoding metadata. Unknown paths/LM/frequency STAY missing.
    pub fn candidate(text: &str, original_rime_rank: Option<usize>) -> Self {
        let mut r = Self::default();
        if let Some(rank) = original_rime_rank {
            r.set(0, 1. / (1. + rank as f32));
        }
        r.set(3, text.chars().take(33).count().min(32) as f32 / 32.);
        let mut han = false;
        let mut ascii = false;
        for c in text.chars().take(64) {
            han |= matches!(c as u32, 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0x20000..=0x323af);
            ascii |= c.is_ascii_alphabetic();
        }
        r.set(27, (han && ascii) as u8 as f32);
        r
    }
}

/// Trusted adapter facts, never inferred from Rime comments/quality or candidate text.
/// Counts are pre-event decayed counts; log probabilities are natural log, not log10.
#[derive(Default, Clone, Copy)]
pub struct Evidence {
    pub origin_rank: Option<usize>,
    pub public_count_per_million: Option<f32>,
    pub public_oov_ratio: Option<f32>,
    pub consumed_and_segment_bytes: Option<(u32, u32)>,
    pub exact_full: Option<bool>,
    pub whole_phrase: Option<bool>,
    pub segment_parts: Option<u32>,
    pub char3_sum: Option<f32>,
    pub char3_context_gain_sum: Option<f32>,
    pub char3_backoff: Option<f32>,
    pub edit_cost: Option<f32>,
    pub physical_distance: Option<f32>,
    pub repair_ops: Option<u32>,
    pub abbrev_ratio: Option<f32>,
    pub completion_ratio: Option<f32>,
    pub initial_hit_ratio: Option<f32>,
    pub valid_pinyin_path: Option<bool>,
    pub user_count30: Option<f32>,
    pub user_exact30: Option<f32>,
    pub user_context14: Option<f32>,
    pub user_recency7: Option<f32>,
    pub reject_reading7: Option<f32>,
    pub reject_context3: Option<f32>,
    pub user_phrase_match: Option<bool>,
    pub contact_match: Option<bool>,
    pub english_word: Option<bool>,
    pub case_compatible: Option<bool>,
    pub literal_match: Option<bool>,
    pub field_compatible: Option<bool>,
    pub support_days30: Option<u32>,
}
impl Row {
    pub fn extract(text: &str, e: &Evidence, personal_allowed: bool) -> Self {
        let mut r = Self::candidate(text, e.origin_rank);
        let scalar_n = text.chars().take(64).count().max(1) as f32;
        let log_count = |v: f32, cap: f32| {
            if v.is_finite() {
                v.clamp(0., cap).ln_1p() / cap.ln_1p()
            } else {
                f32::NAN
            }
        };
        let bool_value = |v: Option<bool>| v.map(|v| u8::from(v) as f32);
        let coverage = e
            .consumed_and_segment_bytes
            .filter(|(_, total)| *total > 0)
            .map(|(part, total)| part as f32 / total as f32);
        for (f, v) in [
            (
                1,
                e.public_count_per_million.map(|v| {
                    if v.is_finite() {
                        v.max(0.).ln_1p()
                    } else {
                        f32::NAN
                    }
                }),
            ),
            (2, e.public_oov_ratio),
            (4, coverage),
            (5, bool_value(e.exact_full)),
            (6, bool_value(e.whole_phrase)),
            (7, e.segment_parts.map(|v| v.min(8) as f32 / 8.)),
            (8, e.char3_sum.map(|v| v / scalar_n)),
            (9, e.char3_context_gain_sum.map(|v| v / scalar_n)),
            (10, e.char3_backoff),
            (11, e.edit_cost.map(|v| v / 8.)),
            (12, e.physical_distance.map(|v| v / 4.)),
            (13, e.repair_ops.map(|v| v.min(4) as f32 / 4.)),
            (14, e.abbrev_ratio),
            (15, e.completion_ratio),
            (16, e.initial_hit_ratio),
            (17, bool_value(e.valid_pinyin_path)),
            (26, bool_value(e.english_word)),
            (28, bool_value(e.case_compatible)),
            (29, bool_value(e.literal_match)),
            (30, bool_value(e.field_compatible)),
        ] {
            if let Some(v) = v {
                r.set(f, v);
            }
        }
        if personal_allowed {
            for (f, v) in [
                (18, e.user_count30.map(|v| log_count(v, 256.))),
                (19, e.user_exact30.map(|v| log_count(v, 256.))),
                (20, e.user_context14.map(|v| log_count(v, 64.))),
                (21, e.user_recency7),
                (22, e.reject_reading7.map(|v| log_count(v, 8.))),
                (23, e.reject_context3.map(|v| log_count(v, 8.))),
                (24, bool_value(e.user_phrase_match)),
                (25, bool_value(e.contact_match)),
                (31, e.support_days30.map(|v| v.min(4) as f32 / 4.)),
            ] {
                if let Some(v) = v {
                    r.set(f, v);
                }
            }
        }
        r
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Node16 {
    feature: u8,
    flags: u8,
    left: u16,
    right: u16,
    reserved: u16,
    threshold: f32,
    value: f32,
}
#[derive(Debug)]
struct Tree {
    start: usize,
    len: usize,
    depth: u8,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadError {
    Header,
    Size,
    Crc,
    Schema,
    Directory,
    Node,
    Graph,
    Feature,
    Overflow,
}
#[derive(Debug)]
pub struct Model {
    artifact_sha256: String,
    trees: Vec<Tree>,
    nodes: Vec<Node16>,
    base_count: usize,
    bias: [f32; 2],
    inv_scale: f32,
    neutral: f32,
}
fn u16le(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn u32le(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}
fn f32le(b: &[u8], i: usize) -> f32 {
    f32::from_bits(u32le(b, i))
}
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut c = !0u32;
    for b in bytes {
        c ^= u32::from(*b);
        for _ in 0..8 {
            c = (c >> 1) ^ (0xedb88320u32 & 0u32.wrapping_sub(c & 1));
        }
    }
    !c
}
impl Model {
    pub fn load(b: &[u8]) -> Result<Self, LoadError> {
        use LoadError::*;
        if b.len() < 64 || b.len() > 300_000 {
            return Err(Size);
        }
        if &b[..4] != b"OLRT"
            || u16le(b, 4) != 1
            || u16le(b, 6) != 64
            || b[23] != 0
            || b[56..64] != [0; 8]
        {
            return Err(Header);
        }
        if u32le(b, 8) as usize != b.len() {
            return Err(Size);
        }
        if u32le(b, 12) != SCHEMA_ID || u16le(b, 16) != 32 {
            return Err(Schema);
        }
        let mut header = [0u8; 64];
        header.copy_from_slice(&b[..64]);
        header[52..56].fill(0);
        if crc32(&header) != u32le(b, 52) || crc32(&b[64..]) != u32le(b, 48) {
            return Err(Crc);
        }
        let base = u16le(b, 18) as usize;
        let user = u16le(b, 20) as usize;
        let count = base + user;
        let total = u32le(b, 24) as usize;
        let off = u32le(b, 32) as usize;
        if base == 0 || count > 192 || b[22] > 5 || u32le(b, 28) != 64 || total > count * 63 {
            return Err(Directory);
        }
        let dir_end = 64 + count * 8;
        let expected_off = (dir_end + 15) & !15;
        if off != expected_off
            || off > b.len()
            || b[dir_end..off].iter().any(|x| *x != 0)
            || off.checked_add(total.checked_mul(16).ok_or(Size)?) != Some(b.len())
        {
            return Err(Size);
        }
        let bias = [f32le(b, 36), f32le(b, 40)];
        let scale = f32le(b, 44);
        if bias.iter().any(|v| !v.is_finite())
            || !scale.is_finite()
            || scale <= 0.
            || !(1. / scale).is_finite()
        {
            return Err(Overflow);
        }
        use sha2::Digest;
        let mut m = Self {
            artifact_sha256: hex::encode(sha2::Sha256::digest(b)),
            trees: Vec::with_capacity(count),
            nodes: Vec::with_capacity(total),
            base_count: base,
            bias,
            inv_scale: 1. / scale,
            neutral: 0.,
        };
        for i in 0..total {
            let p = off + i * 16;
            let n = Node16 {
                feature: b[p],
                flags: b[p + 1],
                left: u16le(b, p + 2),
                right: u16le(b, p + 4),
                reserved: u16le(b, p + 6),
                threshold: f32le(b, p + 8),
                value: f32le(b, p + 12),
            };
            if n.flags & !3 != 0
                || n.reserved != 0
                || !n.threshold.is_finite()
                || !n.value.is_finite()
            {
                return Err(Node);
            }
            if n.flags & 1 != 0 {
                if n.feature != 255
                    || n.flags != 1
                    || n.left != 0
                    || n.right != 0
                    || n.threshold != 0.
                {
                    return Err(Node);
                }
            } else if n.feature >= 32 || n.value != 0. {
                return Err(Node);
            }
            m.nodes.push(n);
        }
        let mut next = 0;
        let mut bounds = [bias[0].abs() as f64, bias[1].abs() as f64];
        let mut max_depth = 0;
        for i in 0..count {
            let p = 64 + i * 8;
            let start = u32le(b, p) as usize;
            let len = u16le(b, p + 4) as usize;
            let head = usize::from(i >= base);
            let depth = b[p + 7];
            if start != next
                || len == 0
                || len > 63
                || start.checked_add(len).is_none_or(|end| end > total)
                || b[p + 6] as usize != head
                || depth > b[22]
            {
                return Err(Directory);
            }
            let mut seen = [false; 63];
            let mut actual = 0;
            let mut leaf_bound = 0f32;
            // Recursive graph validation carries independent bounds and traversal state.
            #[allow(clippy::too_many_arguments)]
            fn visit(
                m: &Model,
                start: usize,
                len: usize,
                j: usize,
                d: u8,
                seen: &mut [bool; 63],
                actual: &mut u8,
                bound: &mut f32,
                allowed: u32,
            ) -> Result<(), LoadError> {
                if j >= len || d > 5 || seen[j] {
                    return Err(LoadError::Graph);
                }
                seen[j] = true;
                *actual = (*actual).max(d);
                let n = m.nodes[start + j];
                if n.flags & 1 != 0 {
                    *bound = (*bound).max(n.value.abs());
                    return Ok(());
                }
                if allowed & (1 << n.feature) == 0 {
                    return Err(LoadError::Feature);
                }
                visit(
                    m,
                    start,
                    len,
                    n.left as usize,
                    d + 1,
                    seen,
                    actual,
                    bound,
                    allowed,
                )?;
                visit(
                    m,
                    start,
                    len,
                    n.right as usize,
                    d + 1,
                    seen,
                    actual,
                    bound,
                    allowed,
                )
            }
            visit(
                &m,
                start,
                len,
                0,
                0,
                &mut seen,
                &mut actual,
                &mut leaf_bound,
                if head == 0 { BASE } else { PERSONAL },
            )?;
            if seen[..len].iter().any(|s| !s) || actual != depth {
                return Err(Graph);
            }
            bounds[head] += leaf_bound as f64;
            max_depth = max_depth.max(depth);
            m.trees.push(Tree { start, len, depth });
            next += len;
        }
        if next != total || max_depth != b[22] {
            return Err(Directory);
        }
        // Bound raw accumulation, neutral subtraction, scaled fusion, and all intermediates.
        let safe = f32::MAX as f64 / 8.;
        if bounds
            .iter()
            .any(|v| *v > safe || *v * m.inv_scale as f64 > safe)
        {
            return Err(Overflow);
        }
        m.neutral = m.sum(&Row::neutral(), true).ok_or(Overflow)?;
        Ok(m)
    }
    fn tree(&self, t: &Tree, r: &Row) -> Option<f32> {
        #[cfg(test)]
        TREE_EVALUATIONS.with(|n| n.set(n.get() + 1));
        let mut local = 0;
        for _ in 0..=t.depth {
            if local >= t.len {
                return None;
            }
            let n = self.nodes.get(t.start + local)?;
            if n.flags & 1 != 0 {
                return Some(n.value);
            }
            let left = r
                .get(n.feature as usize)
                .map_or(n.flags & 2 != 0, |v| v <= n.threshold);
            local = if left { n.left } else { n.right } as usize;
        }
        None
    }
    fn sum(&self, r: &Row, personal: bool) -> Option<f32> {
        let range = if personal {
            self.base_count..self.trees.len()
        } else {
            0..self.base_count
        };
        let mut s = self.bias[usize::from(personal)];
        for i in range {
            s += self.tree(&self.trees[i], r)?;
        }
        s.is_finite().then_some(s)
    }
    pub fn tree_counts(&self) -> (usize, usize) {
        (self.base_count, self.trees.len() - self.base_count)
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Score {
    pub base: f32,
    pub personal: f32,
    pub rejection: f32,
    pub total: f32,
}
pub fn score(model: Option<&Model>, row: &Row, personal_allowed: bool) -> Option<Score> {
    let base = match model {
        Some(m) => m.sum(row, false)? * m.inv_scale,
        None => {
            // Independent deterministic fallback. Never invent missing probability/path metadata.
            row.get(0).unwrap_or(0.)
                + 0.2 * row.get(5).unwrap_or(0.)
                + 0.1 * row.get(4).unwrap_or(0.)
                - 0.15 * row.get(11).unwrap_or(0.)
                - 0.1 * row.get(15).unwrap_or(0.)
        }
    };
    let (personal, rejection) = if personal_allowed {
        let cap = 0.10 + 0.25 * row.get(31).unwrap_or(0.);
        let has_positive = [18, 19, 20, 21, 24, 25, 31]
            .iter()
            .any(|f| row.get(*f).is_some_and(|v| v > 0.));
        let delta = match model {
            Some(m)
                if has_positive
                    && row.mask() & ((1 << 18) | (1 << 19) | (1 << 21) | (1 << 31))
                        == ((1 << 18) | (1 << 19) | (1 << 21) | (1 << 31)) =>
            {
                (m.sum(row, true)? - m.neutral) * m.inv_scale
            }
            None => 0.1 * row.get(18).unwrap_or(0.),
            _ => 0.,
        };
        (
            delta.clamp(-cap, cap),
            (0.35 * row.get(22).unwrap_or(0.) + 0.25 * row.get(23).unwrap_or(0.)).min(0.5),
        )
    } else {
        (0., 0.)
    };
    let total = base + personal - rejection;
    total.is_finite().then_some(Score {
        base,
        personal,
        rejection,
        total,
    })
}
/// Immutable generation snapshots. Model rollback never touches personal statistics.
#[derive(Default)]
pub struct Models {
    active: Option<Arc<Model>>,
    previous: Option<Arc<Model>>,
    pub generation: u64,
}
impl Models {
    pub fn artifact_sha256(&self) -> Option<&str> {
        self.active.as_ref().map(|m| m.artifact_sha256.as_str())
    }
    pub fn active(&self) -> Option<&Model> {
        self.active.as_deref()
    }
    pub fn snapshot(&self) -> Option<Arc<Model>> {
        self.active.clone()
    }
    pub fn install(&mut self, bytes: &[u8]) -> Result<(), LoadError> {
        let next = Arc::new(Model::load(bytes)?);
        self.generation = self.generation.checked_add(1).ok_or(LoadError::Overflow)?;
        self.previous = self.active.replace(next);
        Ok(())
    }
    /// Cold host resource loading only. Absent files retain the previous model (or the
    /// deterministic fallback); bounded reads also defend against file-size races.
    pub fn load_file(&mut self, path: &std::path::Path) -> Result<bool, LoadError> {
        use std::io::Read;
        let file = match crate::fs_ops::open_file(path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(_) => return Err(LoadError::Header),
        };
        let mut bytes = Vec::new();
        file.take(300_001)
            .read_to_end(&mut bytes)
            .map_err(|_| LoadError::Header)?;
        self.install(&bytes)?;
        Ok(true)
    }
    pub fn rollback(&mut self) -> bool {
        if self.previous.is_none() || self.generation == u64::MAX {
            return false;
        }
        std::mem::swap(&mut self.active, &mut self.previous);
        self.generation += 1;
        true
    }
}
/// Fixed-array stable Top-20 permutation. Head coverage and trusted exact/literal guards are
/// policy, not model weights. Repair sources can never displace the first three baseline slots.
#[derive(Clone, Copy, Default)]
pub struct Guard {
    pub repair: bool,
    pub literal: bool,
    pub exact_full: bool,
    pub full: bool,
}
pub fn permutation(
    rows: &[Row],
    guards: &[Guard],
    model: Option<&Model>,
    personal: bool,
) -> Option<[usize; 20]> {
    if rows.len() > 20 || rows.len() != guards.len() {
        return None;
    }
    let mut scores = [Score::default(); 20];
    for i in 0..rows.len() {
        scores[i] = score(model, &rows[i], personal)?;
    }
    permutation_scored(&scores[..rows.len()], guards)
}
/// Reuse these exact scores for explanations; no second tree traversal.
pub fn permutation_scored(scores: &[Score], guards: &[Guard]) -> Option<[usize; 20]> {
    if scores.len() > 20 || scores.len() != guards.len() {
        return None;
    }
    let mut order = std::array::from_fn(|i| i);
    // Freeze protected baseline positions before sorting movable positions. This is deliberately
    // conservative: a new model never changes trusted exact top1 or explicit literal intent.
    let has_repairs = guards.iter().any(|g| g.repair);
    let frozen = |i: usize| {
        guards[i].literal
            || (i == 0 && guards[i].exact_full)
            || (has_repairs && i < 3 && !guards[i].repair)
    };
    for i in 1..scores.len() {
        if frozen(i) {
            continue;
        }
        let mut j = i;
        while j > 0 {
            let mut k = j - 1;
            while k > 0 && frozen(k) {
                k -= 1;
            }
            if frozen(k) {
                break;
            }
            let a = order[k];
            let b = order[j];
            let better = (!guards[b].repair, guards[b].full)
                .cmp(&(!guards[a].repair, guards[a].full))
                .then(scores[b].total.total_cmp(&scores[a].total))
                .is_gt();
            if !better {
                break;
            }
            order.swap(k, j);
            j = k;
        }
    }
    Some(order)
}

#[cfg(test)]
thread_local! { static TREE_EVALUATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

#[cfg(test)]
#[path = "rank32_tests.rs"]
pub(crate) mod tests;

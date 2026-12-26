//! Read-only shadow spelling graph. Rime remains the sole composition/commit/learning owner.
//! No dictionary of Chinese words, trained weights, external queries, or raw-input mutation.
use std::time::{Duration, Instant};

pub const MAX_RAW: usize = 64;
const MAX_STATES: usize = 4096;
const MAX_EXACT: usize = 256;
const RANKS: usize = 264;
const BEAM: usize = 24;
const NONE: u16 = u16::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub editor_epoch: u64,
    pub composition_id: u64,
    pub input_rev: u64,
    pub layout_gen: u64,
    pub schema_gen: u64,
    pub model_gen: u64,
}
#[derive(Clone, Copy, Debug)]
pub struct Gaussian2 {
    inv: [f32; 3],
    log_det: f32,
    pub mean: [f32; 2],
}
impl Gaussian2 {
    /// Coordinates and standard deviations in COMMON keyboard pitch units, not per-key width.
    pub fn new(mean: [f32; 2], sx: f32, sy: f32, rho: f32) -> Option<Self> {
        if !mean.iter().all(|x| x.is_finite())
            || !(0.12..=0.5).contains(&sx)
            || !(0.12..=0.5).contains(&sy)
            || !rho.is_finite()
            || rho.abs() > 0.75
        {
            return None;
        }
        let a = sx * sx;
        let b = rho * sx * sy;
        let c = sy * sy;
        let det = a * c - b * b;
        Some(Self {
            mean,
            inv: [c / det, -b / det, a / det],
            log_det: det.ln(),
        })
    }
    pub fn generic(mean: [f32; 2]) -> Option<Self> {
        Self::new(mean, 0.28, 0.30, 0.)
    }
    pub fn log_likelihood(&self, point: [f32; 2]) -> Option<(f32, f32)> {
        if !point.iter().all(|x| x.is_finite()) {
            return None;
        }
        let dx = point[0] - self.mean[0];
        let dy = point[1] - self.mean[1];
        let d2 = dx * dx * self.inv[0] + 2. * dx * dy * self.inv[1] + dy * dy * self.inv[2];
        let ll = -(2. * std::f32::consts::PI).ln() - 0.5 * self.log_det - 0.5 * d2;
        (ll.is_finite() && d2.is_finite()).then_some((ll, d2))
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub min: [f32; 2],
    pub max: [f32; 2],
}
impl Rect {
    fn valid(self) -> bool {
        (0..2).all(|i| {
            self.min[i].is_finite() && self.max[i].is_finite() && self.min[i] < self.max[i]
        })
    }
    fn contains(self, p: [f32; 2], expand: [f32; 2]) -> bool {
        (0..2).all(|i| p[i] >= self.min[i] - expand[i] && p[i] <= self.max[i] + expand[i])
    }
}
#[derive(Clone, Copy)]
pub struct KeyGeometry {
    pub letter: u8,
    pub center: [f32; 2],
    pub hit: Rect,
    pub cluster: u8,
}
/// Immutable normalized geometry. Gaps must be represented by separate clusters.
pub struct Geometry {
    keys: Vec<KeyGeometry>,
    clusters: Vec<Rect>,
    pub generation: u64,
}
impl Geometry {
    pub fn new(keys: Vec<KeyGeometry>, clusters: Vec<Rect>, generation: u64) -> Option<Self> {
        if keys.is_empty()
            || keys.len() > 26
            || clusters.is_empty()
            || clusters.len() > 4
            || clusters.iter().any(|c| !c.valid())
        {
            return None;
        }
        let mut seen = [false; 26];
        for k in &keys {
            if !k.letter.is_ascii_lowercase()
                || seen[(k.letter - b'a') as usize]
                || !k.hit.valid()
                || k.cluster as usize >= clusters.len()
                || !clusters[k.cluster as usize].contains(k.center, [0.; 2])
            {
                return None;
            }
            seen[(k.letter - b'a') as usize] = true;
        }
        Some(Self {
            keys,
            clusters,
            generation,
        })
    }
    fn key(&self, k: u8) -> Option<&KeyGeometry> {
        self.keys.iter().find(|g| g.letter == k)
    }
    /// Physical adjacency prior, independent of language frequencies.
    fn distance(&self, raw: u8, target: u8) -> Option<f32> {
        let a = self.key(raw)?;
        let b = self.key(target)?;
        let d2 = (a.center[0] - b.center[0]).powi(2) + (a.center[1] - b.center[1]).powi(2);
        (a.cluster == b.cluster && d2 <= 1.65f32.powi(2)).then_some(d2)
    }
    fn relative(&self, raw: u8, target: u8, touch: Option<Observation>) -> Option<f32> {
        if raw == target {
            return Some(0.);
        }
        self.distance(raw, target)?;
        let Some(t) = touch.filter(|t| {
            t.layout_gen == self.generation
                && t.quality.is_finite()
                && t.quality > 0.
                && t.point.iter().all(|v| v.is_finite())
        }) else {
            return Some(0.);
        };
        let r = self.key(raw)?;
        let k = self.key(target)?;
        let (lr, _) = Gaussian2::generic(r.center)?.log_likelihood(t.point)?;
        let (lk, d2) = Gaussian2::generic(k.center)?.log_likelihood(t.point)?;
        if !k.hit.contains(t.point, [0.18, 0.15])
            || !self.clusters[k.cluster as usize].contains(t.point, [0.; 2])
            || d2 > 9.
        {
            return None;
        }
        Some(t.quality.clamp(0., 1.) * (lk - lr).clamp(-6., 6.))
    }
    pub fn substitution(&self, raw: u8, target: u8, touch: Option<Observation>) -> Option<f32> {
        if raw == target {
            return Some(0.);
        }
        Some(1.25 + 0.65 * self.distance(raw, target)? - 0.7 * self.relative(raw, target, touch)?)
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Observation {
    pub layout_gen: u64,
    pub point: [f32; 2],
    pub quality: f32,
}
/// Bounded, shadow-only TapFinal ledger. Raw input is observed, never changed. Evidence can
/// cross only a single append at the tail; deletions, cursor edits, scope/layout changes and
/// ambiguous gestures revoke the whole ledger rather than guessing offset correspondence.
#[derive(Default)]
pub struct TouchCollector {
    stamp: Option<Stamp>,
    raw: String,
    observations: Vec<Option<Observation>>,
    last_sequence: u64,
}
impl TouchCollector {
    pub fn synchronize(&mut self, stamp: Stamp, raw: &str) {
        let append = self.stamp.is_some_and(|s| {
            s.editor_epoch == stamp.editor_epoch
                && s.composition_id == stamp.composition_id
                && s.layout_gen == stamp.layout_gen
                && s.schema_gen == stamp.schema_gen
                && s.model_gen == stamp.model_gen
        }) && raw.len() == self.raw.len() + 1
            && raw.starts_with(&self.raw)
            && raw.bytes().all(|b| b.is_ascii_lowercase());
        if self.stamp != Some(stamp) || self.raw != raw {
            if !append {
                self.observations.clear();
            }
            self.observations.resize(raw.len().min(MAX_RAW), None);
        }
        self.raw = raw.chars().take(MAX_RAW + 1).collect();
        self.stamp = Some(stamp);
    }
    pub fn clear(&mut self) {
        self.observations.fill(None);
    }
    // Keep the editor stamp and raw pointer-event evidence explicit at this boundary.
    #[allow(clippy::too_many_arguments)]
    pub fn tap_final(
        &mut self,
        stamp: Stamp,
        sequence: u64,
        raw_offset: usize,
        letter: u8,
        observation: Observation,
        pointers: u8,
        cancelled: bool,
    ) -> bool {
        let valid = self.stamp == Some(stamp)
            && sequence > self.last_sequence
            && !cancelled
            && pointers == 1
            && raw_offset + 1 == self.raw.len()
            && self.raw.as_bytes().get(raw_offset) == Some(&letter)
            && raw_offset < self.observations.len()
            && self.observations[raw_offset].is_none()
            && observation.layout_gen == stamp.layout_gen
            && observation.quality.is_finite()
            && (0. ..=1.).contains(&observation.quality)
            && observation.point.iter().all(|x| x.is_finite());
        self.last_sequence = self.last_sequence.max(sequence);
        if !valid {
            self.clear();
            return false;
        }
        self.observations[raw_offset] = Some(observation);
        true
    }
    pub fn observations(&self) -> &[Option<Observation>] {
        &self.observations
    }
}

#[derive(Clone)]
struct TrieNode {
    children: [u16; 26],
    terminal: u16,
}
impl Default for TrieNode {
    fn default() -> Self {
        Self {
            children: [NONE; 26],
            terminal: NONE,
        }
    }
}
/// Caller provides its own authorized schema syllables, not a copied vendor vocabulary.
pub struct Syllables {
    nodes: Vec<TrieNode>,
    count: usize,
}
impl Syllables {
    pub fn new(syllables: &[&str]) -> Option<Self> {
        if syllables.is_empty() || syllables.len() > 512 {
            return None;
        }
        let mut t = Self {
            nodes: vec![TrieNode::default()],
            count: 0,
        };
        for s in syllables {
            if s.is_empty() || s.len() > 6 || !s.bytes().all(|b| b.is_ascii_lowercase()) {
                return None;
            }
            let mut n = 0;
            for b in s.bytes() {
                let c = (b - b'a') as usize;
                if t.nodes[n].children[c] == NONE {
                    t.nodes[n].children[c] = t.nodes.len() as u16;
                    t.nodes.push(TrieNode::default());
                }
                n = t.nodes[n].children[c] as usize;
            }
            if t.nodes[n].terminal != NONE {
                return None;
            }
            t.nodes[n].terminal = t.count as u16;
            t.count += 1;
        }
        Some(t)
    }
    fn child(&self, n: u16, c: u8) -> Option<u16> {
        if !c.is_ascii_lowercase() {
            return None;
        }
        let child = self.nodes[n as usize].children[(c - b'a') as usize];
        (child != NONE).then_some(child)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditOp {
    Match,
    Substitute,
    Insert,
    Delete,
    Transpose,
    Close,
    Separator,
}
#[derive(Clone, Copy)]
struct State {
    cost: f32,
    channel: f32,
    parent: u16,
    node: u16,
    history: [u16; 2],
    i: u8,
    o: u8,
    edits: u8,
    inserts: u8,
    deletes: u8,
    local: u8,
    ell: u8,
    output: [u8; 2],
    op: EditOp,
}
impl State {
    fn rank(self) -> usize {
        2 * (self.i as usize + self.o as usize) + usize::from(self.ell == 0)
    }
}
#[derive(Clone)]
struct Bucket {
    ids: [u16; BEAM],
    len: usize,
}
impl Default for Bucket {
    fn default() -> Self {
        Self {
            ids: [0; BEAM],
            len: 0,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fallback {
    Ineligible,
    Stale,
    Budget,
    ExactCapacity,
}
#[derive(Debug)]
pub struct Alignment {
    pub raw: (u8, u8),
    pub target: (u8, u8),
    pub op: EditOp,
}
#[derive(Debug)]
pub struct Reading {
    pub spelling: String,
    pub boundaries: Vec<u8>,
    pub alignment: Vec<Alignment>,
    pub cost: f32,
    pub channel_cost: f32,
    pub edits: u8,
    pub complete: bool,
}
/// Capability boundary for a FUTURE independently validated query adapter. No implementation
/// is installed by this batch: ordinary Rime process_key is NOT a read-only resolver.
#[derive(Clone, Copy)]
pub struct QueryBudget {
    pub max_readings: u8,
    pub max_candidates: u8,
    pub cpu_ns: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolveError {
    Unsupported,
    Stale,
    Budget,
    SideEffectRisk,
}
pub trait RepairResolver {
    type Candidate;
    fn resolve_readonly(
        &mut self,
        stamp: Stamp,
        readings: &[Reading],
        budget: QueryBudget,
    ) -> Result<Vec<Self::Candidate>, ResolveError>;
}

#[derive(Default, Debug)]
pub struct ShadowStats {
    pub requests: u64,
    pub fallback: u64,
    pub states: u64,
    pub arcs: u64,
    pub exact_paths: u64,
    pub repairs: u64,
    pub elapsed_ns: u64,
}
#[derive(Debug)]
pub struct ShadowResult {
    pub stamp: Stamp,
    pub exact: Vec<Reading>,
    pub repairs: Vec<Reading>,
    pub fallback: Option<Fallback>,
}
pub struct Workspace {
    states: Vec<State>,
    buckets: Vec<Bucket>,
    exact: Vec<Vec<u16>>,
    exact_count: usize,
    arcs: usize,
    pub stats: ShadowStats,
}
impl Default for Workspace {
    fn default() -> Self {
        Self {
            states: Vec::with_capacity(MAX_STATES),
            buckets: vec![Bucket::default(); RANKS],
            exact: (0..RANKS).map(|_| Vec::with_capacity(MAX_EXACT)).collect(),
            exact_count: 0,
            arcs: 0,
            stats: ShadowStats::default(),
        }
    }
}
impl Workspace {
    pub fn allocated_bytes(&self) -> usize {
        self.states.capacity() * std::mem::size_of::<State>()
            + self.buckets.capacity() * std::mem::size_of::<Bucket>()
            + self.exact.capacity() * std::mem::size_of::<Vec<u16>>()
            + self.exact.iter().map(|v| v.capacity() * 2).sum::<usize>()
    }
    fn push(&mut self, s: State) -> Result<(), Fallback> {
        self.arcs += 1;
        if self.states.len() >= MAX_STATES || self.arcs > 8192 || s.rank() >= RANKS {
            return Err(Fallback::Budget);
        }
        let rank = s.rank();
        if s.edits == 0 {
            if self.exact_count >= MAX_EXACT {
                return Err(Fallback::ExactCapacity);
            }
            let id = self.states.len() as u16;
            self.states.push(s);
            self.exact[rank].push(id);
            self.exact_count += 1;
        } else {
            let b = &mut self.buckets[rank];
            // Relative window only inside the SAME progress/complete group; never Dijkstra.
            let best = b.ids[..b.len]
                .iter()
                .map(|id| self.states[*id as usize])
                .filter(|p| p.i == s.i && p.o == s.o && (p.ell == 0) == (s.ell == 0))
                .map(|p| p.cost)
                .fold(f32::INFINITY, f32::min);
            if s.cost > best + 7. {
                return Ok(());
            }
            let slot = if b.len < BEAM {
                let k = b.len;
                b.len += 1;
                k
            } else {
                let worst = (0..b.len)
                    .max_by(|a, b2| {
                        self.states[b.ids[*a] as usize]
                            .cost
                            .total_cmp(&self.states[b.ids[*b2] as usize].cost)
                    })
                    .unwrap_or(0);
                if self.states[b.ids[worst] as usize].cost <= s.cost {
                    return Ok(());
                }
                worst
            };
            let id = self.states.len() as u16;
            self.states.push(s);
            b.ids[slot] = id;
        }
        Ok(())
    }
    fn reading(&self, id: u16, complete: bool) -> Reading {
        let end = self.states[id as usize];
        let mut chain = Vec::new();
        let mut cur = id;
        while self.states[cur as usize].parent != NONE {
            chain.push(cur);
            cur = self.states[cur as usize].parent;
        }
        chain.reverse();
        let mut bytes = Vec::new();
        let mut boundaries = Vec::new();
        let mut alignment = Vec::new();
        for id in chain {
            let s = self.states[id as usize];
            let p = self.states[s.parent as usize];
            if s.op == EditOp::Close {
                boundaries.push(s.o);
                continue;
            }
            for b in s.output {
                if b != 0 {
                    bytes.push(b);
                }
            }
            alignment.push(Alignment {
                raw: (p.i, s.i),
                target: (p.o, s.o),
                op: s.op,
            });
        }
        Reading {
            spelling: String::from_utf8(bytes).unwrap_or_default(),
            boundaries,
            alignment,
            cost: end.cost,
            channel_cost: end.channel,
            edits: end.edits,
            complete,
        }
    }
    /// Bounded recomputation; no query to Rime, no user learning, no spelling replacement.
    // Search admission combines privacy, generation, resource, and time-budget inputs.
    #[allow(clippy::too_many_arguments)]
    pub fn search(
        &mut self,
        raw: &str,
        stamp: Stamp,
        expected: Stamp,
        trie: &Syllables,
        geometry: Option<&Geometry>,
        observations: &[Option<Observation>],
        enabled: bool,
        budget: Duration,
    ) -> ShadowResult {
        let start = Instant::now();
        self.stats.requests = self.stats.requests.saturating_add(1);
        let mut result = ShadowResult {
            stamp,
            exact: Vec::new(),
            repairs: Vec::new(),
            fallback: None,
        };
        if stamp != expected {
            result.fallback = Some(Fallback::Stale);
            self.stats.fallback = self.stats.fallback.saturating_add(1);
            self.stats.elapsed_ns = self
                .stats
                .elapsed_ns
                .saturating_add(start.elapsed().as_nanos().min(u64::MAX as u128) as u64);
            return result;
        }
        if !enabled
            || raw.is_empty()
            || raw.len() > MAX_RAW
            || !raw.bytes().all(|b| b.is_ascii_lowercase() || b == b'\'')
        {
            result.fallback = Some(Fallback::Ineligible);
            self.stats.fallback = self.stats.fallback.saturating_add(1);
            self.stats.elapsed_ns = self
                .stats
                .elapsed_ns
                .saturating_add(start.elapsed().as_nanos().min(u64::MAX as u128) as u64);
            return result;
        }
        self.states.clear();
        for b in &mut self.buckets {
            b.len = 0;
        }
        for e in &mut self.exact {
            e.clear();
        }
        self.exact_count = 0;
        self.arcs = 0;
        let seed = State {
            cost: 0.,
            channel: 0.,
            parent: NONE,
            node: 0,
            history: [NONE; 2],
            i: 0,
            o: 0,
            edits: 0,
            inserts: 0,
            deletes: 0,
            local: 0,
            ell: 0,
            output: [0; 2],
            op: EditOp::Match,
        };
        let mut outcome = self.push(seed);
        let mut last_clock_check = 0;
        let mut finals = [NONE; MAX_STATES];
        let mut final_count = 0;
        let bytes = raw.as_bytes();
        let n = bytes.len();
        let max_e = if n <= 3 {
            0
        } else if n < 16 {
            1
        } else {
            2
        };
        // Uniform legal-syllable LM, explicitly NOT a trained language model. EOS only when
        // host explicitly ends composition (this per-key shadow API never adds EOS).
        let syllable_cost = 0.35 * ((trie.count + 1) as f32).ln() + 0.15;
        'ranks: for rank in 0..RANKS {
            if outcome.is_err() {
                break;
            }
            let mut ids = [NONE; MAX_EXACT + BEAM];
            let mut len = 0;
            for id in &self.exact[rank] {
                ids[len] = *id;
                len += 1;
            }
            for id in &self.buckets[rank].ids[..self.buckets[rank].len] {
                ids[len] = *id;
                len += 1;
            }
            for id in &ids[..len] {
                if (last_clock_check == 0 || self.arcs - last_clock_check >= 64)
                    && start.elapsed() > budget
                {
                    outcome = Err(Fallback::Budget);
                    break 'ranks;
                }
                if last_clock_check == 0 || self.arcs - last_clock_check >= 64 {
                    last_clock_check = self.arcs;
                }
                let s = self.states[*id as usize];
                let i = s.i as usize;
                if i == n
                    && ((s.node == 0 && s.o > 0)
                        || (s.node != 0 && trie.nodes[s.node as usize].terminal == NONE))
                {
                    finals[final_count] = *id;
                    final_count += 1;
                }
                let mut emit = |mut next: State,
                                delta: f32,
                                output: [u8; 2],
                                op: EditOp|
                 -> Result<(), Fallback> {
                    next.parent = *id;
                    next.cost = s.cost + delta;
                    next.channel = s.channel + if op == EditOp::Close { 0. } else { delta };
                    next.output = output;
                    next.op = op;
                    debug_assert!(next.rank() > s.rank());
                    self.push(next)
                };
                let term = trie.nodes[s.node as usize].terminal;
                if term != NONE {
                    let mut t = s;
                    t.node = 0;
                    t.ell = 0;
                    t.local = 0;
                    t.history = [s.history[1], term];
                    if let Err(e) = emit(t, syllable_cost, [0; 2], EditOp::Close) {
                        outcome = Err(e);
                        break 'ranks;
                    }
                }
                if i < n && bytes[i] == b'\'' {
                    if s.node == 0 && i > 0 {
                        let mut t = s;
                        t.i += 1;
                        if let Err(e) = emit(t, 0., [b'\'', 0], EditOp::Separator) {
                            outcome = Err(e);
                            break 'ranks;
                        }
                    }
                    continue;
                }
                let can_edit = s.edits < max_e && s.local == 0;
                if i < n {
                    let raw_key = bytes[i];
                    let touch = observations.get(i).copied().flatten();
                    // Score at most raw + 8 physical neighbours and retain every
                    // scored neighbour. Keeping only the two cheapest alternatives
                    // dropped a genuine neighbour before the trie-child gate could
                    // consider it; that gate plus BEAM/top-4 still bound the work.
                    let mut options = [(raw_key, 0.); 9];
                    let mut option_len = 1;
                    if can_edit {
                        if let Some(g) = geometry.filter(|g| g.generation == stamp.layout_gen) {
                            let mut evaluated = 0;
                            for k in &g.keys {
                                if k.letter == raw_key || g.distance(raw_key, k.letter).is_none() {
                                    continue;
                                }
                                if evaluated == 8 {
                                    break;
                                }
                                evaluated += 1;
                                if let Some(cost) = g.substitution(raw_key, k.letter, touch) {
                                    debug_assert!(option_len < options.len());
                                    options[option_len] = (k.letter, cost);
                                    option_len += 1;
                                }
                            }
                        }
                    }
                    for (target, cost) in &options[..option_len] {
                        if let Some(child) = trie.child(s.node, *target) {
                            let mut t = s;
                            t.i += 1;
                            t.o += 1;
                            t.ell += 1;
                            t.node = child;
                            let op = if *target == raw_key {
                                EditOp::Match
                            } else {
                                t.edits += 1;
                                t.local = 1;
                                EditOp::Substitute
                            };
                            if t.o as usize <= n + max_e as usize {
                                if let Err(e) = emit(t, *cost, [*target, 0], op) {
                                    outcome = Err(e);
                                    break 'ranks;
                                }
                            }
                        }
                    }
                    if can_edit && s.deletes == 0 {
                        let mut t = s;
                        t.i += 1;
                        t.edits += 1;
                        t.deletes = 1;
                        t.local = 1;
                        if let Err(e) = emit(t, 2.8, [0; 2], EditOp::Delete) {
                            outcome = Err(e);
                            break 'ranks;
                        }
                    }
                    if can_edit && i + 1 < n && bytes[i] != bytes[i + 1] && bytes[i + 1] != b'\'' {
                        if let Some(a) = trie.child(s.node, bytes[i + 1]) {
                            if let Some(b) = trie.child(a, bytes[i]) {
                                let g = geometry.filter(|g| g.generation == stamp.layout_gen);
                                let relative = |pos: usize, target: u8| -> Option<f32> {
                                    if observations.get(pos).copied().flatten().is_some_and(|t| {
                                        t.quality > 0. && t.point.iter().all(|v| v.is_finite())
                                    }) {
                                        g?.relative(bytes[pos], target, observations[pos])
                                    } else {
                                        Some(0.)
                                    }
                                };
                                if let (Some(l1), Some(l2)) =
                                    (relative(i, bytes[i + 1]), relative(i + 1, bytes[i]))
                                {
                                    let mut t = s;
                                    t.node = b;
                                    t.i += 2;
                                    t.o += 2;
                                    t.ell += 2;
                                    t.edits += 1;
                                    t.local = 1;
                                    if let Err(e) = emit(
                                        t,
                                        2.2 - 0.7 * (l1 + l2),
                                        [bytes[i + 1], bytes[i]],
                                        EditOp::Transpose,
                                    ) {
                                        outcome = Err(e);
                                        break 'ranks;
                                    }
                                }
                            }
                        }
                    }
                }
                if can_edit && s.inserts == 0 && (s.o as usize) < n + max_e as usize {
                    for c in b'a'..=b'z' {
                        if let Some(child) = trie.child(s.node, c) {
                            let mut t = s;
                            t.node = child;
                            t.o += 1;
                            t.ell += 1;
                            t.edits += 1;
                            t.inserts = 1;
                            t.local = 1;
                            if let Err(e) = emit(t, 2.6, [c, 0], EditOp::Insert) {
                                outcome = Err(e);
                                break 'ranks;
                            }
                        }
                    }
                }
            }
        }
        if let Err(e) = outcome {
            result.fallback = Some(e);
            self.stats.fallback = self.stats.fallback.saturating_add(1);
        } else {
            // Keep four UNIQUE readings, not four derivations. A cheaper duplicate must not
            // consume a slot that belongs to the next distinct spelling/segmentation.
            result.repairs.reserve(4);
            for id in finals[..final_count].iter().map(|id| *id as usize) {
                let s = &self.states[id];
                if s.i as usize != n {
                    continue;
                }
                let complete = s.node == 0 && s.o > 0;
                let incomplete = s.node != 0 && trie.nodes[s.node as usize].terminal == NONE;
                if !complete && !incomplete {
                    continue;
                }
                if s.edits == 0 {
                    result.exact.push(self.reading(id as u16, complete));
                } else {
                    if result.repairs.len() == 4
                        && s.cost > result.repairs.last().expect("four readings").cost
                    {
                        continue;
                    }
                    retain_unique_repair(&mut result.repairs, self.reading(id as u16, complete));
                }
            }
            self.stats.exact_paths = self
                .stats
                .exact_paths
                .saturating_add(result.exact.len() as u64);
            self.stats.repairs = self
                .stats
                .repairs
                .saturating_add(result.repairs.len() as u64);
        }
        self.stats.states = self.stats.states.saturating_add(self.states.len() as u64);
        self.stats.arcs = self.stats.arcs.saturating_add(self.arcs as u64);
        self.stats.elapsed_ns = self
            .stats
            .elapsed_ns
            .saturating_add(start.elapsed().as_nanos().min(u64::MAX as u128) as u64);
        result
    }
}

fn retain_unique_repair(best: &mut Vec<Reading>, reading: Reading) {
    if let Some(index) = best.iter().position(|r| {
        r.spelling == reading.spelling
            && r.boundaries == reading.boundaries
            && r.complete == reading.complete
    }) {
        if best[index].cost <= reading.cost {
            return;
        }
        best.remove(index);
    }
    let index = best.partition_point(|r| {
        r.cost
            .total_cmp(&reading.cost)
            .then(r.spelling.cmp(&reading.spelling))
            .then(r.boundaries.cmp(&reading.boundaries))
            .then(r.complete.cmp(&reading.complete))
            .is_le()
    });
    if index < 4 {
        best.insert(index, reading);
        best.truncate(4);
    }
}

#[cfg(test)]
#[path = "ime_correction/tests.rs"]
mod tests;

#[cfg(test)]
mod neighbor_retention_tests {
    use super::*;

    fn key(letter: u8, x: f32) -> KeyGeometry {
        KeyGeometry {
            letter,
            center: [x, 0.],
            hit: Rect {
                min: [x - 0.4, -0.4],
                max: [x + 0.4, 0.4],
            },
            cluster: 0,
        }
    }

    fn stamp() -> Stamp {
        Stamp {
            editor_epoch: 1,
            composition_id: 1,
            input_rev: 1,
            layout_gen: 1,
            schema_gen: 1,
            model_gen: 1,
        }
    }

    /// `j` has three physical neighbours in scan order `u` (d2=0.01),
    /// `i` (d2=0.04) and the true `h` (d2=0.25). With no touch evidence the
    /// substitution cost is monotone in d2, so retaining only the two
    /// cheapest alternatives drops `h` before the trie is consulted.
    fn geometry() -> Geometry {
        Geometry::new(
            vec![
                key(b'x', 2.),
                key(b'j', 0.),
                key(b'u', 0.1),
                key(b'i', 0.2),
                key(b'h', 0.5),
            ],
            vec![Rect {
                min: [-0.5, -0.5],
                max: [2.5, 0.5],
            }],
            1,
        )
        .unwrap()
    }

    #[test]
    fn third_cheapest_true_neighbor_is_not_truncated_before_trie() {
        let trie = Syllables::new(&["x", "hao"]).unwrap();
        let g = geometry();
        // Precondition made observable through the real geometry code: `h`
        // is a genuine neighbour of `j` and strictly dearer than `u`/`i`.
        let cj = g.substitution(b'j', b'u', None).unwrap();
        let ci = g.substitution(b'j', b'i', None).unwrap();
        let ch = g.substitution(b'j', b'h', None).unwrap();
        assert!(cj < ci && ci < ch, "{cj} {ci} {ch}");

        let mut w = Workspace::default();
        let r = w.search(
            "xjao",
            stamp(),
            stamp(),
            &trie,
            Some(&g),
            &[],
            true,
            Duration::from_secs(1),
        );
        assert_eq!(r.fallback, None, "{r:?}");
        assert!(
            r.repairs
                .iter()
                .any(|x| x.spelling == "xhao" && x.edits == 1 && x.complete),
            "true neighbour h dropped: {r:?}"
        );
        // Bounded-budget observables: search completed inside the existing
        // arena/arc caps and emitted at most the top-4 unique repairs.
        assert!(r.repairs.len() <= 4);
        assert!(w.states.len() <= MAX_STATES);
        assert!(w.arcs <= 8192, "arcs={}", w.arcs);

        // Exact-match semantics and the <=3 short-code gate are unchanged:
        // `xhao` is exact, and length-3 `jao` still gets no repair at all.
        let e = Workspace::default().search(
            "xhao",
            stamp(),
            stamp(),
            &trie,
            Some(&g),
            &[],
            true,
            Duration::from_secs(1),
        );
        assert_eq!(e.fallback, None);
        assert!(e.exact.iter().any(|x| x.spelling == "xhao" && x.edits == 0));
        let s = Workspace::default().search(
            "jao",
            stamp(),
            stamp(),
            &trie,
            Some(&g),
            &[],
            true,
            Duration::from_secs(1),
        );
        assert_eq!(s.fallback, None);
        assert!(s.repairs.is_empty(), "{s:?}");
    }
}

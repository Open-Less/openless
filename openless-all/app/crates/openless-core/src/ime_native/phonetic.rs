use super::{lexicon::Node, *};
use crate::{
    ime_pro,
    ime_spatial::{decode_touch, LetterPrior},
    ime_touch_tolerance::neighbors,
};

#[derive(Clone)]
pub(super) struct Edge {
    pub end: usize,
    pub word: String,
    pub source: Kind,
    pub frequency: u32,
    pub touch: Option<i64>,
    pub completion: bool,
    pub first_end: usize,
    pub initials: u8,
    pub tier: u8,
    /// A substitution confirmed by touch coordinates instead of a guess.
    pub spatial: bool,
}

// Cost tiers are a hard ordering key, not another score term: the lexical
// prior spans about 2000 units between a rare and a maximal frequency, so no
// penalty could keep an exact spelling above a loud correction. Decoded paths
// therefore carry the worst tier they used and candidates are grouped by it.
pub(super) const EXACT: u8 = 0;
/// A syllable was entered as its initial (`wozhj` -> 我直接).
pub(super) const INITIAL: u8 = 1;
/// Adjacent-key, slip or transposition repair (`zhemg` -> zheng).
pub(super) const CORRECTED: u8 = 2;
/// A complete syllable matched an established fuzzy initial or final pair.
pub(super) const FUZZY: u8 = 3;

// A completed walk is exact unless it needed an edit; initials are their own
// tier so a full spelling always outranks an abbreviation of the same span.
fn classify(edge: &mut Edge) {
    if edge.tier == EXACT {
        // An intentional initial is classified independently from corrections;
        // touch-backed substitutions remain corrected even on a mixed walk.
        edge.tier = if edge.touch.is_some_and(|penalty| penalty != 0) {
            CORRECTED
        } else if edge.initials > 0 {
            INITIAL
        } else {
            EXACT
        };
    }
}

fn adjacent(req: &Request<'_>, at: usize, key: u8) -> Vec<(u8, i64)> {
    let Some(sample) = req.touches.iter().find(|sample| sample.position == at) else {
        return vec![];
    };
    let priors: Vec<_> = neighbors(key)
        .iter()
        .chain([&key])
        .map(|k| LetterPrior {
            key: char::from(*k).to_string(),
            probability: 1.0,
        })
        .collect();
    decode_touch(
        req.stamp.policy,
        &Default::default(),
        sample.point,
        &priors,
        3,
    )
    .unwrap_or_default()
    .into_iter()
    .filter(|p| p.posterior > 0.01 && p.key.as_bytes()[0] != key)
    .map(|p| (p.key.as_bytes()[0], (p.posterior.ln() * 100.0) as i64 - 150))
    .collect()
}

// Only traverse live trie prefixes. Spaces in the pack are syllable boundaries;
// apostrophes in the request consume one original byte and force that boundary.
const T9: [&[u8]; 8] = [
    b"abc", b"def", b"ghi", b"jkl", b"mno", b"pqrs", b"tuv", b"wxyz",
];
struct Walk<'a> {
    node: Node<'a>,
    at: usize,
    touch: Option<i64>,
    /// This walk consumed a key substitution backed by real touch evidence.
    spatial: bool,
    odd: bool,
    paired: bool,
    fuzzy: bool,
    initials: u8,
    first_end: usize,
}

// Less costly than a typo: the initial and the following syllable are intentional.
pub(super) const INITIAL_COST: i64 = -240;

// A bare initial before a vowel belongs to that vowel unless explicitly split.
fn mixed_initial(raw: &[u8]) -> Option<&str> {
    let len = match raw {
        [b'z' | b'c' | b's', b'h', ..] => 2,
        [b, ..] if b"bpmfdtnlgkhjqxrzcswy".contains(b) => 1,
        _ => return None,
    };
    let rest = &raw[len..];
    if rest.is_empty() {
        return std::str::from_utf8(raw).ok();
    }
    if matches!(rest.first()?, b'a' | b'e' | b'o' | b'i' | b'u' | b'v') {
        return None;
    }
    if let Some(tail) = rest
        .strip_prefix(b"'")
        .filter(|s| matches!(s.first(), Some(b'a' | b'e' | b'o')))
    {
        let next = tail.split(|&b| b == b'\'').next()?;
        if !ime_pro::syllables().iter().any(|s| next == s.as_bytes()) {
            return None;
        }
        return std::str::from_utf8(&raw[..len]).ok();
    }
    let rest = rest.strip_prefix(b"'").unwrap_or(rest);
    if !rest
        .first()
        .is_some_and(|b| b"bpmfdtnlgkhjqxrzcswy".contains(b))
        && !ime_pro::syllables()
            .iter()
            .any(|s| rest.starts_with(s.as_bytes()))
    {
        return None;
    }
    std::str::from_utf8(&raw[..len]).ok()
}

const NAME_SPAN: usize = 16;
const TAIL_LIMIT: usize = 16;
const TRANSPOSE_COST: i64 = -350;

// Only an entire, conventionally capitalized acronym marks a boundary.
// Do not split title case (AiNi) or a longer uppercase sequence (NIHAO).
fn acronym_start(raw: &[u8], start: usize) -> bool {
    if !raw[start].is_ascii_uppercase() || (start > 0 && raw[start - 1].is_ascii_uppercase()) {
        return false;
    }
    let len = raw[start..]
        .iter()
        .take(NAME_SPAN + 1)
        .take_while(|b| b.is_ascii_uppercase())
        .count();
    if !(2..=NAME_SPAN).contains(&len) {
        return false;
    }
    let run = &raw[start..start + len];
    let Ok(text) = std::str::from_utf8(run) else {
        return false;
    };
    crate::ime_joint::english::canonical(&text.to_ascii_lowercase()) == Some(text)
}

/// A valid orthographic segmentation disables destructive correction for the
/// whole query.  In particular `xian` must retain both `xian` and `xi'an`,
/// while edits are reserved for genuinely unsegmentable input. An apostrophe
/// is an explicit boundary, so it never makes a readable string illegible.
pub(super) fn legally_segmented(raw: &[u8]) -> bool {
    let mut ok = vec![false; raw.len() + 1];
    ok[0] = true;
    for i in 0..raw.len() {
        if !ok[i] {
            continue;
        }
        if raw[i] == b'\'' {
            ok[i + 1] = true;
            continue;
        }
        for s in ime_pro::syllables() {
            if raw[i..].starts_with(s.as_bytes()) {
                ok[i + s.len()] = true;
            }
        }
    }
    ok[raw.len()]
}

// A learned mixed-input score high enough to keep an English hint for a word
// this user really types in this position.
const ENGLISH_LEARNED: i32 = 300;

/// Pinyin input is never reclassified as English on a mere substring: a
/// pinyin-like string such as `wohen` must not surface `hen` just because it
/// is an English word. An English hint needs an explicit signal: the exact
/// whole input (`hello`), an uppercase run the user typed on purpose (`AIni`),
/// a span that cannot be read as pinyin at all (`docker`), or a word the
/// personal model already scores high enough for this context.
fn english_allowed(req: &Request<'_>, start: usize, end: usize, word: &str) -> bool {
    let raw = req.raw.as_bytes();
    if start == 0 && end == raw.len() {
        return true;
    }
    if start < end && raw[start..end].iter().all(u8::is_ascii_uppercase) {
        return true;
    }
    if !legally_segmented(&raw[start..end]) {
        // A fragment that is not pinyin on its own still needs to align with
        // a syllable boundary of the surrounding run. Inside a cleanly
        // segmentable alphabetic run, a span like `ki` in `nihaoqi` is the
        // tail of a split `hao`/`qi` boundary, not an English word; only a
        // span whose removal leaves both sides segmentable, or one covering
        // a stretch no pinyin tiling can cross, is a real mixed span.
        let run_start = raw[..start]
            .iter()
            .rposition(|b| !b.is_ascii_alphabetic())
            .map_or(0, |i| i + 1);
        let run_end = raw[end..]
            .iter()
            .position(|b| !b.is_ascii_alphabetic())
            .map_or(raw.len(), |i| end + i);
        let aligned = {
            let mut ok = vec![false; run_end - run_start + 1];
            ok[0] = true;
            for i in run_start..run_end {
                if !ok[i - run_start] {
                    continue;
                }
                for s in ime_pro::syllables() {
                    if raw[i..].starts_with(s.as_bytes()) && i + s.len() <= run_end {
                        ok[i + s.len() - run_start] = true;
                    }
                }
            }
            ok[start - run_start] && ok[end - run_start]
        };
        return aligned || !legally_segmented(&raw[run_start..run_end]);
    }
    // A pinyin-legal fragment is never English, however frequent, unless this
    // user really types that exact string in this context.
    let close = end == raw.len() || !(raw[end].is_ascii_alphabetic() || raw[end] == b'\'');
    let policy = req.stamp.policy;
    close
        && policy.permits(DataUse::Learning)
        && policy.permits(DataUse::Context)
        && (req.personal)(req.previous, word) >= ENGLISH_LEARNED
}

#[cfg(test)]
pub(super) fn edges(req: &Request<'_>, lex: &impl Lexicon, start: usize) -> Vec<Edge> {
    scan(req, lex, start).0
}

fn offer(tails: &mut Vec<Edge>, edge: Edge) -> u32 {
    let compare = |a: &Edge, b: &Edge| {
        b.frequency
            .cmp(&a.frequency)
            .then_with(|| a.word.cmp(&b.word))
            .then_with(|| b.touch.unwrap_or(0).cmp(&a.touch.unwrap_or(0)))
            .then_with(|| (a.source as u8).cmp(&(b.source as u8)))
    };
    if let Some(i) = tails.iter().position(|e| e.word == edge.word) {
        if !compare(&edge, &tails[i]).is_lt() {
            return tails.get(TAIL_LIMIT - 1).map_or(0, |e| e.frequency);
        }
        tails.remove(i);
    }
    let pos = tails.partition_point(|e| compare(e, &edge).is_lt());
    tails.insert(pos, edge);
    tails.truncate(TAIL_LIMIT);
    tails.get(TAIL_LIMIT - 1).map_or(0, |e| e.frequency)
}

// Retrieve word edges through the syllable-initial index before the trie walk's
// shared mixed-state budget can discard them. Prefix edges are needed as well
// as whole-input words so independently abbreviated words can compose.
fn indexed_prefixes(raw: &str, start: usize, pack: &Pack, result: &mut Vec<Edge>) {
    let len = raw
        .bytes()
        .take(16)
        .take_while(u8::is_ascii_lowercase)
        .count();
    let raw = &raw[..len];
    let mut stack = vec![(0, Vec::<&str>::new(), 0u8)];
    let mut visits = 0;
    let mut probes = 0;
    let mut edges = 0;
    while let Some((at, parts, initials)) = stack.pop() {
        visits += 1;
        if visits > 128 || probes >= 24 || edges >= 128 {
            break;
        }
        if parts.len() >= 2
            && initials > 0
            && !(at <= 2
                && ime_pro::syllables()
                    .iter()
                    .any(|s| s.starts_with(&raw[..at])))
        {
            probes += 1;
            for (word, frequency) in pack.mixed(&parts).take(128 - edges) {
                edges += 1;
                result.push(Edge {
                    first_end: 0,
                    initials,
                    end: start + at,
                    word: word.into(),
                    frequency,
                    source: pack.kind,
                    touch: None,
                    completion: false,
                    tier: INITIAL,
                    spatial: false,
                });
            }
        }
        if parts.len() == 8 {
            continue;
        }
        for n in 1..=(raw.len() - at).min(6) {
            let part = &raw[at..at + n];
            if n > 1 && !ime_pro::syllables().contains(&part) {
                continue;
            }
            let mut next = parts.clone();
            next.push(part);
            stack.push((at + n, next, initials + u8::from(n == 1)));
        }
    }
}

// The exclusive input high-water mark includes failed probes and EOF.
pub(super) fn scan(req: &Request<'_>, lex: &impl Lexicon, start: usize) -> (Vec<Edge>, usize) {
    let mode = req.stamp.mode;
    let raw = req.raw.as_bytes();
    let mut result = Vec::new();
    let literal = req.raw[start..].chars().next().unwrap();
    if !matches!(mode, Mode::Keys(k) if k.is_wubi())
        && !literal.is_ascii_alphabetic()
        && literal != '\''
        && !(mode == Mode::Nine && literal.is_ascii_digit())
    {
        result.push(Edge {
            first_end: 0,
            initials: 0,
            end: start + literal.len_utf8(),
            word: literal.into(),
            source: Kind::Literal,
            frequency: 1,
            touch: None,
            completion: false,
            tier: EXACT,
            spatial: false,
        });
    }
    let mut read = start + literal.len_utf8();
    // Conventional names may not occur in the English pack. Only match
    // contiguous ASCII; the graph still decides both token boundaries.
    if mode == Mode::Keys(Scheme::Full) && literal.is_ascii_alphabetic() {
        let len = raw[start..]
            .iter()
            .take(NAME_SPAN)
            .take_while(|b| b.is_ascii_alphabetic())
            .count();
        read = start + len + 1;
        let folded = req.raw[start..start + len].to_ascii_lowercase();
        for end in 2..=len {
            let key = &folded[..end];
            if let Some(name) = crate::ime_joint::english::canonical(key) {
                if name == key || !english_allowed(req, start, start + end, name) {
                    continue;
                }
                let ambiguous = crate::ime_joint::english::ambiguous(key)
                    && req.raw[start..start + end] == *key;
                result.push(Edge {
                    first_end: 0,
                    initials: 0,
                    end: start + end,
                    word: name.into(),
                    source: Kind::English,
                    frequency: if ambiguous { 100 } else { 10_000_000 },
                    touch: None,
                    completion: false,
                    tier: EXACT,
                    spatial: false,
                });
            }
        }
    }
    let mut tails = Vec::new();
    let mut swaps = Vec::new();
    let mut floor = 0;
    for pack in lex.packs() {
        let source = pack.kind;
        let wubi = matches!(source, Kind::Wubi86 | Kind::Wubi98);
        let enabled = match mode {
            // Wubi words tile the whole run: every offset is a potential word
            // start, so continuous multi-word input (khlgtrwu) never dead-ends.
            Mode::Keys(Scheme::Wubi86) => source == Kind::Wubi86,
            Mode::Keys(Scheme::Wubi98) => source == Kind::Wubi98,
            _ => !wubi,
        };
        if !enabled {
            continue;
        }
        let chinese = !wubi && source != Kind::English;
        let full = chinese && mode == Mode::Keys(Scheme::Full);
        if full
            && start == 0
            && (3..=8).contains(&raw.len())
            && raw.iter().all(u8::is_ascii_lowercase)
        {
            let code = raw
                .iter()
                .fold(0u64, |v, &b| v * 32 + u64::from(b - b'a' + 1));
            // Bounded expansion (librime-style: exact default, explicit
            // capped expansion): if context is available it already feeds
            // LM/history/personal ranking, but entries past the default
            // window never entered the lattice, so nothing downstream could
            // rescue them. Widen 8 -> 32 only when the bucket actually has
            // rows beyond 8 AND the policy permits using the previous text.
            // The scan still stops at the limit, and INITIAL tier keeps
            // full spellings ahead regardless of the widened score order.
            let limit = if pack.abbreviated_bucket(code) > 8
                && req.stamp.policy.permits(DataUse::Context)
                && !req.previous.is_empty()
            {
                32
            } else {
                8
            };
            for (word, frequency) in pack.abbreviated_capped(code, limit) {
                result.push(Edge {
                    first_end: 0,
                    initials: raw.len() as u8,
                    end: raw.len(),
                    word: word.into(),
                    frequency,
                    source,
                    touch: None,
                    completion: false,
                    // Short-code expansion: an abbreviation, never a typo.
                    tier: INITIAL,
                    spatial: false,
                });
            }
        }
        let mut budget = 64;
        let mut corrected = Vec::new();
        let mut mixed_budget = 128;
        // One legality scan per start offset, not per walked node: the answer
        // cannot change while the walk continues.
        let repair_forbidden = full && legally_segmented(&raw[start..]);
        if full {
            // Indexed lookup eligibility reads the complete suffix. Appending
            // a key can change it even when the earlier trie walk stopped.
            let end = start
                + raw[start..]
                    .iter()
                    .take(16)
                    .take_while(|b| b.is_ascii_lowercase())
                    .count();
            read = read.max(end + usize::from(end < start + 16));
            if !legally_segmented(&raw[start..end]) {
                indexed_prefixes(&req.raw[start..end], start, pack, &mut result);
            }
        }
        let mut stack = vec![Walk {
            initials: 0,
            first_end: 0,
            node: pack.root(),
            at: start,
            touch: None,
            odd: false,
            spatial: false,
            paired: false,
            fuzzy: false,
        }];
        while let Some(Walk {
            node,
            at,
            touch,
            spatial,
            odd,
            paired,
            initials,
            first_end,
            fuzzy,
        }) = stack.pop()
        {
            // A guessed repair is an edit that real touch evidence does not
            // back; coordinates confirm a substitution, so they stay allowed.
            let correction =
                touch.is_some() && req.touches.is_empty() && (!repair_forbidden || fuzzy);
            if initials > 0 {
                if mixed_budget == 0 {
                    continue;
                }
                mixed_budget -= 1;
            }
            if correction {
                if budget == 0 {
                    continue;
                }
                budget -= 1;
            }
            read = read.max(at + 2);
            let key = raw.get(at).map(u8::to_ascii_lowercase);
            let confirm = wubi && raw[at..] == *b" ";
            if at > start {
                // A Wubi posting at any code depth is an exact table match, so
                // it is offered mid-run (completion: false) and chainable with
                // the next word; the completion tail stays for pinyin/T9 only.
                let completion_gate =
                    wubi || mode == Mode::Nine || node.postings().next().is_none();
                if key.is_none() && !correction && completion_gate && !wubi {
                    node.tails(floor, |word, frequency| {
                        if source == Kind::English && !english_allowed(req, start, at, word) {
                            return floor;
                        }
                        floor = offer(
                            &mut tails,
                            Edge {
                                first_end: 0,
                                initials,
                                end: at,
                                word: word.into(),
                                source,
                                frequency,
                                touch,
                                completion: true,
                                tier: EXACT,
                                spatial,
                            },
                        );
                        floor
                    });
                }
                // Inspect at most 32 homophones per approximate state, never
                // limiting the exact channel with the correction budget.
                if correction {
                    // For a complete transposed spelling the character table's
                    // counts are all one. Truncating by posting order before LM
                    // scoring loses even the most common characters. Keep a
                    // bounded pool for the whole word, never a partial edit.
                    if !repair_forbidden
                        && start == 0
                        && at == raw.len()
                        && at >= 4
                        && touch == Some(TRANSPOSE_COST)
                        && !fuzzy
                    {
                        swaps.extend(node.postings().take(256).map(|(word, frequency)| Edge {
                            first_end: 0,
                            initials: 0,
                            end: at,
                            word: word.into(),
                            source,
                            frequency,
                            touch,
                            completion: false,
                            tier: INITIAL,
                            spatial: false,
                        }));
                        continue;
                    }
                    // The standalone nasal final en is shorter than the usual edit floor.
                    if at - start >= 3 || (&raw[start..at] == b"em" && node.ends_in_n()) {
                        corrected.extend(
                            node.postings()
                                .take(32)
                                .map(|(word, f)| (at, f, word, touch, fuzzy)),
                        );
                    }
                } else {
                    for (word, frequency) in node.postings() {
                        // Every pack share this walk, so the English gate must
                        // sit before both the completion and the exact channel.
                        if source == Kind::English && !english_allowed(req, start, at, word) {
                            continue;
                        }
                        if odd {
                            floor = offer(
                                &mut tails,
                                Edge {
                                    first_end: 0,
                                    initials,
                                    end: at,
                                    word: word.into(),
                                    source,
                                    frequency,
                                    touch,
                                    completion: true,
                                    tier: EXACT,
                                    spatial,
                                },
                            );
                            continue;
                        }
                        if source == Kind::English
                            && result.iter().any(|e| {
                                e.source == source
                                    && e.end == at
                                    && e.word.eq_ignore_ascii_case(word)
                                    && e.touch.is_none()
                            })
                        {
                            continue;
                        }
                        result.push(Edge {
                            first_end: if full && touch.is_none() && initials == 0 {
                                if first_end == 0 {
                                    at
                                } else {
                                    first_end
                                }
                            } else {
                                0
                            },
                            initials,
                            end: at + usize::from(confirm),
                            word: word.into(),
                            source,
                            frequency,
                            touch,
                            completion: false,
                            tier: EXACT,
                            spatial,
                        });
                    }
                }
            }
            let Some(key) = key else { continue };
            if let Some(next) = node.child(b' ').filter(|_| chinese) {
                let pos = at + usize::from(key == b'\'');
                if pos < raw.len() {
                    stack.push(Walk {
                        first_end: if first_end == 0 { at } else { first_end },
                        initials,
                        node: next,
                        at: pos,
                        touch,
                        odd: false,
                        spatial: false,
                        paired: false,
                        fuzzy,
                    });
                }
            }
            let double = match mode {
                Mode::Keys(scheme) if chinese && scheme != Scheme::Full => Some(scheme),
                _ => None,
            };
            if let Some(scheme) = double {
                // Existing planner resolves pair_options (including alternate zero
                // initials). Resolve one pair at a time, never choose a whole path.
                if paired {
                    continue;
                }
                let end = (at + 2).min(raw.len());
                let Some(code) = req.raw.get(at..end).map(str::to_ascii_lowercase) else {
                    continue;
                };
                let options: Vec<String> = if code.len() == 1 {
                    ime_pro::syllables()
                        .iter()
                        .filter(|s| {
                            ime_pro::encode(scheme, s).is_some_and(|pair| pair.starts_with(&code))
                        })
                        .map(|s| s.to_string())
                        .collect()
                } else {
                    ime_pro::plan(
                        req.stamp.policy,
                        &ime_pro::Config {
                            scheme,
                            ..Default::default()
                        },
                        &code,
                        false,
                    )
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|q| q.cost == 0)
                    .map(|q| q.text)
                    .collect()
                };
                for s in options {
                    if let Some(next) = s.bytes().try_fold(node, |n, b| n.child(b)) {
                        stack.push(Walk {
                            first_end,
                            initials,
                            node: next,
                            at: end,
                            touch,
                            odd: code.len() == 1,
                            spatial: false,
                            paired: true,
                            fuzzy,
                        });
                    }
                }
                continue;
            }
            if full && touch.is_none() && node.syllable_start() && mixed_budget > 0 {
                // An explicit segment must match through its boundary or EOF.
                read = read.max(at + 2 + 1 + 6 + 1);
                if let Some(initial) = mixed_initial(&raw[at..]) {
                    let end = at + initial.len();
                    let pos = end + usize::from(raw.get(end) == Some(&b'\''));
                    let mut singles = Vec::new();
                    for syllable in ime_pro::syllables()
                        .iter()
                        .filter(|s| s.starts_with(initial))
                    {
                        let Some(hit) = syllable.bytes().try_fold(node, |n, b| n.child(b)) else {
                            continue;
                        };
                        // A shortened syllable must end here, never continue into
                        // the same final. Keep both word and cross-word paths.
                        if let Some(next) = hit.child(b' ').filter(|_| pos < raw.len()) {
                            stack.push(Walk {
                                first_end: 0,
                                initials: initials + 1,
                                node: next,
                                at: pos,
                                touch: None,
                                odd: false,
                                spatial,
                                paired: false,
                                fuzzy,
                            });
                        }
                        // Consecutive initials need lexical support inside a word.
                        // Don't consume a letter in the middle of an unknown run.
                        if (at == start && start == 0 && end == raw.len())
                            || (at == start
                                && end < raw.len()
                                && !ime_pro::syllables()
                                    .iter()
                                    .any(|s| raw[pos..].starts_with(s.as_bytes())))
                        {
                            // Keep a leading initial selectable even when it
                            // cannot safely tile an unknown initials run.
                            // Completion prevents this edge from composing.
                            if at == start && start == 0 && raw.len() >= 4 && end < raw.len() {
                                for (word, frequency) in hit
                                    .postings()
                                    .take(64)
                                    .filter(|(word, _)| word.chars().count() == 1)
                                {
                                    offer(
                                        &mut singles,
                                        Edge {
                                            end,
                                            word: word.into(),
                                            source,
                                            frequency,
                                            first_end: 0,
                                            initials: initials + 1,
                                            touch: None,
                                            completion: true,
                                            spatial: false,
                                            tier: INITIAL,
                                        },
                                    );
                                }
                            }
                            continue;
                        }
                        for (word, frequency) in hit.postings() {
                            offer(
                                &mut singles,
                                Edge {
                                    end,
                                    word: word.into(),
                                    source,
                                    frequency,
                                    first_end: 0,
                                    initials: initials + 1,
                                    touch: None,
                                    completion: false,
                                    spatial: false,
                                    tier: INITIAL,
                                },
                            );
                        }
                    }
                    result.extend(singles);
                }
            }
            // Fuzzy matching replaces one complete legal syllable. Only a
            // posting or a syllable boundary may follow the replacement.
            if full
                && touch.is_none()
                && initials == 0
                && req.touches.is_empty()
                && node.syllable_start()
                && budget > 0
            {
                for syllable in ime_pro::syllables() {
                    if !raw[at..].starts_with(syllable.as_bytes()) {
                        continue;
                    }
                    let end = at + syllable.len();
                    let (initial, final_) = ime_pro::split(syllable);
                    for (group, &(a, b)) in ime_pro::FUZZY.iter().enumerate() {
                        let part = if group < 5 { initial } else { final_ };
                        let replacement = if part == a {
                            b
                        } else if part == b {
                            a
                        } else {
                            continue;
                        };
                        let (i, f) = if group < 5 {
                            (replacement, final_)
                        } else {
                            (initial, replacement)
                        };
                        // Validate against the shared inventory without allocating a query.
                        if !ime_pro::syllables().iter().any(|s| {
                            s.len() == i.len() + f.len() && s.starts_with(i) && &s[i.len()..] == f
                        }) {
                            continue;
                        }
                        let Some(hit) =
                            i.bytes().chain(f.bytes()).try_fold(node, |n, b| n.child(b))
                        else {
                            continue;
                        };
                        if budget == 0 {
                            break;
                        }
                        budget -= 1;
                        corrected.extend(
                            hit.postings()
                                .take(32)
                                .map(|(word, frequency)| (end, frequency, word, Some(-480), true)),
                        );
                        let pos = end + usize::from(raw.get(end) == Some(&b'\''));
                        if let Some(next) = hit.child(b' ').filter(|_| pos < raw.len()) {
                            stack.push(Walk {
                                node: next,
                                at: pos,
                                touch: Some(-480),
                                fuzzy: true,
                                spatial: false,
                                odd: false,
                                paired: false,
                                initials: 0,
                                first_end: 0,
                            });
                        }
                    }
                }
            }
            // One hard edit per path, shared with the spatial channel.
            if full
                && touch.is_none()
                && initials == 0
                && req.touches.is_empty()
                && budget > 0
                && raw[at].is_ascii_lowercase()
                && raw[start..at]
                    .iter()
                    .all(|b| b.is_ascii_lowercase() || *b == b'\'')
            {
                let mut push = |node, end, penalty| {
                    stack.push(Walk {
                        first_end: 0,
                        initials: 0,
                        node,
                        at: end,
                        touch: Some(penalty),
                        odd: false,
                        spatial: false,
                        paired: false,
                        fuzzy,
                    });
                };
                if let Some(&b) = raw
                    .get(at + 1)
                    .filter(|b| b.is_ascii_lowercase() && **b != key)
                {
                    if let Some(next) = node.child(b).and_then(|n| n.child(key)) {
                        push(next, at + 2, TRANSPOSE_COST);
                    }
                }
                for &near in ime_pro::key_slips(key) {
                    if let Some(next) = node.child(near) {
                        let nasal =
                            near == b'n' && !node.syllable_start() && ime_pro::nasal_typo(raw, at);
                        push(next, at + 1, if nasal { 0 } else { -900 });
                    }
                }
            }
            let letters = match key {
                b'z' if wubi => b"abcdefghijklmnopqrstuvwxyz".as_slice(),
                b'2'..=b'9' if mode == Mode::Nine => T9[(key - b'2') as usize],
                b'a'..=b'z' => std::slice::from_ref(&key),
                _ => continue,
            };
            for &k in letters {
                if let Some(next) = node.child(k) {
                    stack.push(Walk {
                        first_end,
                        initials,
                        node: next,
                        at: at + 1,
                        touch,
                        odd: false,
                        spatial,
                        paired: false,
                        fuzzy,
                    });
                }
            }
            if !wubi && touch.is_none() && key.is_ascii_lowercase() {
                for (k, penalty) in adjacent(req, at, key) {
                    if let Some(next) = node.child(k) {
                        stack.push(Walk {
                            first_end: 0,
                            initials,
                            node: next,
                            at: at + 1,
                            touch: Some(penalty),
                            odd: false,
                            spatial: true,
                            paired: false,
                            fuzzy,
                        });
                    }
                }
            }
        }
        corrected.sort_unstable_by(|a, b| b.cmp(a));
        result.extend(
            corrected
                .into_iter()
                .take(8)
                .map(|(end, frequency, word, touch, fuzzy)| Edge {
                    first_end: 0,
                    initials: 0,
                    end,
                    frequency,
                    word: word.into(),
                    source,
                    touch,
                    completion: false,
                    tier: if fuzzy { FUZZY } else { EXACT },
                    // Approximate-state postings are guesses, never touch evidence.
                    spatial: false,
                }),
        );
    }
    // An explicit uppercase run is a strong boundary even if its letters
    // also happen to parse as pinyin. Prefer an existing lexical spelling.
    if mode == Mode::Keys(Scheme::Full) && literal.is_ascii_uppercase() {
        let len = raw[start..]
            .iter()
            .take(NAME_SPAN)
            .take_while(|b| b.is_ascii_uppercase())
            .count();
        let end = start + len;
        if len >= 2
            && !result.iter().any(|e| {
                e.source == Kind::English && e.end == end && !e.completion && e.touch.is_none()
            })
        {
            result.push(Edge {
                end,
                first_end: 0,
                initials: 0,
                word: req.raw[start..end].into(),
                source: Kind::English,
                frequency: 10_000_000,
                touch: None,
                completion: false,
                tier: EXACT,
                spatial: false,
            });
        }
    }
    result.extend(tails);
    if !swaps.is_empty() {
        // A direct transposition may compete with initial-only expansions
        // but still cannot displace an exact spelling. Retain its edit cost.
        let score = lex.models().lexical_prior();
        swaps.sort_by_cached_key(|e| std::cmp::Reverse(score(e)));
        swaps.truncate(8);
        result.extend(swaps);
    }
    let full = mode == Mode::Keys(Scheme::Full);
    let acronym = if full
        && raw[start..]
            .iter()
            .take(NAME_SPAN)
            .any(u8::is_ascii_uppercase)
    {
        read = read.max(start + 2 * NAME_SPAN);
        (start..(start + NAME_SPAN).min(raw.len())).find(|&i| acronym_start(raw, i))
    } else {
        None
    };
    let ambiguous = full
        && start == 0
        && crate::ime_joint::english::ambiguous(req.raw)
        && result.iter().any(|e| {
            e.source == Kind::Pinyin
                && e.end == raw.len()
                && !e.completion
                && e.touch.is_none()
                && e.initials == 0
        });
    for edge in result.iter_mut() {
        classify(edge);
        let whole_english = edge.source == Kind::English
            && edge.end == raw.len()
            && !edge.completion
            && edge.touch.is_none()
            && edge.initials == 0;
        if edge.tier == EXACT
            && ((ambiguous && edge.source == Kind::English && !whole_english)
                || (edge.source == Kind::Pinyin && acronym.is_some_and(|i| i < edge.end)))
        {
            edge.tier = INITIAL;
        }
    }
    result.sort_unstable_by_key(|e| (e.end, e.completion, e.tier, std::cmp::Reverse(e.frequency)));
    (result, read)
}

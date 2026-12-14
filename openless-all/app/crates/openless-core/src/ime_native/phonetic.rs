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
}

fn adjacent(req: &Request<'_>, at: usize, key: u8) -> Vec<(u8, i64)> {
    let Some((_, point)) = req.touches.iter().find(|(pos, _)| *pos == at) else {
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
    decode_touch(req.stamp.policy, &Default::default(), *point, &priors, 3)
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
    odd: bool,
    paired: bool,
}

pub(super) const NAME_SPAN: usize = 16;
const TAIL_LIMIT: usize = 12;

pub(super) fn edges(req: &Request<'_>, lex: &impl Lexicon, start: usize) -> Vec<Edge> {
    let mode = req.stamp.mode;
    let raw = req.raw.as_bytes();
    let mut result = Vec::new();
    let literal = req.raw[start..].chars().next().unwrap();
    if !matches!(mode, Mode::Keys(k) if k.is_wubi())
        && !literal.is_ascii_alphabetic()
        && literal != '\''
        && !(mode == Mode::Nine && matches!(literal, '2'..='9'))
    {
        result.push(Edge {
            end: start + literal.len_utf8(),
            word: literal.into(),
            source: Kind::Literal,
            frequency: 1,
            touch: None,
            completion: false,
        });
    }
    // Conventional names may not occur in the English pack. Only match
    // contiguous ASCII; the graph still decides both token boundaries.
    if mode == Mode::Keys(Scheme::Full) && literal.is_ascii_alphabetic() {
        let len = raw[start..]
            .iter()
            .take(NAME_SPAN)
            .take_while(|b| b.is_ascii_alphabetic())
            .count();
        let folded = req.raw[start..start + len].to_ascii_lowercase();
        for end in 2..=len {
            let key = &folded[..end];
            if let Some(name) = crate::ime_joint::english::canonical(key) {
                if name == key {
                    continue;
                }
                let ambiguous = crate::ime_joint::english::ambiguous(key)
                    && req.raw[start..start + end] == *key;
                result.push(Edge {
                    end: start + end,
                    word: name.into(),
                    source: Kind::English,
                    frequency: if ambiguous { 100 } else { 10_000_000 },
                    touch: None,
                    completion: false,
                });
            }
        }
    }
    let mut remaining = TAIL_LIMIT;
    for pack in lex.packs() {
        let source = pack.kind;
        let wubi = matches!(source, Kind::Wubi86 | Kind::Wubi98);
        let enabled = match mode {
            Mode::Keys(Scheme::Wubi86) => source == Kind::Wubi86 && start == 0,
            Mode::Keys(Scheme::Wubi98) => source == Kind::Wubi98 && start == 0,
            _ => !wubi,
        };
        if !enabled {
            continue;
        }
        let chinese = !wubi && source != Kind::English;
        let mut stack = vec![Walk {
            node: pack.root(),
            at: start,
            touch: None,
            odd: false,
            paired: false,
        }];
        while let Some(Walk {
            node,
            at,
            touch,
            odd,
            paired,
        }) = stack.pop()
        {
            let key = raw.get(at).map(u8::to_ascii_lowercase);
            let confirm = wubi && raw[at..] == *b" ";
            if at > start && (!wubi || key.is_none() || confirm) {
                for completion in [false, true] {
                    // Do not enumerate whole subtries for a complete syllable.
                    // Share one budget across packs and alternate traversals.
                    if completion
                        && (key.is_some()
                            || remaining == 0
                            || (!wubi && node.postings(false).next().is_some()))
                    {
                        continue;
                    }
                    let partial = completion || odd;
                    let limit = if partial { remaining } else { usize::MAX };
                    for (word, frequency) in node.postings(completion).take(limit) {
                        if partial {
                            remaining -= 1;
                        }
                        if source == Kind::English
                            && !partial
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
                            end: at + usize::from(confirm),
                            word: word.into(),
                            source,
                            frequency,
                            touch,
                            completion: completion || odd,
                        });
                    }
                }
            }
            let Some(key) = key else { continue };
            if let Some(next) = node.child(b' ').filter(|_| chinese) {
                let pos = at + usize::from(key == b'\'');
                if pos < raw.len() {
                    stack.push(Walk {
                        node: next,
                        at: pos,
                        touch,
                        odd: false,
                        paired: false,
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
                            node: next,
                            at: end,
                            touch,
                            odd: code.len() == 1,
                            paired: true,
                        });
                    }
                }
                continue;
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
                        node: next,
                        at: at + 1,
                        touch,
                        odd: false,
                        paired: false,
                    });
                }
            }
            if !wubi && touch.is_none() && key.is_ascii_lowercase() {
                for (k, penalty) in adjacent(req, at, key) {
                    if let Some(next) = node.child(k) {
                        stack.push(Walk {
                            node: next,
                            at: at + 1,
                            touch: Some(penalty),
                            odd: false,
                            paired: false,
                        });
                    }
                }
            }
        }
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
                word: req.raw[start..end].into(),
                source: Kind::English,
                frequency: 10_000_000,
                touch: None,
                completion: false,
            });
        }
    }
    result
}

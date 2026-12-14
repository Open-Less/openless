use super::{
    phonetic::{self, Edge},
    *,
};
use std::{cmp::Reverse, collections::HashSet};
const BEAM: usize = 32;

// Only lexical edges are reusable. L1 must run again after a context change.
#[derive(Default)]
pub(super) struct Cache {
    stamp: Option<Stamp>,
    raw: String,
    edges: Vec<Vec<Edge>>,
    pub reused: usize,
}
impl Cache {
    fn update(&mut self, req: &Request<'_>, lex: &impl Lexicon) {
        let s = req.stamp;
        let compatible = self.stamp.is_some_and(|old| {
            old.scope.session_id == s.scope.session_id
                && old.scope.editor_generation == s.scope.editor_generation
                && old.generation == s.generation
                && old.mode == s.mode
                && old.policy == s.policy
        });
        let common = self
            .raw
            .bytes()
            .zip(req.raw.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        // A syllable takes at most two double keys per indexed letter;
        // leave a lookahead byte for confirmations and unfinished tails.
        let span = lex.packs().map(|p| p.depth).max().unwrap_or(0) * 2 + 1;
        let keep = if compatible
            && req.touches.is_empty()
            && !matches!(s.mode,Mode::Keys(k) if k.is_wubi())
        {
            common.saturating_sub(span)
        } else {
            0
        };
        self.reused = keep;
        self.edges.truncate(keep);
        for at in keep..req.raw.len() {
            self.edges.push(if req.raw.is_char_boundary(at) {
                phonetic::edges(req, lex, at)
            } else {
                vec![]
            });
        }
        self.raw = req.raw.into();
        self.stamp = req.touches.is_empty().then_some(s);
    }
}

#[derive(Clone, Default)]
struct Path {
    text: String,
    last: Option<(String, Kind)>,
    score: i64,
    edited: bool,
    languages: u8,
    completion: bool,
}
fn prune(paths: &mut Vec<Path>) {
    paths.sort_by(|a, b| {
        (a.completion, Reverse(a.score), &a.text, a.edited).cmp(&(
            b.completion,
            Reverse(b.score),
            &b.text,
            b.edited,
        ))
    });
    let mut classes = HashSet::new();
    let mut protected = Vec::new();
    let mut rest = Vec::new();
    for p in paths.drain(..) {
        if classes.insert((p.edited, p.languages, p.completion)) {
            protected.push(p)
        } else if rest.len() < BEAM {
            rest.push(p)
        }
    }
    paths.extend(protected.into_iter().chain(rest).take(BEAM));
}

pub(super) fn search(req: &Request<'_>, lex: &impl Lexicon, cache: &mut Cache) -> Vec<Choice> {
    cache.update(req, lex);
    let n = req.raw.len();
    let mut graph = vec![vec![]; n + 1];
    graph[0].push(Path::default());
    let mut choices = Vec::new();
    for at in 0..=n {
        let mut beam = std::mem::take(&mut graph[at]);
        prune(&mut beam);
        for path in beam {
            let last = path.last.as_ref().map(|(w, k)| (w.as_str(), *k));
            if let Some((_, source)) = last {
                choices.push(Choice {
                    id: CandidateId(0),
                    text: path.text.clone(),
                    bytes: 0..at,
                    source,
                    score: path.score,
                    completion: path.completion,
                });
            }
            if at == n || path.completion {
                continue;
            }
            if req.raw.as_bytes()[at] == b'\''
                && last.is_some()
                && req.raw.as_bytes()[at - 1] != b'\''
            {
                graph[at + 1].push(path);
                continue;
            }
            for edge in &cache.edges[at] {
                if path.edited && edge.touch.is_some() {
                    continue;
                }
                let target = &mut graph[edge.end];
                target.push(Path {
                    text: format!("{}{}", path.text, edge.word),
                    last: Some((edge.word.clone(), edge.source)),
                    score: path.score + rank::l1(req, last, edge),
                    edited: path.edited || edge.touch.is_some(),
                    languages: path.languages | if edge.source == Kind::English { 1 } else { 2 },
                    completion: edge.completion,
                });
                if target.len() >= BEAM * 4 {
                    prune(target)
                }
            }
        }
    }
    choices.sort_by(|a, b| {
        (
            Reverse(a.bytes.end),
            a.completion,
            Reverse(a.score),
            &a.text,
        )
            .cmp(&(
                Reverse(b.bytes.end),
                b.completion,
                Reverse(b.score),
                &b.text,
            ))
    });
    let mut seen = HashSet::new();
    choices.retain(|c| seen.insert((c.bytes.end, c.text.clone())));
    choices.truncate(BEAM * 2);
    for (i, c) in choices.iter_mut().enumerate() {
        c.id = CandidateId(i as u64 + 1);
    }
    choices
}

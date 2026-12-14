//! Offline only. Observe generated arcs without sending a reference to inference.
//! This is an upper bound on the *observed* lattice, not a dictionary oracle.
use super::*;
use std::collections::BTreeSet;

struct Arc {
    end: usize,
    text: String,
    english: bool,
    strong: bool,
    scope: mixed::Scope,
}

#[derive(Default)]
pub(super) struct Probe {
    arcs: BTreeMap<usize, Vec<Arc>>,
    pub(super) finalists: Vec<(String, usize)>,
    pub(super) terminal: BTreeSet<String>,
}

impl Probe {
    pub(super) fn edge(
        &mut self,
        start: usize,
        end: usize,
        text: &str,
        latin: bool,
        trusted: bool,
        scope: mixed::Scope,
    ) {
        self.arcs.entry(start).or_default().push(Arc {
            end,
            text: text.to_owned(),
            english: latin,
            strong: trusted,
            scope,
        });
    }

    // At each byte offset retain every matching target boundary and future-equivalent
    // language state, without LM or beam pruning. Relaxation permits literal ASCII
    // spans and any case, but cannot fabricate a Chinese reading.
    fn reaches(&self, raw: &str, target: &str, relaxed: bool) -> Option<bool> {
        if !raw.is_ascii() || raw.len() > 128 || self.arcs.is_empty() {
            return None;
        }
        let mut states = vec![BTreeSet::new(); raw.len() + 1];
        states[0].insert((0, 0u8, true, false));
        for i in 0..raw.len() {
            if states[i].len() > 1024 {
                return None;
            }
            for (pos, count, trusted, latin) in std::mem::take(&mut states[i]) {
                let suffix = &target[pos..];
                if relaxed
                    && suffix
                        .as_bytes()
                        .first()
                        .is_some_and(|b| b.eq_ignore_ascii_case(&raw.as_bytes()[i]))
                {
                    states[i + 1].insert((pos + 1, 0, true, false));
                }
                for Arc {
                    end,
                    text,
                    english,
                    strong,
                    scope,
                } in self.arcs.get(&i).into_iter().flatten()
                {
                    if !scope.allows(&target[..pos], count, latin) {
                        continue;
                    }
                    if *english && (count >= 3 || (count > 0 && (!trusted || !strong))) {
                        continue;
                    }
                    let gap = usize::from(*english && latin);
                    if gap == 1 && !suffix.starts_with(' ') {
                        continue;
                    }
                    if suffix[gap..].starts_with(text) {
                        states[*end].insert((
                            pos + gap + text.len(),
                            count + u8::from(*english),
                            trusted && (!english || *strong),
                            *english,
                        ));
                    }
                }
            }
        }
        Some(states[raw.len()].iter().any(|s| s.0 == target.len()))
    }
}

impl Lexicon {
    pub(in crate::ime_host_bridge) fn replay_diagnostic(
        &self,
        raw: &str,
        native: &[String],
        target: &str,
    ) -> serde_json::Value {
        let mut probe = Probe::default();
        let model = crate::ime_compact_lm::snapshot();
        let rows = self.decode(raw, native, false, model.as_deref(), Some(&mut probe));
        let graph = rows.iter().position(|r| r.text == target).map(|i| i + 1);
        let beam = probe
            .finalists
            .iter()
            .find_map(|(s, rank)| (s == target).then_some(*rank));
        let reachable = if graph.is_some() {
            Some(true)
        } else {
            probe.reaches(raw, target, false)
        };
        let relaxed = if reachable == Some(true) {
            Some(true)
        } else {
            probe.reaches(raw, target, true)
        };
        let stage = match (graph, beam, reachable, relaxed) {
            (Some(_), _, _, _) => "graph",
            (_, Some(_), _, _) => "exit",
            (_, _, Some(true), _) if probe.terminal.contains(target) => "terminal_score",
            (_, _, Some(true), _) => "prefix_beam",
            (_, _, Some(false), Some(true)) => "latin_or_case",
            (_, _, Some(false), Some(false)) => "missing_reading_or_span",
            _ => "unknown",
        };
        // Counterfactual, not a second mutually exclusive cause: LM scores also
        // affect pruning at intermediate offsets.
        let without_lm =
            (model.is_some() && reachable == Some(true) && graph.is_none()).then(|| {
                self.decode(raw, native, false, None, None)
                    .iter()
                    .any(|r| r.text == target)
            });
        serde_json::json!({"stage":stage,"graph_hit_without_lm":without_lm,"reachable":reachable,"relaxed":relaxed,"rank_beam":beam,"rank_graph":graph})
    }
}

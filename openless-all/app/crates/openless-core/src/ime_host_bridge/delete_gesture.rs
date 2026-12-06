//! Continuous delete/recall journal. Every delta is a new sole-arbiter transaction.
//! No compensating rollback on unknown outcomes; exact native readback arms each next delta.
use super::*;
use unicode_segmentation::UnicodeSegmentation;

pub(super) struct Journal {
    original: String,
    boundaries: Vec<usize>,
    current_start: usize,
    caret: usize,
    evidence: HostState,
    expected_document: String,
    pending: bool,
    words: bool,
}
fn prefix(doc: &str, count: usize) -> String {
    doc.chars().take(count).collect()
}
fn suffix(doc: &str, start: usize) -> String {
    doc.chars().skip(start).collect()
}
fn boundaries(doc: &str, caret: usize, words: bool) -> Vec<usize> {
    let mut result = vec![caret];
    let mut before = prefix(doc, caret);
    while !before.is_empty() && result.len() <= 128 {
        let count = if words {
            let trimmed = before.trim_end_matches(char::is_whitespace);
            let spaces = before.chars().count() - trimmed.chars().count();
            let ascii = trimmed
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '\'')
                .count();
            let word = if ascii > 0 {
                ascii
            } else {
                lexicon::word_suffix(trimmed)
            };
            spaces
                + if word > 0 {
                    word
                } else {
                    trimmed
                        .graphemes(true)
                        .next_back()
                        .map(|g| g.chars().count())
                        .unwrap_or(0)
                }
        } else {
            before.graphemes(true).next_back().unwrap().chars().count()
        };
        let desired = before.chars().count() - count;
        // A dictionary/ASCII suffix may begin inside a grapheme (e.g. a Unicode
        // prepend character). Widen only to a complete grapheme, never split it.
        let next = before
            .graphemes(true)
            .scan(0, |offset, g| {
                *offset += g.chars().count();
                Some(*offset)
            })
            .take_while(|&offset| offset <= desired)
            .last()
            .unwrap_or(0);
        result.push(next);
        before = prefix(&before, next);
    }
    result
}
impl Controller {
    pub(super) fn delete_gesture(
        &mut self,
        steps: u16,
        words: bool,
        host: &mut impl HostExecutor,
        events: &mut Vec<Event>,
    ) -> Result<(), Error> {
        if steps > 128 {
            return Err(Error::Limit);
        }
        if !self.composition.is_empty() {
            return Err(Error::Busy);
        }
        if !self.transaction.policy().permits(tx::DataUse::Context) {
            return Err(Error::PrivacyDenied);
        }
        let current = host.inspect()?;
        self.undo_host_state(current)?;
        let doc = host.daily_document(current)?;
        if !short_text(&doc, 4096) || current.selection.start != current.selection.end {
            return Err(Error::InvalidInput);
        }
        let caret = current.selection.start as usize;
        let legal_caret = caret == 0
            || doc
                .graphemes(true)
                .scan(0, |offset, g| {
                    *offset += g.chars().count();
                    Some(*offset)
                })
                .any(|offset| offset == caret);
        if !legal_caret {
            self.delete_journal = None;
            return Err(Error::InvalidInput);
        }
        if self.delete_journal.is_none() {
            self.advanced(self.transaction.scope().into())?;
            self.inspect(host)?;
            self.delete_journal = Some(Journal {
                original: doc.clone(),
                boundaries: boundaries(&doc, current.selection.start as usize, words),
                current_start: current.selection.start as usize,
                caret: current.selection.start as usize,
                evidence: current,
                expected_document: doc.clone(),
                pending: false,
                words,
            });
        }
        let j = self.delete_journal.as_ref().ok_or(Error::InvalidState)?;
        if j.pending || j.evidence != current || j.expected_document != doc || j.words != words {
            self.delete_journal = None;
            return Err(Error::StaleScope);
        }
        let start = j.boundaries[(steps as usize).min(j.boundaries.len() - 1)];
        if start == j.current_start {
            return Ok(());
        }
        let expected_document = prefix(&j.original, start) + suffix(&j.original, j.caret).as_str();
        let restoring = start > j.current_start;
        let text: String = j
            .original
            .chars()
            .skip(j.current_start)
            .take(start.saturating_sub(j.current_start))
            .collect();
        let expected: String = doc
            .chars()
            .skip(start)
            .take(j.current_start.saturating_sub(start))
            .collect();
        // Fresh local empty snapshot, from authoritative host evidence, never UI text/ranges.
        self.transaction.refresh(
            current.selection.start as usize..current.selection.end as usize,
            "",
            "",
            "",
        )?;
        self.document_revision = current.document_revision;
        if restoring {
            self.transaction.prepare_daily(
                tx::WriteKind::Suggestion,
                text,
                String::new(),
                start,
            )?;
        } else {
            self.transaction
                .prepare_delete(start..current.selection.start as usize, expected)?;
        }
        self.expire(host);
        let tx::Dispatch::Write(write) = self.transaction.host_write(
            self.transaction.scope(),
            self.transaction.replace_anchor(),
            tx::Target::Verified,
        )?
        else {
            return Err(Error::InvalidState);
        };
        let token = write.token;
        self.active_write = Some((write.scope, write.candidate_id, write.kind));
        host.bind_scope(Some(write.scope.into()));
        let j = self.delete_journal.as_mut().ok_or(Error::InvalidState)?;
        j.current_start = start;
        j.expected_document = expected_document;
        j.pending = true;
        events.push(Event::WriteDispatched {
            token: token.into(),
        });
        if let HostOutcome::Immediate(outcome) = host.write_once(current, write) {
            self.ack(token, outcome, host, events)?;
        }
        Ok(())
    }
    pub(super) fn arm_delete_gesture(&mut self, host: &mut impl HostExecutor) -> Result<(), Error> {
        let current = host.inspect()?;
        self.undo_host_state(current)?;
        let doc = host.daily_document(current)?;
        let j = self.delete_journal.as_mut().ok_or(Error::InvalidState)?;
        if !j.pending
            || self.transaction.phase() != tx::Phase::Acked
            || current.editor != j.evidence.editor
            || current.document_revision <= j.evidence.document_revision
            || current.selection.start as usize != j.current_start
            || current.selection.end != current.selection.start
            || doc != j.expected_document
        {
            self.delete_journal = None;
            return Err(Error::StaleScope);
        }
        j.pending = false;
        j.evidence = current;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boundaries_never_split_graphemes_and_word_mode_uses_lexicon() {
        assert_eq!(boundaries("a👩🏽‍💻e\u{301}", 7, false), vec![7, 5, 1, 0]);
        assert_eq!(boundaries("hello world ", 12, true), vec![12, 6, 0]);
        assert_eq!(boundaries("\u{600}hello", 6, true), vec![6, 0]);
        assert_eq!(boundaries("a\u{301}", 2, true), vec![2, 0]);
        let b = boundaries("计算机", 3, true);
        assert_eq!(b.last(), Some(&0));
        assert!(b.len() < 4);
    }
}

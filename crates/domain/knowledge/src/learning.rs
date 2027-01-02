use super::*;

fn applies(language: Option<&LanguageTag>, target: Option<&LanguageTag>) -> bool {
    language.is_none() || language == target
}

pub fn active_terms(s: &KnowledgeState, language: Option<&LanguageTag>) -> Vec<String> {
    let mut words = Vec::new();
    for v in &s.vocabulary {
        if !v.enabled || !applies(v.language.as_ref(), language) {
            continue;
        }
        let mut presets = s
            .vocabulary_presets
            .iter()
            .filter(|p| p.entries.contains(&v.id))
            .peekable();
        if (presets.peek().is_none() || presets.any(|p| p.enabled)) && !words.contains(&v.term) {
            words.push(v.term.clone());
        }
    }
    words
}

fn word(c: char) -> bool {
    c.is_ascii_alphabetic() || matches!(c, '_' | '-' | '\'')
}

pub(super) fn pattern(source: &str) -> Option<regex::Regex> {
    regex::RegexBuilder::new(source)
        .size_limit(1 << 20)
        .build()
        .ok()
        .filter(|r| !r.is_match(""))
}

pub fn correct(s: &KnowledgeState, text: &str, language: Option<&LanguageTag>) -> String {
    let mut output = String::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let previous = text[..text.len() - rest.len()].chars().next_back();
        let rule = s
            .corrections
            .iter()
            .filter(|rule| {
                if rule.is_regex
                    || !rule.enabled
                    || rule.original.is_empty()
                    || !applies(rule.language.as_ref(), language)
                {
                    return false;
                }
                let Some((candidate, tail)) = rest.split_at_checked(rule.original.len()) else {
                    return false;
                };
                if !candidate.eq_ignore_ascii_case(&rule.original) {
                    return false;
                }
                !(word(first) && previous.is_some_and(word)
                    || rule.original.ends_with(word) && tail.starts_with(word))
            })
            .max_by_key(|rule| rule.original.len());
        if let Some(rule) = rule {
            output.push_str(&rule.replacement);
            rest = &rest[rule.original.len()..];
        } else {
            output.push(first);
            rest = &rest[first.len_utf8()..];
        }
    }
    for rule in s
        .corrections
        .iter()
        .filter(|r| r.is_regex && r.enabled && applies(r.language.as_ref(), language))
    {
        if let Some(re) = pattern(&rule.original)
            && let std::borrow::Cow::Owned(updated) = re.replace_all(&output, &rule.replacement)
        {
            output = updated;
        }
    }
    output
}

pub(super) fn sensitive(text: &str) -> bool {
    let lower = text.to_lowercase();
    [
        "token=",
        "password",
        "secret",
        "api_key",
        "api key",
        "access key",
        "private key",
        "passphrase",
        "token:",
        "token =",
        "api-key",
        "bearer ",
        "sk-",
        "@",
        "https://",
        "http://",
        "密码",
        "密碼",
        "验证码",
    ]
    .iter()
    .any(|s| lower.contains(s))
}

pub(super) fn private_text(normalized: &str) -> bool {
    use std::sync::LazyLock;
    static RISK: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
        r"www\.|file:|\b(?:authorization|passwd|access[ _-]?token|apikey)\b|驗證碼|私鑰|私钥|(?:\d[ -]?){7}|[a-z0-9_-]{20}|(?:^|\s)(?:/|[a-z]:\\)"
    ).unwrap()
    });
    sensitive(normalized) || RISK.is_match(normalized)
}

/// Only the configured dictionary can supply static spelling hints. The
/// rendered block is shared by the editor and the live language model.
pub fn glossary(library: &KnowledgeState, language: Option<&LanguageTag>) -> Option<String> {
    use unicode_normalization::UnicodeNormalization;
    let mut terms = std::collections::BTreeMap::new();
    for term in active_terms(library, language) {
        let word = term.trim();
        if word.is_empty() || word.chars().count() > 128 || word.chars().any(|c| c.is_control()) {
            continue;
        }
        let folded = word.nfkc().flat_map(char::to_lowercase).collect::<String>();
        if private_text(&folded)
            || folded.contains(['<', '>', '/', '\\', ':', '='])
            || folded.starts_with("ghp_")
        {
            continue;
        }
        terms
            .entry(folded)
            .or_insert_with(|| word.replace('&', "&amp;"));
        if terms.len() > 120 {
            terms.pop_last();
        }
    }
    (!terms.is_empty()).then(|| {
        format!(
            "<glossary>{}</glossary>",
            terms.into_values().collect::<Vec<_>>().join("、")
        )
    })
}

fn unsafe_change(text: &str) -> bool {
    text.chars()
        .any(|c| c.is_numeric() || "零一二三四五六七八九十百千万亿不没沒無无非别別".contains(c))
        || text.split_whitespace().any(|w| {
            matches!(
                w.to_ascii_lowercase().as_str(),
                "no" | "never" | "not" | "neither" | "nor"
            ) || w.ends_with("n't")
        })
}

/// Work in Unicode scalar positions within the observed insertion. For Latin text, expand
/// a partial-token correction to its two complete spellings.
fn difference(before: &str, after: &str, cursor: usize) -> Option<(String, String)> {
    if before == after
        || before.len().max(after.len()) > 65536
        || sensitive(before)
        || sensitive(after)
    {
        return None;
    }
    let a: Vec<_> = before.chars().collect();
    let b: Vec<_> = after.chars().collect();
    if cursor > b.len() {
        return None;
    }
    let mut left = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let mut tail = a[left..]
        .iter()
        .rev()
        .zip(b[left..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    if cursor.saturating_add(32) < left || cursor > (b.len() - tail) + 32 {
        return None;
    }
    while left > 0
        && word(a[left - 1])
        && (a.get(left).is_some_and(|c| word(*c)) || b.get(left).is_some_and(|c| word(*c)))
    {
        left -= 1;
    }
    while tail > 0
        && word(a[a.len() - tail])
        && (a[..a.len() - tail].last().is_some_and(|c| word(*c))
            || b[..b.len() - tail].last().is_some_and(|c| word(*c)))
    {
        tail -= 1;
    }
    let old = a[left..a.len() - tail]
        .iter()
        .collect::<String>()
        .trim()
        .to_owned();
    let new = b[left..b.len() - tail]
        .iter()
        .collect::<String>()
        .trim()
        .to_owned();
    if new == old
        || new.is_empty()
        || unsafe_change(&old)
        || unsafe_change(&new)
        || [&old, &new].iter().any(|v| {
            v.chars().count() > 48
                || v.split_whitespace().count() > 4
                || v.chars()
                    .any(|c| !word(c) && !c.is_alphabetic() && c != ' ')
        })
    {
        return None;
    }
    Some((old, new))
}

/// A committed review links a new rule or entry to the specific observed edit.
pub struct Review {
    pub state: KnowledgeState,
    pub source: KnowledgeSuggestion,
    pub applied: Option<KnowledgeChange>,
}

impl Library<'_> {
    /// The cursor is relative to the observed insertion. The host ends observation on focus loss.
    pub async fn observe(
        &self,
        revision: Revision,
        before: &str,
        after: &str,
        cursor: usize,
        language: Option<LanguageTag>,
    ) -> State {
        self.observe_for(revision, None, before, after, cursor, language)
            .await
    }
    pub async fn observe_for(
        &self,
        revision: Revision,
        record: Option<RecordId>,
        before: &str,
        after: &str,
        cursor: usize,
        language: Option<LanguageTag>,
    ) -> State {
        let s = self.snapshot(revision).await?;
        let Some((original, replacement)) = difference(before, after, cursor) else {
            return Ok(s);
        };
        if replacement.chars().count() > self.max_phrase
            || original.chars().count() > self.max_phrase
        {
            return Ok(s);
        }
        let mut suggestions = Vec::new();
        if !original.is_empty()
            && !s
                .corrections
                .iter()
                .any(|r| r.original == original && r.language == language)
        {
            suggestions.push(SuggestedChange::Correction {
                original,
                replacement: replacement.clone(),
                language: language.clone(),
            });
        }
        if replacement.chars().count() > 1
            && !s
                .vocabulary
                .iter()
                .any(|v| v.term == replacement && v.language == language)
        {
            suggestions.push(SuggestedChange::Vocabulary {
                term: replacement,
                language,
            });
        }
        let mut changes = Vec::new();
        for change in suggestions {
            if s.suggestions
                .iter()
                .any(|v| v.record == record && v.change == change)
            {
                continue;
            }
            let id = if let Some(ids) = self.offer_ids {
                if ids[0] == ids[1] || s.suggestions.iter().any(|row| ids.contains(&row.id)) {
                    return Err(KnowledgeStoreError::InvalidChange.into());
                }
                ids.get(changes.len())
                    .ok_or(KnowledgeStoreError::InvalidChange)?
                    .0
            } else {
                next_id(s.suggestions.iter().map(|v| v.id.0))?
                    .checked_add(changes.len() as u64)
                    .ok_or(KnowledgeStoreError::InvalidChange)?
            };
            changes.push(KnowledgeChange::AddSuggestion(KnowledgeSuggestion {
                record,
                id: SuggestionId(id),
                change,
            }));
        }
        if changes.is_empty() {
            return Ok(s);
        }
        self.commit(
            s,
            KnowledgeCommit {
                expected_revision: revision,
                changes,
            },
        )
        .await
    }

    /// Commit the accepted change and its source suggestion together in one revision.
    pub async fn review(
        &self,
        revision: Revision,
        id: SuggestionId,
        accept: bool,
    ) -> Result<Review, LibraryError> {
        let s = self.snapshot(revision).await?;
        let item = s
            .suggestions
            .iter()
            .find(|v| v.id == id)
            .cloned()
            .ok_or(KnowledgeStoreError::NotFound)?;
        let mut applied = None;
        if accept {
            match item.change.clone() {
                SuggestedChange::Vocabulary { term, language } => {
                    if !s
                        .vocabulary
                        .iter()
                        .any(|v| v.term == term && v.language == language)
                    {
                        applied = Some(KnowledgeChange::SaveVocabulary(VocabularyEntry {
                            learned: true,
                            id: VocabularyId(next_id(s.vocabulary.iter().map(|v| v.id.0))?),
                            term,
                            language,
                            enabled: true,
                            note: None,
                            hits: 0,
                            pronunciation: None,
                        }));
                    }
                }
                SuggestedChange::Correction {
                    original,
                    replacement,
                    language,
                } => {
                    if s.corrections
                        .iter()
                        .any(|v| v.original == original && v.language == language)
                    {
                        return Err(KnowledgeStoreError::InvalidChange.into());
                    }
                    applied = Some(KnowledgeChange::SaveCorrection(CorrectionRule {
                        learned: true,
                        is_regex: false,
                        id: CorrectionId(next_id(s.corrections.iter().map(|v| v.id.0))?),
                        original,
                        replacement,
                        language,
                        enabled: true,
                    }));
                }
            }
        }
        let mut changes = vec![KnowledgeChange::RemoveSuggestion(id)];
        changes.extend(applied.clone());
        let state = self
            .commit(
                s,
                KnowledgeCommit {
                    expected_revision: revision,
                    changes,
                },
            )
            .await?;
        Ok(Review {
            state,
            source: item,
            applied,
        })
    }
}

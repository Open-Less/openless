//! A selection carries the group version the user saw, even if the active group changes.

use super::{import::ImportPreview, DictionaryEntry, VocabPreset, LEARNED_VOCAB_NOTE};
use crate::{CorrectionRule, RuleSource};
use std::collections::HashSet;

#[derive(Default)]
pub struct VocabularySnapshot {
    pub groups: Vec<VocabPreset>,
    pub active: Option<String>,
    pub words: Vec<DictionaryEntry>,
    pub rules: Vec<CorrectionRule>,
    pub official: Vec<VocabPreset>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum WordFilter {
    #[default]
    All,
    Learned,
    Manual,
}

#[derive(Clone)]
pub enum WordRemoval {
    Entries(HashSet<String>),
    Group {
        expected: VocabPreset,
        indexes: HashSet<usize>,
    },
}

#[derive(Clone)]
pub enum WordTarget {
    Entry { id: String, was_disabled: bool },
    Group { expected: VocabPreset, index: usize },
}

pub struct ImportSummary {
    pub added: usize,
    pub skipped: usize,
}

impl DictionaryEntry {
    pub fn is_learned(&self) -> bool {
        self.note.as_deref() == Some(LEARNED_VOCAB_NOTE)
    }
}

impl VocabularySnapshot {
    pub fn current(&self) -> Option<&VocabPreset> {
        let id = self.active.as_ref()?;
        self.groups.iter().find(|g| g.id == *id)
    }

    pub fn matching_words(&self, query: &str, filter: WordFilter) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        self.words
            .iter()
            .enumerate()
            .filter(|(_, word)| match filter {
                WordFilter::All => true,
                WordFilter::Learned => word.is_learned(),
                WordFilter::Manual => !word.is_learned(),
            })
            .filter(|(_, word)| query.is_empty() || word.phrase.to_lowercase().contains(&query))
            .map(|(i, _)| i)
            .collect()
    }

    pub fn manual_import(&self, phrase: &str, templates: &HashSet<usize>) -> ImportPreview {
        let phrase = phrase.trim();
        let mut words = Vec::new();
        if !phrase.is_empty() {
            words.push(phrase.to_owned());
        }
        for (i, preset) in self.official.iter().enumerate() {
            if templates.contains(&i) {
                words.extend_from_slice(&preset.phrases);
            }
        }
        ImportPreview { words, skipped: 0 }
    }

    pub fn edit_target(&self, index: usize) -> Option<WordTarget> {
        let entry = self.words.get(index)?;
        Some(match self.current() {
            Some(group) => WordTarget::Group {
                expected: group.clone(),
                index,
            },
            None => WordTarget::Entry {
                id: entry.id.clone(),
                was_disabled: !entry.enabled,
            },
        })
    }

    pub fn removal(&self, ids: HashSet<String>) -> WordRemoval {
        match self.current() {
            None => WordRemoval::Entries(ids),
            Some(group) => WordRemoval::Group {
                expected: group.clone(),
                indexes: self
                    .words
                    .iter()
                    .enumerate()
                    .filter_map(|(i, word)| ids.contains(&word.id).then_some(i))
                    .collect(),
            },
        }
    }

    pub fn learned_rules(&self) -> impl Iterator<Item = &CorrectionRule> {
        self.rules
            .iter()
            .filter(|r| r.source == RuleSource::Learned)
    }

    pub fn rule_indexes(&self, learned_only: bool) -> Vec<usize> {
        self.rules
            .iter()
            .enumerate()
            .filter(|(_, rule)| !learned_only || rule.source == RuleSource::Learned)
            .map(|(i, _)| i)
            .collect()
    }
}

#[derive(Clone)]
pub struct GroupDraft {
    pub(crate) expected: Option<VocabPreset>,
    pub(crate) id: String,
}

impl GroupDraft {
    pub fn new(existing: Option<VocabPreset>) -> Self {
        let id = existing
            .as_ref()
            .map(|g| g.id.clone())
            .unwrap_or_else(|| format!("user-{}", uuid::Uuid::new_v4().simple()));
        Self {
            expected: existing,
            id,
        }
    }
}

pub fn edited_phrase(text: &str) -> Option<String> {
    let phrase = text.trim();
    (!phrase.is_empty()).then(|| phrase.to_owned())
}

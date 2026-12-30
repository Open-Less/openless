//! Vocabulary entries and word groups.

use super::*;
use crate::vocabulary::{
    editor::{GroupDraft, ImportSummary, VocabularySnapshot, WordRemoval, WordTarget},
    import::ImportPreview,
};

impl OpenLessBackend {
    pub fn list_vocabulary(&self) -> Result<Vec<DictionaryEntry>, BackendError> {
        self.vocabulary.list()
    }

    /// Return effective vocabulary phrases in persisted order. Hosts reuse this
    /// owned projection instead of duplicating the filtering rule.
    pub fn enabled_vocabulary_phrases(&self) -> Vec<String> {
        self.vocabulary.effective_phrases().unwrap_or_default()
    }

    /// Return the active group's phrases or the enabled default vocabulary in ASR priority order.
    pub fn asr_vocabulary_phrases(&self) -> Vec<String> {
        match self.vocabulary.selected_group() {
            Ok(Some(group)) => return crate::vocabulary::group_phrases(group),
            Ok(None) => {}
            Err(_) => return Vec::new(),
        }
        let entries = self
            .list_vocabulary()
            .unwrap_or_default()
            .into_iter()
            .filter(|entry| entry.enabled)
            .collect();
        crate::vocabulary::prioritize_vocabulary_for_asr(entries)
    }

    /// Explicit user-confirmed vocabulary collection from an in-app editor.
    /// This path intentionally does not require permission to read other apps.
    pub fn add_learned_vocabulary(
        &self,
        phrase: String,
    ) -> Result<Option<DictionaryEntry>, BackendError> {
        let phrase = phrase.trim();
        if phrase.is_empty() || phrase.chars().count() > 64 || phrase.chars().any(char::is_control)
        {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "enter a word or phrase of 1–64 characters",
            ));
        }
        self.add_vocabulary_if_absent(phrase.to_owned(), Some(LEARNED_VOCAB_NOTE.to_owned()))
    }

    pub fn add_vocabulary(
        &self,
        phrase: String,
        note: Option<String>,
    ) -> Result<DictionaryEntry, BackendError> {
        let entry = self.vocabulary.add(phrase, note)?;
        self.publish_vocabulary_changed();
        Ok(entry)
    }

    pub fn add_vocabulary_if_absent(
        &self,
        phrase: String,
        note: Option<String>,
    ) -> Result<Option<DictionaryEntry>, BackendError> {
        let entry = self.vocabulary.add_if_absent(phrase, note)?;
        if entry.is_some() {
            self.publish_vocabulary_changed();
        }
        Ok(entry)
    }

    pub fn record_vocabulary_hits(&self, text: &str) -> Result<u64, BackendError> {
        self.input_history.record_hits(text)
    }

    pub fn remove_vocabulary_entries(
        &self,
        ids: &std::collections::HashSet<String>,
    ) -> Result<(), BackendError> {
        if !ids.is_empty() {
            self.vocabulary
                .remove_many(ids.iter().map(String::as_str))?;
            self.publish_vocabulary_changed();
        }
        Ok(())
    }

    pub fn remove_vocabulary(&self, id: &str) -> Result<(), BackendError> {
        self.vocabulary.remove(id)?;
        self.publish_vocabulary_changed();
        Ok(())
    }

    pub fn set_vocabulary_enabled(&self, id: &str, enabled: bool) -> Result<(), BackendError> {
        self.vocabulary.set_enabled(id, enabled)?;
        self.publish_vocabulary_changed();
        Ok(())
    }

    pub fn update_vocabulary_phrase(&self, id: &str, phrase: String) -> Result<(), BackendError> {
        self.vocabulary.update_phrase(id, phrase)?;
        self.publish_vocabulary_changed();
        Ok(())
    }

    pub fn list_vocabulary_presets(&self) -> Result<VocabPresetStore, BackendError> {
        crate::vocabulary::list_vocab_presets(&self.config.data_dir)
    }

    pub fn save_vocabulary_presets(&self, store: &VocabPresetStore) -> Result<(), BackendError> {
        crate::vocabulary::save_vocab_presets(&self.config.data_dir, store)?;
        self.publish_vocabulary_changed();
        Ok(())
    }

    pub fn vocabulary_groups(
        &self,
    ) -> Result<(Option<String>, Vec<crate::VocabPreset>), BackendError> {
        let (active, store) = self.vocabulary_presets_with_selection()?;
        Ok((active, store.custom))
    }

    fn vocabulary_presets_with_selection(
        &self,
    ) -> Result<(Option<String>, VocabPresetStore), BackendError> {
        let current = crate::vocabulary::active_vocab_group_id(&self.config.data_dir)?;
        let store = self.list_vocabulary_presets()?;
        let active = current.filter(|id| store.custom.iter().any(|group| group.id == *id));
        Ok((active, store))
    }

    pub fn vocabulary_snapshot(&self) -> Result<VocabularySnapshot, BackendError> {
        let (active, mut presets) = self.vocabulary_presets_with_selection()?;
        let groups = std::mem::take(&mut presets.custom);
        let official = crate::vocabulary::resolve_vocab_presets(&presets);
        let words = if let Some(group) = groups.iter().find(|g| Some(&g.id) == active.as_ref()) {
            group
                .phrases
                .iter()
                .enumerate()
                .map(|(i, phrase)| DictionaryEntry {
                    id: format!("{}:{i}:{phrase}", group.id),
                    phrase: phrase.clone(),
                    enabled: true,
                    hits: 0,
                    note: None,
                    created_at: String::new(),
                })
                .collect()
        } else {
            self.list_vocabulary()?
        };
        let rules = self.list_correction_rules()?;
        Ok(VocabularySnapshot {
            active,
            groups,
            words,
            rules,
            official,
        })
    }

    pub fn save_vocabulary_group(
        &self,
        group: GroupDraft,
        name: String,
        lines: &str,
    ) -> Result<(), BackendError> {
        let new = group.expected.is_none();
        let draft = crate::VocabPreset {
            id: group.id,
            name,
            phrases: lines.lines().map(String::from).collect(),
        };
        let saved = self.write_vocabulary_group(group.expected, draft)?;
        if new {
            self.set_active_vocabulary_group(Some(&saved.id))?;
        }
        Ok(())
    }

    pub fn import_vocabulary(
        &self,
        target: Option<&str>,
        preview: ImportPreview,
    ) -> Result<ImportSummary, BackendError> {
        let total = preview.words.len() + preview.skipped;
        let added = self.append_vocabulary_phrases(target, preview.words)?;
        Ok(ImportSummary {
            added,
            skipped: total.saturating_sub(added),
        })
    }

    pub fn edit_word(&self, target: WordTarget, phrase: String) -> Result<(), BackendError> {
        match target {
            WordTarget::Group { expected, index } => {
                let mut draft = expected.clone();
                let word = draft.phrases.get_mut(index).ok_or_else(|| {
                    BackendError::new(BackendErrorCode::InvalidArgument, "unknown word")
                })?;
                *word = phrase;
                self.write_vocabulary_group(Some(expected), draft)?;
            }
            WordTarget::Entry { id, was_disabled } => {
                self.update_vocabulary_phrase(&id, phrase)?;
                if was_disabled {
                    let _ = self.set_vocabulary_enabled(&id, true);
                }
            }
        }
        Ok(())
    }

    pub fn remove_words(&self, target: WordRemoval) -> Result<(), BackendError> {
        match target {
            WordRemoval::Entries(ids) => self.remove_vocabulary_entries(&ids),
            WordRemoval::Group { expected, indexes } => {
                let mut draft = expected.clone();
                draft.phrases = expected
                    .phrases
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !indexes.contains(i))
                    .map(|(_, phrase)| phrase.clone())
                    .collect();
                self.write_vocabulary_group(Some(expected), draft)?;
                Ok(())
            }
        }
    }

    pub fn set_active_vocabulary_group(&self, id: Option<&str>) -> Result<(), BackendError> {
        crate::vocabulary::set_active_vocab_group(&self.config.data_dir, id)?;
        self.publish_vocabulary_changed();
        Ok(())
    }

    pub fn remove_vocabulary_group(
        &self,
        expected: crate::VocabPreset,
    ) -> Result<(), BackendError> {
        crate::vocabulary::remove_vocab_group(&self.config.data_dir, expected)?;
        self.publish_vocabulary_changed();
        Ok(())
    }

    pub fn write_vocabulary_group(
        &self,
        expected: Option<crate::VocabPreset>,
        draft: crate::VocabPreset,
    ) -> Result<crate::VocabPreset, BackendError> {
        let group = crate::vocabulary::write_vocab_group(&self.config.data_dir, expected, draft)?;
        self.publish_vocabulary_changed();
        Ok(group)
    }

    pub fn append_vocabulary_phrases(
        &self,
        group_id: Option<&str>,
        phrases: Vec<String>,
    ) -> Result<usize, BackendError> {
        let added = match group_id {
            Some(id) => {
                crate::vocabulary::append_vocab_group_phrases(&self.config.data_dir, id, phrases)?
            }
            None => self.vocabulary.append_phrases(phrases)?,
        };
        if added > 0 {
            self.publish_vocabulary_changed();
        }
        Ok(added)
    }

    pub(in crate::api) fn publish_vocabulary_changed(&self) {
        self.input_history.publish_vocabulary_changed();
    }
}

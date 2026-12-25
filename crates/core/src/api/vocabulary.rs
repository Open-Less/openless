//! Vocabulary entries and word groups.

use super::*;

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
        let hits = self.vocabulary.record_hits(text)?;
        if hits > 0 {
            self.publish_vocabulary_changed();
        }
        Ok(hits)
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
        let current = crate::vocabulary::active_vocab_group_id(&self.config.data_dir)?;
        let groups = self.list_vocabulary_presets()?.custom;
        Ok((
            current.filter(|id| groups.iter().any(|group| group.id == *id)),
            groups,
        ))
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
        let revision = self.vocabulary_revision.fetch_add(1, Ordering::AcqRel) + 1;
        self.events.publish(
            None,
            BackendEventKind::VocabularyChanged(VocabularyChange { revision }),
        );
    }
}

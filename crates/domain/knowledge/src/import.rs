/// Input budgets before text decoding, rasterization or archive inspection.
pub const ICON_IMPORT_LIMIT: u64 = 4 * 1024 * 1024;
pub const VOCABULARY_IMPORT_LIMIT: u64 = 8 * 1024 * 1024;
pub const STYLE_IMPORT_LIMIT: u64 = 16 * 1024 * 1024;

use super::*;
use std::collections::{HashMap, HashSet};

impl Library<'_> {
    /// Preset editing replaces membership; file import appends to an existing
    /// preset or adds standalone words. Commit new entries and links together.
    pub async fn terms(&self, command: KnowledgeCommand) -> State {
        let invalid = KnowledgeStoreError::InvalidChange;
        let (revision, mut preset, append, terms) = match command {
            KnowledgeCommand::SavePresetTerms {
                expected_revision,
                mut preset,
                terms,
            } => {
                preset.entries.clear();
                (expected_revision, Some(preset), None, terms)
            }
            KnowledgeCommand::ImportVocabulary {
                expected_revision,
                preset,
                terms,
            } => (expected_revision, None, preset, terms),
            _ => return Err(invalid.into()),
        };
        let snapshot = self.snapshot(revision).await?;
        if let Some(id) = append {
            preset = Some(
                snapshot
                    .vocabulary_presets
                    .iter()
                    .find(|p| p.id == id)
                    .cloned()
                    .ok_or(KnowledgeStoreError::NotFound)?,
            );
        }
        let mut membership: HashSet<u64> = preset
            .as_ref()
            .map(|p| p.entries.iter().map(|e| e.0).collect())
            .unwrap_or_default();
        let mut entries: HashMap<_, _> = snapshot
            .vocabulary
            .iter()
            .map(|v| (v.term.trim().to_owned(), v.id))
            .collect();
        let mut high = entries.values().map(|id| id.0).max().unwrap_or(0);
        let mut changes = vec![];
        for word in terms {
            let term = word.trim();
            if term.is_empty() {
                continue;
            }
            let id = if let Some(id) = entries.get(term) {
                *id
            } else {
                high = high.checked_add(1).ok_or(invalid)?;
                let id = VocabularyId(high);
                entries.insert(term.into(), id);
                changes.push(KnowledgeChange::SaveVocabulary(VocabularyEntry {
                    id,
                    term: term.into(),
                    language: None,
                    note: None,
                    hits: 0,
                    pronunciation: None,
                    enabled: true,
                    learned: false,
                }));
                id
            };
            if let Some(preset) = &mut preset
                && membership.insert(id.0)
            {
                preset.entries.push(id);
            }
        }
        if let Some(preset) = preset {
            changes.push(KnowledgeChange::SaveVocabularyPreset(preset));
        }
        self.commit(
            snapshot,
            KnowledgeCommit {
                expected_revision: revision,
                changes,
            },
        )
        .await
    }
}

pub(super) fn seed_presets(changes: &mut Vec<KnowledgeChange>, presets: &[CatalogPreset]) {
    let mut added = HashSet::new();
    for preset in presets {
        let mut entries = vec![];
        for (key, term) in &preset.terms {
            if added.insert(key.0) {
                changes.push(KnowledgeChange::SaveVocabulary(VocabularyEntry {
                    id: *key,
                    term: term.clone(),
                    language: None,
                    note: None,
                    hits: 0,
                    pronunciation: None,
                    enabled: true,
                    learned: false,
                }));
            }
            entries.push(*key);
        }
        changes.push(KnowledgeChange::SaveVocabularyPreset(VocabularyPreset {
            id: preset.id,
            name: preset.name.clone(),
            enabled: true,
            entries,
        }));
    }
}

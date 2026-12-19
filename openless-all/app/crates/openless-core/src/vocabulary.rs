//! Vocabulary entries, hit accounting, and preset persistence.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::Utc;

use crate::errors::{BackendError, BackendErrorCode};
use crate::persistence::persistence_error;
use crate::shared_types::LEARNED_VOCAB_NOTE;
use crate::store::{DocHandle, Scope};
use crate::types::{DictionaryEntry, VocabPreset, VocabPresetStore};

/// Number of newest manual entries guaranteed ASR hotword seats before hit-count ranking.
pub(crate) const FRESH_VOCAB_SEATS: usize = 5;

/// Orders enabled vocabulary entries for ASR hotword biasing (recent manual seats, then hit count).
pub(crate) fn prioritize_vocabulary_for_asr(entries: Vec<DictionaryEntry>) -> Vec<String> {
    let mut fresh_manual = Vec::with_capacity(FRESH_VOCAB_SEATS.min(entries.len()));
    let mut ranked = Vec::with_capacity(entries.len());
    for entry in entries {
        let learned = entry.note.as_deref() == Some(LEARNED_VOCAB_NOTE);
        if !learned && fresh_manual.len() < FRESH_VOCAB_SEATS {
            fresh_manual.push(entry);
        } else {
            ranked.push(entry);
        }
    }
    ranked.sort_by_key(|entry| std::cmp::Reverse(entry.hits));
    fresh_manual.extend(ranked);

    let mut best: std::collections::HashMap<String, (usize, DictionaryEntry)> =
        std::collections::HashMap::new();
    for (index, entry) in fresh_manual.into_iter().enumerate() {
        let key = entry.phrase.trim().to_lowercase();
        if key.is_empty() {
            continue;
        }
        match best.entry(key) {
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert((index, entry));
            }
            std::collections::hash_map::Entry::Occupied(mut slot) => {
                if entry.hits > slot.get().1.hits {
                    let position = slot.get().0;
                    slot.insert((position, entry));
                }
            }
        }
    }

    let mut picked: Vec<(usize, String)> = best
        .into_values()
        .map(|(index, entry)| (index, entry.phrase))
        .collect();
    picked.sort_by_key(|(index, _)| *index);
    picked.into_iter().map(|(_, phrase)| phrase).collect()
}

pub struct DictionaryStore {
    doc: DocHandle,
    lock: Mutex<()>,
}

impl DictionaryStore {
    pub fn at_data_dir(data_dir: impl AsRef<Path>) -> Self {
        Self::at_scope(Scope::data_dir(data_dir.as_ref().to_path_buf()))
    }

    pub fn at_path(path: PathBuf) -> Self {
        Self::at_scope(Scope::file(path))
    }

    fn at_scope(scope: Scope) -> Self {
        Self {
            doc: DocHandle::open(&scope, "dictionary.json"),
            lock: Mutex::new(()),
        }
    }

    /// Sync-gate identity of the dictionary document.
    fn path(&self) -> &Path {
        self.doc.path()
    }

    pub fn list(&self) -> Result<Vec<DictionaryEntry>, BackendError> {
        let _guard = self.lock_store()?;
        self.read_locked()
    }

    pub(crate) fn selected_group(&self) -> Result<Option<VocabPreset>, BackendError> {
        let directory = self.doc.directory();
        if !self.doc.belongs_to_data_dir() || directory.as_os_str().is_empty() {
            return Ok(None);
        }
        let data_dir = directory.to_path_buf();
        let data_dir = data_dir.as_path();
        match active_vocab_group_id(data_dir)? {
            Some(id) => Ok(list_vocab_presets(data_dir)?
                .custom
                .into_iter()
                .find(|group| group.id == id)),
            None => Ok(None),
        }
    }

    pub(crate) fn effective_phrases(&self) -> Result<Vec<String>, BackendError> {
        if let Some(group) = self.selected_group()? {
            return Ok(group_phrases(group));
        }
        let _guard = self.lock_store()?;
        if self.doc.is_legacy_fallback() {
            return Ok(self
                .read_locked()?
                .into_iter()
                .filter(|entry| entry.enabled)
                .map(|entry| entry.phrase)
                .collect());
        }
        self.doc
            .load_rows(&[], crate::store::dictionary_rows::load_enabled_phrases)
    }

    pub(crate) fn append_phrases(&self, phrases: Vec<String>) -> Result<usize, BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            self.path(),
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                self.doc.store(|tx| {
                    let entries = crate::store::dictionary_rows::load_all(tx)?;
                    let additions =
                        unique_phrases(phrases, entries.iter().map(|entry| entry.phrase.as_str()));
                    let count = additions.len();
                    if count > 0 {
                        let added: Vec<DictionaryEntry> = additions
                            .into_iter()
                            .map(|phrase| new_entry(phrase, None))
                            .collect();
                        crate::store::dictionary_rows::insert_front(tx, &added)?;
                    }
                    Ok(count)
                })
            },
        )
    }

    pub(crate) fn sync_snapshot(
        &self,
        permit: &crate::cloud_sync_e2ee_store::gate::ExclusivePermit,
    ) -> Result<Vec<DictionaryEntry>, BackendError> {
        crate::cloud_sync_e2ee_store::gate::require_exclusive(self.path(), permit)?;
        let _guard = self.lock_store()?;
        self.read_locked()
    }

    pub(crate) fn sync_replace_all(
        &self,
        records: &[DictionaryEntry],
        permit: &crate::cloud_sync_e2ee_store::gate::ExclusivePermit,
    ) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::require_exclusive(self.path(), permit)?;
        let _guard = self.lock_store()?;
        crate::persistence::guarded_write_for_sync(self.path(), permit, || {
            self.doc
                .store(|tx| crate::store::dictionary_rows::replace_all(tx, records))
        })
    }

    pub(crate) fn cloud_sync_access(
        &self,
    ) -> Result<(std::sync::MutexGuard<'_, ()>, &Path), BackendError> {
        Ok((self.lock_store()?, self.path()))
    }

    /// Records for the legacy coordinated capture; the caller holds the lock.
    pub(crate) fn records_coordinated(&self) -> Result<Vec<DictionaryEntry>, BackendError> {
        self.read_locked()
    }

    pub fn add(
        &self,
        phrase: String,
        note: Option<String>,
    ) -> Result<DictionaryEntry, BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            self.path(),
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                let entry = new_entry(phrase, note);
                self.doc.store(|tx| {
                    crate::store::dictionary_rows::insert_front(tx, std::slice::from_ref(&entry))
                })?;
                Ok(entry)
            },
        )
    }

    /// Learned entries are deduplicated and appended behind manual entries.
    pub fn add_if_absent(
        &self,
        phrase: String,
        note: Option<String>,
    ) -> Result<Option<DictionaryEntry>, BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            self.path(),
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let phrase = phrase.trim().to_string();
                if phrase.is_empty() {
                    return Ok(None);
                }
                let _guard = self.lock_store()?;
                self.doc.store(|tx| {
                    let entries = crate::store::dictionary_rows::load_all(tx)?;
                    if entries.iter().any(|entry| entry.phrase == phrase) {
                        return Ok(None);
                    }
                    let entry = new_entry(phrase, note);
                    crate::store::dictionary_rows::push_back(tx, &entry)?;
                    Ok(Some(entry))
                })
            },
        )
    }

    pub fn remove(&self, id: &str) -> Result<(), BackendError> {
        self.remove_many([id])
    }

    pub(crate) fn remove_many<'a>(
        &self,
        ids: impl IntoIterator<Item = &'a str>,
    ) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            self.path(),
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                self.doc.store(|tx| {
                    for id in ids {
                        crate::store::dictionary_rows::delete(tx, id)?;
                    }
                    Ok(())
                })
            },
        )
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            self.path(),
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let _guard = self.lock_store()?;
                self.doc.store(|tx| {
                    let mut entries = crate::store::dictionary_rows::load_all(tx)?;
                    let entry =
                        entries
                            .iter_mut()
                            .find(|entry| entry.id == id)
                            .ok_or_else(|| {
                                BackendError::new(
                                    BackendErrorCode::InvalidArgument,
                                    "dictionary entry not found",
                                )
                            })?;
                    if entry.enabled != enabled {
                        entry.enabled = enabled;
                        crate::store::dictionary_rows::update(tx, entry)?;
                    }
                    Ok(())
                })
            },
        )
    }

    pub fn update_phrase(&self, id: &str, phrase: String) -> Result<(), BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            self.path(),
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                let phrase = phrase.trim().to_string();
                if phrase.is_empty() {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidArgument,
                        "dictionary phrase is empty",
                    ));
                }
                let _guard = self.lock_store()?;
                self.doc.store(|tx| {
                    let mut entries = crate::store::dictionary_rows::load_all(tx)?;
                    if entries
                        .iter()
                        .any(|entry| entry.id != id && entry.phrase == phrase)
                    {
                        return Err(BackendError::new(
                            BackendErrorCode::InvalidArgument,
                            "dictionary phrase already exists",
                        ));
                    }
                    let entry =
                        entries
                            .iter_mut()
                            .find(|entry| entry.id == id)
                            .ok_or_else(|| {
                                BackendError::new(
                                    BackendErrorCode::InvalidArgument,
                                    "dictionary entry not found",
                                )
                            })?;
                    if entry.phrase != phrase {
                        entry.phrase = phrase;
                        crate::store::dictionary_rows::update(tx, entry)?;
                    }
                    Ok(())
                })
            },
        )
    }

    /// Count case-insensitive, non-overlapping occurrences in final output.
    pub fn record_hits(&self, text: &str) -> Result<u64, BackendError> {
        crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
            self.path(),
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                if text.is_empty() {
                    return Ok(0);
                }
                let _guard = self.lock_store()?;
                self.doc.store(|tx| {
                    let mut entries = crate::store::dictionary_rows::load_all(tx)?;
                    let haystack = text.to_lowercase();
                    let mut total = 0_u64;
                    let mut touched = Vec::new();
                    for entry in entries.iter_mut().filter(|entry| entry.enabled) {
                        let needle = entry.phrase.trim().to_lowercase();
                        let count = count_occurrences(&haystack, &needle);
                        if count > 0 {
                            entry.hits = entry.hits.saturating_add(count);
                            total = total.saturating_add(count);
                            touched.push(entry.clone());
                        }
                    }
                    for entry in &touched {
                        crate::store::dictionary_rows::update(tx, entry)?;
                    }
                    Ok(total)
                })
            },
        )
    }

    fn lock_store(&self) -> Result<std::sync::MutexGuard<'_, ()>, BackendError> {
        self.lock.lock().map_err(|_| {
            BackendError::new(BackendErrorCode::Internal, "dictionary store lock poisoned")
        })
    }

    fn read_locked(&self) -> Result<Vec<DictionaryEntry>, BackendError> {
        self.doc.load_rows(
            crate::store::dictionary_rows::ALIASES,
            crate::store::dictionary_rows::load_all,
        )
    }
}

fn new_entry(phrase: String, note: Option<String>) -> DictionaryEntry {
    DictionaryEntry {
        id: uuid::Uuid::new_v4().to_string(),
        phrase,
        note,
        enabled: true,
        hits: 0,
        created_at: Utc::now().to_rfc3339(),
    }
}

fn count_occurrences(haystack: &str, needle: &str) -> u64 {
    if needle.is_empty() || haystack.len() < needle.len() {
        return 0;
    }
    let mut count = 0_u64;
    let mut start = 0_usize;
    while let Some(position) = haystack[start..].find(needle) {
        count = count.saturating_add(1);
        start += position + needle.len();
        if start >= haystack.len() {
            break;
        }
    }
    count
}

const VOCAB_PRESETS_FILE: &str = "vocab-presets.json";
const ACTIVE_GROUP_FILE: &str = "active-vocab-group.json";
static PRESET_WRITE_LOCK: Mutex<()> = Mutex::new(());

fn presets_doc(data_dir: &Path) -> DocHandle {
    DocHandle::open(&Scope::data_dir(data_dir.to_path_buf()), VOCAB_PRESETS_FILE)
}

fn active_group_doc(data_dir: &Path) -> DocHandle {
    DocHandle::open(&Scope::data_dir(data_dir.to_path_buf()), ACTIVE_GROUP_FILE)
}

pub fn list_vocab_presets(data_dir: &Path) -> Result<VocabPresetStore, BackendError> {
    presets_doc(data_dir).load_object()
}

pub(crate) fn active_vocab_group_id(data_dir: &Path) -> Result<Option<String>, BackendError> {
    active_group_doc(data_dir).load_object()
}

pub(crate) fn set_active_vocab_group(
    data_dir: &Path,
    id: Option<&str>,
) -> Result<(), BackendError> {
    if let Some(id) = id {
        if id.is_empty()
            || !list_vocab_presets(data_dir)?
                .custom
                .iter()
                .any(|group| group.id == id)
        {
            return Err(group_missing());
        }
    }
    let json = serde_json::to_string(&id)
        .map_err(|_| persistence_error("encode active vocabulary group"))?;
    active_group_doc(data_dir).write_document_text(&json)
}

pub(crate) fn write_vocab_group(
    data_dir: &Path,
    expected: Option<VocabPreset>,
    mut draft: VocabPreset,
) -> Result<VocabPreset, BackendError> {
    draft.name = draft.name.trim().to_string();
    if draft.name.is_empty() {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "vocabulary group name is empty",
        ));
    }
    let valid_id = match &expected {
        Some(group) => !draft.id.is_empty() && group.id == draft.id,
        None => draft
            .id
            .strip_prefix("user-")
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok()),
    };
    if !valid_id {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "invalid vocabulary group ID",
        ));
    }
    if expected
        .as_ref()
        .is_none_or(|group| group.phrases != draft.phrases)
    {
        draft.phrases = unique_phrases(draft.phrases, std::iter::empty());
    }
    mutate_vocab_presets(data_dir, |store| {
        let current = store.custom.iter_mut().find(|group| group.id == draft.id);
        match (current, expected) {
            (Some(current), _) if *current == draft => Ok((draft, false)),
            (Some(current), Some(expected)) if *current == expected => {
                *current = draft.clone();
                Ok((draft, true))
            }
            (None, None) => {
                store.custom.push(draft.clone());
                Ok((draft, true))
            }
            (None, Some(_)) => Err(group_missing()),
            (Some(_), _) => Err(BackendError::new(
                BackendErrorCode::Busy,
                "vocabulary group changed since it was opened",
            )),
        }
    })
}

/// A delete must not overwrite a newer edit or replace unrelated groups.
pub(crate) fn remove_vocab_group(data_dir: &Path, expected: VocabPreset) -> Result<(), BackendError> {
    mutate_vocab_presets(data_dir, |store| {
        let Some(index) = store.custom.iter().position(|item| item.id == expected.id) else {
            return Err(group_missing());
        };
        if store.custom[index] != expected {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "vocabulary group changed since it was opened",
            ));
        }
        store.custom.remove(index);
        Ok(((), true))
    })?;
    // selected_group already falls back to the default if the id is missing.
    // Only clear our own id, even if selection changed during the operation.
    active_group_doc(data_dir).update_document(|raw| {
        let value = raw.unwrap_or("null");
        let id: Option<String> = serde_json::from_str(value)
            .map_err(|_| persistence_error("read active vocabulary group"))?;
        let next = if id.as_deref() == Some(expected.id.as_str()) { "null" } else { value };
        Ok((next.to_string(), ()))
    })
}

pub(crate) fn append_vocab_group_phrases(
    data_dir: &Path,
    id: &str,
    phrases: Vec<String>,
) -> Result<usize, BackendError> {
    mutate_vocab_presets(data_dir, |store| {
        let group = store
            .custom
            .iter_mut()
            .find(|group| group.id == id)
            .ok_or_else(group_missing)?;
        let additions = unique_phrases(phrases, group.phrases.iter().map(String::as_str));
        let count = additions.len();
        group.phrases.extend(additions);
        Ok((count, count > 0))
    })
}

fn group_missing() -> BackendError {
    BackendError::new(
        BackendErrorCode::InvalidArgument,
        "vocabulary group no longer exists",
    )
}

pub(crate) fn group_phrases(group: VocabPreset) -> Vec<String> {
    unique_phrases(group.phrases, std::iter::empty())
}

fn unique_phrases<'a>(
    phrases: Vec<String>,
    existing: impl Iterator<Item = &'a str>,
) -> Vec<String> {
    let mut seen: HashSet<_> = existing
        .map(|phrase| phrase.trim().to_lowercase())
        .collect();
    phrases
        .into_iter()
        .filter_map(|phrase| {
            let phrase = phrase.trim();
            (!phrase.is_empty() && seen.insert(phrase.to_lowercase())).then(|| phrase.to_string())
        })
        .collect()
}

pub fn builtin_vocab_presets() -> Vec<VocabPreset> {
    serde_json::from_str(include_str!("../../../assets/vocab-presets.json"))
        .expect("bundled vocabulary presets must be valid JSON")
}

pub fn resolve_vocab_presets(store: &VocabPresetStore) -> Vec<VocabPreset> {
    let mut presets = builtin_vocab_presets()
        .into_iter()
        .filter(|preset| !store.disabled_builtin_preset_ids.contains(&preset.id))
        .collect::<Vec<_>>();
    for replacement in &store.overrides {
        if let Some(existing) = presets
            .iter_mut()
            .find(|preset| preset.id == replacement.id)
        {
            *existing = replacement.clone();
        }
    }
    presets.extend(
        store
            .custom
            .iter()
            .filter(|preset| !preset.id.is_empty())
            .cloned(),
    );
    presets
}

pub fn save_vocab_presets(data_dir: &Path, store: &VocabPresetStore) -> Result<(), BackendError> {
    mutate_vocab_presets(data_dir, |current| {
        let changed = current != store;
        if changed {
            *current = store.clone();
        }
        Ok(((), changed))
    })
}

fn mutate_vocab_presets<T>(
    data_dir: &Path,
    mutate: impl FnOnce(&mut VocabPresetStore) -> Result<(T, bool), BackendError>,
) -> Result<T, BackendError> {
    let doc = presets_doc(data_dir);
    crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
        doc.path(),
        crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
        || {
            let _guard = PRESET_WRITE_LOCK
                .lock()
                .map_err(|_| persistence_error("lock vocabulary presets"))?;
            doc.update_document(|previous| {
                let mut store: VocabPresetStore = match previous.filter(|text| !text.is_empty()) {
                    Some(text) => {
                        let raw: serde_json::Value = serde_json::from_str(text)
                            .map_err(|_| persistence_error("decode vocabulary presets"))?;
                        let store = serde_json::from_value(raw.clone())
                            .map_err(|_| persistence_error("decode vocabulary presets"))?;
                        crate::persistence::ensure_lossless_value(
                            &raw,
                            &serde_json::to_value(&store)
                                .map_err(|_| persistence_error("encode vocabulary presets"))?,
                            &[],
                        )?;
                        store
                    }
                    None => VocabPresetStore::default(),
                };
                let (result, changed) = mutate(&mut store)?;
                let payload = match previous {
                    Some(previous) if !changed => previous.to_string(),
                    _ => serde_json::to_string_pretty(&store)
                        .map_err(|_| persistence_error("encode vocabulary presets"))?,
                };
                Ok((payload, result))
            })
        },
    )
}

pub(crate) fn save_vocab_presets_for_sync(
    data_dir: &Path,
    store: &VocabPresetStore,
    permit: &crate::cloud_sync_e2ee_store::gate::ExclusivePermit,
) -> Result<(), BackendError> {
    let doc = presets_doc(data_dir);
    let text = serde_json::to_string_pretty(store)
        .map_err(|_| persistence_error("encode restored vocabulary presets"))?;
    crate::persistence::guarded_write_for_sync(doc.path(), permit, || {
        doc.store_document(&text).map(|_| ())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::VocabPreset;

    fn temp_group_dir() -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("openless-vocab-groups-{}", uuid::Uuid::new_v4()));
        crate::fs_ops::create_dir(&path).unwrap();
        path
    }

    #[test]
    fn vocabulary_groups_keep_legacy_data_and_detect_conflicting_edits() {
        let dir = temp_group_dir();
        let data_dir = dir.as_path();
        crate::fs_ops::write(
            data_dir.join("vocab-presets.json"),
            r#"{"custom":[{"id":"user-1","name":"教育","phrases":["张宇晨","OpenLess"]}]}"#,
        )
        .unwrap();
        let legacy = list_vocab_presets(data_dir).unwrap().custom.remove(0);
        let store = DictionaryStore::at_data_dir(data_dir);
        let default = store.add("张雨辰".into(), None).unwrap();
        assert_eq!(store.effective_phrases().unwrap(), vec!["张雨辰"]);

        set_active_vocab_group(data_dir, Some(&legacy.id)).unwrap();
        assert_eq!(
            store.effective_phrases().unwrap(),
            vec!["张宇晨", "OpenLess"]
        );
        let added = append_vocab_group_phrases(
            data_dir,
            &legacy.id,
            vec![
                " openless ".into(),
                "李四".into(),
                " 李四 ".into(),
                "".into(),
            ],
        )
        .unwrap();
        assert_eq!(added, 1);
        let conflict = write_vocab_group(
            data_dir,
            Some(legacy.clone()),
            VocabPreset {
                name: "一班".into(),
                phrases: vec![],
                ..legacy
            },
        )
        .unwrap_err();
        assert_eq!(conflict.code, BackendErrorCode::Busy);
        let record = list_vocab_presets(data_dir).unwrap().custom.remove(0);
        let saved = write_vocab_group(
            data_dir,
            Some(record.clone()),
            VocabPreset {
                name: "一班".into(),
                ..record
            },
        )
        .unwrap();
        assert_eq!(saved.id, "user-1");
        let reopened = DictionaryStore::at_data_dir(data_dir);
        assert_eq!(reopened.selected_group().unwrap(), Some(saved));
        assert_eq!(
            reopened.effective_phrases().unwrap(),
            vec!["张宇晨", "OpenLess", "李四"]
        );
        assert_eq!(reopened.list().unwrap(), vec![default]);

        let empty = VocabPreset {
            id: format!("user-{}", uuid::Uuid::new_v4().simple()),
            name: "空词库".into(),
            phrases: vec![],
        };
        crate::store::fail_next_write(&data_dir.join("vocab-presets.json"), true);
        let uncertain = write_vocab_group(data_dir, None, empty.clone()).unwrap_err();
        assert_eq!(uncertain.code, BackendErrorCode::OutcomeUnknown);
        let empty = write_vocab_group(data_dir, None, empty).unwrap();
        assert_eq!(list_vocab_presets(data_dir).unwrap().custom.len(), 2);
        set_active_vocab_group(data_dir, Some(&empty.id)).unwrap();
        assert!(reopened.effective_phrases().unwrap().is_empty());
        save_vocab_presets(data_dir, &VocabPresetStore::default()).unwrap();
        assert_eq!(reopened.effective_phrases().unwrap(), vec!["张雨辰"]);
        assert!(append_vocab_group_phrases(data_dir, &empty.id, vec!["新词".into()]).is_err());
        crate::fs_ops::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn vocabulary_batch_append_preserves_disabled_spellings_and_is_retryable() {
        let dir = temp_group_dir();
        let store = DictionaryStore::at_data_dir(&dir);
        let previous = store
            .add("OpenLess".into(), Some("existing note".into()))
            .unwrap();
        store.set_enabled(&previous.id, false).unwrap();
        let mut import: Vec<String> = (0..350).map(|index| format!("名单 {index}")).collect();
        import.extend([" openless ".into(), "".into(), "名单 0 ".into()]);
        crate::store::fail_next_write(&dir.join("dictionary.json"), false);
        assert!(store.append_phrases(import.clone()).is_err());
        assert_eq!(store.list().unwrap().len(), 1);
        assert_eq!(store.append_phrases(import.clone()).unwrap(), 350);
        assert_eq!(store.append_phrases(import).unwrap(), 0);
        let entries = store.list().unwrap();
        assert_eq!(entries.len(), 351);
        assert_eq!(entries[0].phrase, "名单 0");
        let preserved = entries.last().unwrap();
        assert_eq!(preserved.id, previous.id);
        assert_eq!(preserved.phrase, previous.phrase);
        assert_eq!(preserved.note, previous.note);
        assert!(!preserved.enabled);
        crate::fs_ops::remove_dir_all(dir).unwrap();
    }

    fn temp_store() -> (DictionaryStore, PathBuf) {
        let path = std::env::temp_dir().join(format!(
            "openless-core-vocab-{}.json",
            uuid::Uuid::new_v4().simple()
        ));
        (DictionaryStore::at_path(path.clone()), path)
    }

    #[test]
    fn manual_entries_lead_learned_entries_and_learning_deduplicates() {
        let (store, path) = temp_store();
        store.add("手动一".into(), None).unwrap();
        assert!(store
            .add_if_absent("学来的".into(), Some("自动收集".into()))
            .unwrap()
            .is_some());
        assert!(store
            .add_if_absent("学来的".into(), None)
            .unwrap()
            .is_none());
        store.add("手动二".into(), None).unwrap();
        let phrases = store
            .list()
            .unwrap()
            .into_iter()
            .map(|entry| entry.phrase)
            .collect::<Vec<_>>();
        assert_eq!(phrases, vec!["手动二", "手动一", "学来的"]);
        let _ = crate::fs_ops::remove_file(path);
    }

    #[test]
    fn records_hits_only_for_enabled_entries() {
        let (store, path) = temp_store();
        let enabled = store.add("Codex".into(), None).unwrap();
        let disabled = store.add("Rust".into(), None).unwrap();
        store.set_enabled(&disabled.id, false).unwrap();
        assert_eq!(store.record_hits("codex CODEX Rust").unwrap(), 2);
        let entries = store.list().unwrap();
        assert_eq!(
            entries
                .iter()
                .find(|entry| entry.id == enabled.id)
                .unwrap()
                .hits,
            2
        );
        assert_eq!(
            entries
                .iter()
                .find(|entry| entry.id == disabled.id)
                .unwrap()
                .hits,
            0
        );
        let _ = crate::fs_ops::remove_file(path);
    }

    #[test]
    fn vocabulary_presets_round_trip() {
        let dir = std::env::temp_dir().join(format!(
            "openless-core-vocab-presets-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let store = VocabPresetStore {
            custom: vec![VocabPreset {
                id: "test".into(),
                name: "测试".into(),
                phrases: vec!["PR".into(), "CI".into()],
            }],
            overrides: vec![],
            disabled_builtin_preset_ids: vec!["chef".into()],
        };
        save_vocab_presets(&dir, &store).unwrap();
        assert_eq!(list_vocab_presets(&dir).unwrap(), store);
        let _ = crate::fs_ops::remove_dir_all(dir);
    }

    #[test]
    fn bundled_presets_resolve_disables_overrides_and_custom_entries() {
        let store = VocabPresetStore {
            custom: vec![VocabPreset {
                id: "custom".into(),
                name: "自定义".into(),
                phrases: vec!["OpenLess".into()],
            }],
            overrides: vec![VocabPreset {
                id: "programmer".into(),
                name: "工程师".into(),
                phrases: vec!["Rust".into()],
            }],
            disabled_builtin_preset_ids: vec!["chef".into()],
        };
        let resolved = resolve_vocab_presets(&store);
        assert!(resolved.iter().any(|preset| preset.id == "custom"));
        assert!(resolved
            .iter()
            .any(|preset| preset.id == "programmer" && preset.name == "工程师"));
        assert!(!resolved.iter().any(|preset| preset.id == "chef"));
    }

    #[test]
    fn bundled_presets_include_upstream_thuocl_and_rime_ice_libraries() {
        let presets = builtin_vocab_presets();
        let mut ids = HashSet::new();
        for preset in &presets {
            assert!(
                ids.insert(preset.id.clone()),
                "duplicate preset id: {}",
                preset.id
            );
            assert!(!preset.phrases.is_empty(), "empty preset: {}", preset.id);
        }
        for id in [
            "thuocl-it",
            "thuocl-medical",
            "thuocl-law",
            "thuocl-finance",
            "thuocl-car",
            "thuocl-food",
            "thuocl-animal",
            "thuocl-place",
            "thuocl-historical",
            "thuocl-idiom",
            "thuocl-poem",
            "rime-ice-common",
        ] {
            let preset = presets
                .iter()
                .find(|preset| preset.id == id)
                .unwrap_or_else(|| panic!("missing built-in preset: {id}"));
            assert!(
                preset.phrases.len() >= 100,
                "{} only has {} phrases",
                id,
                preset.phrases.len()
            );
            let unique: HashSet<_> = preset
                .phrases
                .iter()
                .map(|phrase| phrase.trim().to_lowercase())
                .collect();
            assert_eq!(
                unique.len(),
                preset.phrases.len(),
                "duplicate phrases in {id}"
            );
        }
    }

    #[test]
    fn asr_priority_preserves_fresh_manual_entries_and_dedupes_case_variants() {
        let entry = |phrase: &str, hits: u64, note: Option<&str>| DictionaryEntry {
            id: phrase.to_string(),
            phrase: phrase.to_string(),
            note: note.map(str::to_string),
            enabled: true,
            hits,
            created_at: String::new(),
        };
        let mut entries = vec![entry("fresh", 0, None), entry("claude", 0, None)];
        entries.extend([
            entry("Claude", 33, Some(LEARNED_VOCAB_NOTE)),
            entry("frequent", 12, Some(LEARNED_VOCAB_NOTE)),
        ]);

        assert_eq!(
            prioritize_vocabulary_for_asr(entries),
            vec!["fresh", "Claude", "frequent"]
        );
    }

    fn vocab_entry(phrase: &str, hits: u64) -> DictionaryEntry {
        DictionaryEntry {
            id: phrase.to_string(),
            phrase: phrase.to_string(),
            note: None,
            enabled: true,
            hits,
            created_at: String::new(),
        }
    }

    fn learned_vocab_entry(phrase: &str, hits: u64) -> DictionaryEntry {
        let mut entry = vocab_entry(phrase, hits);
        entry.note = Some(LEARNED_VOCAB_NOTE.to_string());
        entry
    }

    #[test]
    fn asr_priority_ranks_hits_after_fresh_manual_seats() {
        let mut entries: Vec<_> = (0..FRESH_VOCAB_SEATS)
            .map(|index| vocab_entry(&format!("fresh{index}"), 0))
            .collect();
        entries.extend([
            vocab_entry("scrap", 1),
            vocab_entry("hermes", 18),
            vocab_entry("win-shukong", 7),
        ]);

        let ordered = prioritize_vocabulary_for_asr(entries);
        let position = |phrase: &str| ordered.iter().position(|item| item == phrase).unwrap();
        assert!(position("hermes") < position("scrap"));
        assert!(position("win-shukong") < position("scrap"));
        assert!(position("hermes") < position("win-shukong"));
    }

    #[test]
    fn asr_priority_reserves_a_seat_for_a_new_manual_phrase() {
        let mut entries = vec![vocab_entry("Pathwyze", 0)];
        entries.extend((0..30).map(|index| vocab_entry(&format!("old{index}"), 100 + index)));

        assert_eq!(
            prioritize_vocabulary_for_asr(entries)
                .first()
                .map(String::as_str),
            Some("Pathwyze")
        );
    }

    #[test]
    fn asr_priority_keeps_the_highest_hit_case_variant_at_the_first_position() {
        let ordered = prioritize_vocabulary_for_asr(vec![
            vocab_entry("claude", 0),
            vocab_entry("mac-mini", 27),
            vocab_entry("Claude", 33),
        ]);
        assert_eq!(ordered, vec!["Claude", "mac-mini"]);
    }

    #[test]
    fn learned_entries_do_not_consume_or_backfill_manual_seats() {
        let mut entries = Vec::new();
        for index in 0..FRESH_VOCAB_SEATS {
            entries.push(learned_vocab_entry(
                &format!("learned{index}"),
                1_000 - index as u64,
            ));
            entries.push(vocab_entry(&format!("manual{index}"), 0));
        }
        let ordered = prioritize_vocabulary_for_asr(entries);
        let expected_manual: Vec<_> = (0..FRESH_VOCAB_SEATS)
            .map(|index| format!("manual{index}"))
            .collect();
        assert_eq!(&ordered[..FRESH_VOCAB_SEATS], expected_manual.as_slice());

        let ordered = prioritize_vocabulary_for_asr(vec![
            learned_vocab_entry("learned-low", 1),
            vocab_entry("only-manual", 0),
            learned_vocab_entry("learned-high", 20),
        ]);
        assert_eq!(ordered, vec!["only-manual", "learned-high", "learned-low"]);
    }

    #[test]
    fn asr_priority_ranks_all_learned_entries_by_hits() {
        assert_eq!(
            prioritize_vocabulary_for_asr(vec![
                learned_vocab_entry("cold", 0),
                learned_vocab_entry("hot", 12),
                learned_vocab_entry("warm", 5),
            ]),
            vec!["hot", "warm", "cold"]
        );
    }

    #[test]
    fn asr_priority_dedupes_manual_and_learned_case_variants() {
        assert_eq!(
            prioritize_vocabulary_for_asr(vec![
                vocab_entry("claude", 0),
                learned_vocab_entry("Claude", 33),
                learned_vocab_entry("other", 10),
            ]),
            vec!["Claude", "other"]
        );
    }
}

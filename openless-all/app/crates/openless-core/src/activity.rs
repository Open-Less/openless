//! Text-free daily activity aggregates with stable per-device contributions.

use crate::errors::{BackendError, BackendErrorCode};
use crate::persistence::persistence_error;
use crate::store::{DocHandle, Scope};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

const ACTIVITY_RETENTION_DAYS: usize = 731;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DayStats {
    pub count: u32,
    #[serde(default)]
    pub chars: u64,
    #[serde(default)]
    pub duration_ms: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ActivityDay {
    pub date: String,
    pub count: u32,
    pub chars: u64,
    pub duration_ms: u64,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DayBucket {
    #[serde(flatten)]
    pub(crate) stats: DayStats,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) source_contributions: BTreeMap<String, DayStats>,
}
#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum StoredDay {
    CountOnly(u32),
    Full(DayBucket),
}

impl StoredDay {
    /// Normalised bucket, with legacy count-only days expanded.
    pub(crate) fn into_bucket(self) -> DayBucket {
        match self {
            Self::CountOnly(count) => DayBucket {
                stats: DayStats {
                    count,
                    ..Default::default()
                },
                ..Default::default()
            },
            Self::Full(bucket) => bucket,
        }
    }
}

pub(crate) fn totals(sources: &BTreeMap<String, DayStats>) -> DayStats {
    sources
        .values()
        .fold(DayStats::default(), |mut total, source| {
            total.count = total.count.saturating_add(source.count);
            total.chars = total.chars.saturating_add(source.chars);
            total.duration_ms = total.duration_ms.saturating_add(source.duration_ms);
            total
        })
}
/// Canonical display name for one activity row.
///
/// Generic Linux `.desktop` index first: every spelling of one
/// application (desktop stem, `StartupWMClass`, `Exec` basename,
/// English `Name`, localized `Name[zh_CN]`) resolves to the same
/// canonical entry and displays its `Name[zh_CN]`-preferred name, so
/// one application is one row for *all* Linux apps — no per-app
/// hard-coded special cases. (The former Chrome-only mapping remains
/// as a fallback for environments where the `.desktop` index is
/// unavailable, e.g. non-Linux platforms and unit tests with no
/// applications installed; it only fires when the generic index has
/// no entry for the name.)
fn legacy_localized_activity_display(key: &str) -> Option<&'static str> {
    match key {
        "googlechrome" | "comgooglechrome" => Some("谷歌浏览器"),
        _ => None,
    }
}

pub fn canonical_activity_app_name(name: &str) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(app) = crate::desktop_apps::DesktopAppIndex::load_default().resolve(trimmed) {
        if let Some(display) = crate::desktop_apps::normalize_app_key(&app.app_id)
            .as_deref()
            .and_then(legacy_localized_activity_display)
        {
            return Some(display.to_string());
        }
        return Some(app.display_name.clone());
    }
    normalized_activity_key(trimmed).map(|key| match key.as_str() {
        "googlechrome" | "comgooglechrome" => "谷歌浏览器".to_string(),
        _ => trimmed.to_string(),
    })
}

fn normalized_activity_key(name: &str) -> Option<String> {
    crate::desktop_apps::normalize_app_key(name).map(|key| {
        if key == "谷歌浏览器" {
            "googlechrome".to_string()
        } else {
            key
        }
    })
}

/// Grouping key for aggregation: the generic `.desktop` canonical key
/// when known, otherwise the normalized spelling key. `谷歌浏览器`
/// (the legacy Chrome display name) folds into `googlechrome` so
/// historical rows merge with the canonical Chrome cluster even when
/// the index is unavailable.
fn activity_group_key(
    name: &str,
    index: Option<&crate::desktop_apps::DesktopAppIndex>,
) -> Option<String> {
    let Some(index) = index else {
        return Some(name.to_owned());
    };
    if let Some(key) = index.canonical_key(name.trim()) {
        return Some(key);
    }
    normalized_activity_key(name)
}

fn canonical_activity_display(
    key: &str,
    fallback: &str,
    index: Option<&crate::desktop_apps::DesktopAppIndex>,
) -> String {
    let Some(index) = index else {
        return fallback.to_owned();
    };
    if let Some(display) = legacy_localized_activity_display(key) {
        return display.to_string();
    }
    if let Some(app) = index
        .apps()
        .iter()
        .find(|app| {
            crate::desktop_apps::normalize_app_key(&app.app_id).as_deref() == Some(key)
        })
    {
        return app.display_name.clone();
    }
    fallback.trim().to_string()
}

fn activity_display_score(name: &str) -> i32 {
    let trimmed = name.trim();
    let mut score = 0;
    if trimmed.chars().any(|c| c.is_alphabetic()) {
        score += 4;
    }
    if trimmed.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) {
        score += 2;
    }
    if trimmed.contains(' ') {
        score += 1;
    }
    if trimmed.contains('-') || trimmed.contains('_') {
        score -= 1;
    }
    score
}

pub(crate) fn merge_activity_app_counts<'a>(
    days: impl Iterator<Item = (&'a String, &'a BTreeMap<String, u32>)>,
    index: Option<&crate::desktop_apps::DesktopAppIndex>,
) -> Vec<(String, u32)> {
    let mut groups = BTreeMap::<String, (String, u32)>::new();
    for (_, apps) in days {
        for (name, count) in apps {
            let Some(key) = activity_group_key(name, index) else {
                continue;
            };
            let entry = groups.entry(key.clone()).or_insert_with(|| {
                (canonical_activity_display(&key, name, index), 0)
            });
            if activity_display_score(name) > activity_display_score(&entry.0) {
                entry.0 = canonical_activity_display(&key, name, index);
            }
            entry.1 = entry.1.saturating_add(*count);
        }
    }
    let mut result: Vec<_> = groups
        .into_values()
        .filter(|(_, count)| *count > 0)
        .collect();
    result.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    result
}

struct ActivityState {
    days: BTreeMap<String, DayBucket>,
    local_source: Option<String>,
}
pub struct ActivityStore {
    doc: Option<DocHandle>,
    apps_doc: Option<DocHandle>,
    apps_file: String,
    resolve_desktop_entries: bool,
    cache: Mutex<ActivityState>,
    apps: Mutex<Option<BTreeMap<String, BTreeMap<String, u32>>>>,
}
impl ActivityStore {
    pub fn at_data_dir(
        data_dir: impl AsRef<Path>,
        profile: &crate::PlatformProfile,
    ) -> Result<Self, BackendError> {
        Self::open_scope(
            Scope::data_dir(data_dir.as_ref().to_path_buf()),
            profile.activity_apps_file.clone(),
            profile.resolve_activity_desktop_entries,
        )
    }
    pub fn at_data_dir_with_apps_file(
        data_dir: impl AsRef<Path>,
        apps_file: impl Into<String>,
    ) -> Result<Self, BackendError> {
        Self::open_scope(
            Scope::data_dir(data_dir.as_ref().to_path_buf()),
            apps_file.into(),
            false,
        )
    }
    pub fn at_path(path: PathBuf, profile: &crate::PlatformProfile) -> Result<Self, BackendError> {
        Self::open_scope(
            Scope::file(path),
            profile.activity_apps_file.clone(),
            profile.resolve_activity_desktop_entries,
        )
    }
    pub fn at_path_with_apps_file(
        path: PathBuf,
        apps_file: impl Into<String>,
    ) -> Result<Self, BackendError> {
        Self::open_scope(Scope::file(path), apps_file.into(), false)
    }

    fn open_scope(
        scope: Scope,
        apps_file: String,
        resolve_desktop_entries: bool,
    ) -> Result<Self, BackendError> {
        validate_apps_file(&apps_file)?;
        let doc = DocHandle::open(&scope, "activity.json");
        let apps_doc = DocHandle::open_sibling(&scope, &apps_file);
        let days = doc.load_days()?;
        let apps = apps_doc.load_apps().ok();
        Ok(Self {
            doc: Some(doc),
            apps_doc: Some(apps_doc),
            apps_file,
            resolve_desktop_entries,
            apps: Mutex::new(apps),
            cache: Mutex::new(ActivityState {
                days,
                local_source: None,
            }),
        })
    }

    pub fn in_memory(profile: &crate::PlatformProfile) -> Self {
        Self {
            doc: None,
            apps_doc: None,
            apps_file: profile.activity_apps_file.clone(),
            resolve_desktop_entries: profile.resolve_activity_desktop_entries,
            apps: Mutex::new(Some(BTreeMap::new())),
            cache: Mutex::new(ActivityState {
                days: BTreeMap::new(),
                local_source: None,
            }),
        }
    }

    /// Application aggregates are local and independent of history retention and sync documents.
    pub fn bump_app(&self, date: &str, name: Option<&str>) -> Result<(), BackendError> {
        let name = if self.resolve_desktop_entries {
            name.and_then(canonical_activity_app_name)
        } else {
            name.map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
        };
        let Some(name) = name else {
            return Ok(());
        };
        if !valid_date(date) {
            return Err(persistence_error("invalid application activity date"));
        }
        let mut state = self
            .apps
            .lock()
            .map_err(|_| persistence_error("application activity lock"))?;
        let mut next = state
            .as_ref()
            .ok_or_else(|| persistence_error("application activity unavailable"))?
            .clone();
        let count = next
            .entry(date.to_string())
            .or_default()
            .entry(name.to_string())
            .or_default();
        *count = count.saturating_add(1);
        while next.len() > ACTIVITY_RETENTION_DAYS {
            if let Some(oldest) = next.keys().next().cloned() {
                next.remove(&oldest);
            }
        }
        if let Some(doc) = &self.apps_doc {
            let apps_file = self.apps_file.clone();
            next = doc.store(|tx| {
                crate::store::activity_rows::bump_app(tx, &apps_file, date, &name)?;
                crate::store::activity_rows::load_apps(tx, &apps_file)
            })?;
        }
        *state = Some(next);
        Ok(())
    }

    pub fn app_counts(&self, year: &str) -> Result<Vec<(String, u32)>, BackendError> {
        let mut state = self
            .apps
            .lock()
            .map_err(|_| persistence_error("application activity lock"))?;
        if let Some(doc) = &self.apps_doc {
            *state = Some(doc.load_apps()?);
        }
        let days = state
            .as_ref()
            .ok_or_else(|| persistence_error("application activity unavailable"))?;
        Ok(merge_activity_app_counts(
            days.iter().filter(|(date, _)| date.starts_with(year)),
            self.resolve_desktop_entries
                .then(crate::desktop_apps::DesktopAppIndex::load_default),
        ))
    }

    /// Memory-only Host identity attachment; it never attributes imported totals to this device.
    pub(crate) fn bind_sync_device(&self, device: &str) -> Result<(), BackendError> {
        if device.is_empty() {
            return Err(persistence_error("missing activity source device"));
        }
        let mut state = self.lock_cache()?;
        if state
            .local_source
            .as_deref()
            .is_some_and(|old| old != device)
        {
            return Err(persistence_error("activity source identity changed"));
        }
        state.local_source = Some(device.into());
        Ok(())
    }

    pub fn bump(&self, date: &str, chars: u64, duration_ms: u64) -> Result<(), BackendError> {
        let gate_path = self.doc.as_ref().map(|doc| doc.path().to_path_buf());
        crate::cloud_sync_e2ee_store::gate::with_optional_mutation(
            gate_path.as_deref(),
            crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
            || {
                if !valid_date(date) {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidArgument,
                        "activity date must use YYYY-MM-DD",
                    ));
                }
                let mut state = self.lock_cache()?;
                let mutate = |tx: Option<&rusqlite::Transaction<'_>>| {
                    let mut days = match tx {
                        Some(tx) => crate::store::activity_rows::load_days(tx)?,
                        None => state.days.clone(),
                    };
                    let bucket = days.entry(date.to_string()).or_default();
                    if let Some(device) = &state.local_source {
                        if bucket.source_contributions.is_empty() {
                            bucket
                                .source_contributions
                                .insert(device.clone(), bucket.stats);
                        }
                        let own = bucket
                            .source_contributions
                            .entry(device.clone())
                            .or_default();
                        own.count = own.count.saturating_add(1);
                        own.chars = own.chars.saturating_add(chars);
                        own.duration_ms = own.duration_ms.saturating_add(duration_ms);
                        bucket.stats = totals(&bucket.source_contributions);
                    } else {
                        if !bucket.source_contributions.is_empty() {
                            return Err(persistence_error(
                                "activity source must be bound before mutation",
                            ));
                        }
                        bucket.stats.count = bucket.stats.count.saturating_add(1);
                        bucket.stats.chars = bucket.stats.chars.saturating_add(chars);
                        bucket.stats.duration_ms =
                            bucket.stats.duration_ms.saturating_add(duration_ms);
                    }
                    while days.len() > ACTIVITY_RETENTION_DAYS {
                        let Some(oldest) = days.keys().next().cloned() else {
                            break;
                        };
                        days.remove(&oldest);
                    }
                    if let Some(tx) = tx {
                        if let Some(bucket) = days.get(date) {
                            crate::store::activity_rows::store_day(tx, date, bucket)?;
                        }
                    }
                    Ok(days)
                };
                state.days = match &self.doc {
                    Some(doc) => doc.store(|tx| mutate(Some(tx)))?,
                    None => mutate(None)?,
                };
                Ok(())
            },
        )
    }

    pub fn snapshot(&self) -> Result<Vec<ActivityDay>, BackendError> {
        let mut state = self.lock_cache()?;
        if let Some(doc) = &self.doc {
            state.days = doc.load_days()?;
        }
        Ok(state
            .days
            .iter()
            .map(|(date, bucket)| ActivityDay {
                date: date.clone(),
                count: bucket.stats.count,
                chars: bucket.stats.chars,
                duration_ms: bucket.stats.duration_ms,
            })
            .collect())
    }

    pub(crate) fn sync_records(
        &self,
        permit: &crate::cloud_sync_e2ee_store::gate::ExclusivePermit,
    ) -> Result<Vec<crate::cloud_sync_e2ee_documents::ActivityRecord>, BackendError> {
        let doc = self
            .doc
            .as_ref()
            .ok_or_else(|| persistence_error("activity persistence unavailable"))?;
        crate::cloud_sync_e2ee_store::gate::require_exclusive(doc.path(), permit)?;
        self.sync_records_readonly()
    }

    pub(crate) fn sync_records_readonly(
        &self,
    ) -> Result<Vec<crate::cloud_sync_e2ee_documents::ActivityRecord>, BackendError> {
        if self.doc.is_none() {
            return Err(persistence_error("activity persistence unavailable"));
        }
        let mut state = self.lock_cache()?;
        if let Some(doc) = &self.doc {
            state.days = doc.load_days()?;
        }
        let device = state
            .local_source
            .as_deref()
            .ok_or_else(|| persistence_error("activity source unavailable"))?;
        let mut output = Vec::new();
        for (date, bucket) in &state.days {
            let sources = if bucket.source_contributions.is_empty() {
                BTreeMap::from([(device.to_string(), bucket.stats)])
            } else {
                bucket.source_contributions.clone()
            };
            for (source_device_id, stats) in sources {
                output.push(crate::cloud_sync_e2ee_documents::ActivityRecord {
                    source_device_id,
                    date: date.clone(),
                    count: stats.count.into(),
                    chars: stats.chars,
                    duration_ms: stats.duration_ms,
                });
            }
        }
        Ok(output)
    }

    pub(crate) fn sync_replace_records(
        &self,
        records: &[crate::cloud_sync_e2ee_documents::ActivityRecord],
        permit: &crate::cloud_sync_e2ee_store::gate::ExclusivePermit,
    ) -> Result<(), BackendError> {
        let doc = self
            .doc
            .as_ref()
            .ok_or_else(|| persistence_error("activity persistence unavailable"))?;
        let path = doc.path();
        crate::cloud_sync_e2ee_store::gate::require_exclusive(path, permit)?;
        let mut days: BTreeMap<String, DayBucket> = BTreeMap::new();
        for record in records {
            if !valid_date(&record.date) || record.source_device_id.is_empty() {
                return Err(persistence_error("invalid activity contribution"));
            }
            let stats = DayStats {
                count: u32::try_from(record.count)
                    .map_err(|_| persistence_error("activity count is not representable"))?,
                chars: record.chars,
                duration_ms: record.duration_ms,
            };
            if days
                .entry(record.date.clone())
                .or_default()
                .source_contributions
                .insert(record.source_device_id.clone(), stats)
                .is_some()
            {
                return Err(persistence_error("duplicate activity source"));
            }
        }
        for bucket in days.values_mut() {
            bucket.stats = totals(&bucket.source_contributions);
        }
        // Restoration is complete, independent of the normal rolling retention policy.
        let mut state = self.lock_cache()?;
        crate::persistence::guarded_write_for_sync(path, permit, || {
            doc.store(|tx| crate::store::activity_rows::replace_days(tx, &days))
        })?;
        state.days = days;
        Ok(())
    }

    fn lock_cache(&self) -> Result<std::sync::MutexGuard<'_, ActivityState>, BackendError> {
        self.cache.lock().map_err(|_| {
            BackendError::new(BackendErrorCode::Internal, "activity store lock poisoned")
        })
    }
}
fn validate_apps_file(apps_file: &str) -> Result<(), BackendError> {
    let mut components = Path::new(apps_file).components();
    let single_normal = matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(_)), None)
    );
    let safe_ascii = !apps_file.is_empty()
        && apps_file
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'));
    if !safe_ascii || !single_normal {
        return Err(persistence_error("invalid application activity filename"));
    }
    if apps_file.eq_ignore_ascii_case("activity.json") {
        return Err(persistence_error(
            "application activity filename must differ from activity store filename",
        ));
    }
    Ok(())
}

fn valid_date(date: &str) -> bool {
    chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .is_ok_and(|value| value.format("%Y-%m-%d").to_string() == date)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_apps_file_persists_independently_of_the_default_file() {
        let dir = std::env::temp_dir().join(format!(
            "openless-custom-app-activity-{}",
            uuid::Uuid::new_v4().simple()
        ));
        crate::fs_ops::create_dir_all(&dir).unwrap();
        let default_path = dir.join("activity-apps.json");
        let default_bytes = br#"{"2026-01-01":{"Default":3}}"#;
        crate::fs_ops::write(&default_path, default_bytes).unwrap();
        let store =
            ActivityStore::at_data_dir_with_apps_file(&dir, "activity-apps-v2.json").unwrap();
        assert!(store.app_counts("2026-").unwrap().is_empty());
        store.bump_app("2026-01-01", Some("Custom")).unwrap();
        drop(store);

        let reopened =
            ActivityStore::at_data_dir_with_apps_file(&dir, "activity-apps-v2.json").unwrap();
        assert_eq!(
            reopened.app_counts("2026-").unwrap(),
            vec![("Custom".into(), 1)]
        );
        assert_eq!(crate::fs_ops::read(&default_path).unwrap(), default_bytes);
        let default =
            ActivityStore::at_data_dir_with_apps_file(&dir, "activity-apps.json").unwrap();
        assert_eq!(
            default.app_counts("2026-").unwrap(),
            vec![("Default".into(), 3)]
        );
        default.bump_app("2026-01-01", Some("Default")).unwrap();
        assert_eq!(
            reopened.app_counts("2026-").unwrap(),
            vec![("Custom".into(), 1)]
        );
        drop((default, reopened));
        crate::fs_ops::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_colliding_or_path_like_apps_file() {
        let dir = std::env::temp_dir().join(format!(
            "openless-invalid-app-activity-{}",
            uuid::Uuid::new_v4().simple()
        ));
        crate::fs_ops::create_dir_all(&dir).unwrap();
        let store = ActivityStore::at_data_dir(&dir, &crate::PlatformProfile::portable()).unwrap();
        store.bump("2026-01-01", 4, 250).unwrap();
        drop(store);

        for invalid in [
            "activity.json",
            "ACTIVITY.JSON",
            "",
            ".",
            "..",
            "nested/activity-apps.json",
            "nested\\activity-apps.json",
            "/tmp/activity-apps.json",
            "activite\u{0301}.json",
        ] {
            assert!(
                ActivityStore::at_data_dir_with_apps_file(&dir, invalid).is_err(),
                "expected invalid apps_file {invalid:?} to be rejected"
            );
        }

        let reopened =
            ActivityStore::at_data_dir(&dir, &crate::PlatformProfile::portable()).unwrap();
        let days = reopened.snapshot().unwrap();
        assert_eq!(days.len(), 1);
        assert_eq!(days[0].count, 1);
        drop(reopened);
        crate::fs_ops::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn app_counts_persist_by_year_without_history_or_content() {
        let dir = std::env::temp_dir().join(format!(
            "openless-app-activity-{}",
            uuid::Uuid::new_v4().simple()
        ));
        crate::fs_ops::create_dir_all(&dir).unwrap();
        let store = ActivityStore::at_data_dir(&dir, &crate::PlatformProfile::portable()).unwrap();
        store.bump_app("2026-01-01", Some("Editor")).unwrap();
        store.bump_app("2026-12-31", Some("Editor")).unwrap();
        store.bump_app("2026-06-01", Some("Browser")).unwrap();
        store.bump_app("2025-12-31", Some("Browser")).unwrap();
        store.bump_app("2026-06-01", None).unwrap();
        drop(store);
        let reopened =
            ActivityStore::at_data_dir(&dir, &crate::PlatformProfile::portable()).unwrap();
        assert_eq!(
            reopened.app_counts("2026-").unwrap(),
            vec![("Editor".into(), 2), ("Browser".into(), 1)]
        );
        assert!(reopened.snapshot().unwrap().is_empty());
        crate::fs_ops::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn legacy_and_new_entries_round_trip_without_text() {
        let dir = std::env::temp_dir().join(format!(
            "openless-core-activity-{}",
            uuid::Uuid::new_v4().simple()
        ));
        crate::fs_ops::create_dir_all(&dir).unwrap();
        let path = dir.join("activity.json");
        crate::fs_ops::write(
            &path,
            br#"{"2026-08-01":5,"2026-08-02":{"count":3,"chars":900,"durationMs":12000}}"#,
        )
        .unwrap();
        let store =
            ActivityStore::at_path(path.clone(), &crate::PlatformProfile::portable()).unwrap();
        assert_eq!(
            store.snapshot().unwrap(),
            vec![
                ActivityDay {
                    date: "2026-08-01".into(),
                    count: 5,
                    chars: 0,
                    duration_ms: 0,
                },
                ActivityDay {
                    date: "2026-08-02".into(),
                    count: 3,
                    chars: 900,
                    duration_ms: 12_000,
                },
            ]
        );
        store.bump("2026-08-02", 100, 500).unwrap();
        assert_eq!(store.snapshot().unwrap()[1].count, 4);
        drop(store);
        let _ = crate::fs_ops::remove_dir_all(dir);
    }

    #[test]
    fn chrome_activity_variants_merge_into_one_row() {
        let mut profile = crate::PlatformProfile::portable();
        profile.resolve_activity_desktop_entries = true;
        let store = ActivityStore::in_memory(&profile);
        for name in [
            "google-chrome",
            "Google-chrome",
            "Google Chrome",
            "谷歌浏览器",
            "linux:google-chrome",
            "com.google.Chrome",
        ] {
            store.bump_app("2026-01-01", Some(name)).unwrap();
        }
        store.bump_app("2026-01-02", Some("Chromium")).unwrap();
        assert_eq!(
            store.app_counts("2026-").unwrap(),
            vec![("谷歌浏览器".into(), 6), ("Chromium".into(), 1)]
        );
    }

    #[test]
    fn legacy_chrome_rows_merge_on_read_and_unknown_case_variants_merge() {
        let mut day = BTreeMap::new();
        day.insert("google-chrome".to_string(), 2);
        day.insert("Google Chrome".to_string(), 3);
        day.insert("谷歌浏览器".to_string(), 4);
        day.insert("My Editor".to_string(), 1);
        day.insert("my-editor".to_string(), 2);
        let days = BTreeMap::from([("2026-01-01".to_string(), day)]);
        assert_eq!(
            merge_activity_app_counts(days.iter(), Some(&crate::desktop_apps::DesktopAppIndex::default())),
            vec![("谷歌浏览器".into(), 9), ("My Editor".into(), 3)]
        );
    }

    #[test]
    fn in_memory_store_validates_dates_and_saturates_totals() {
        let store = ActivityStore::in_memory(&crate::PlatformProfile::portable());
        assert_eq!(
            store.bump("not-a-date", 0, 0).unwrap_err().code,
            BackendErrorCode::InvalidArgument
        );
        store.bump("2026-08-27", u64::MAX, u64::MAX).unwrap();
        store.bump("2026-08-27", 1, 1).unwrap();
        let day = store.snapshot().unwrap().pop().unwrap();
        assert_eq!(day.count, 2);
        assert_eq!(day.chars, u64::MAX);
        assert_eq!(day.duration_ms, u64::MAX);
    }
}

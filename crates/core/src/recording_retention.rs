use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::history::HISTORY_CAP;

mod archive;
pub use archive::{
    canonical_recording_session_id, delete_history_with_recordings, export_recording,
    inspect_recording, locate_history_material, locate_history_recording, locate_recording,
    recording_export_file_name, remove_session_recordings, resolve_history_materials,
    HistoryDeleteError, RecordingArchiveError, RecordingInspection,
};

/// Session key for a recording file: `<id>.wav` and `<id>.raw.wav` both map to `<id>`.
/// Returns `None` for anything that is not a recording wav.
///
/// The key must parse as a UUID: session ids always are, and anything else in the directory
/// is a user file that retention must never touch.
pub fn recording_session_key(path: &Path) -> Option<String> {
    if path.extension().and_then(|ext| ext.to_str()) != Some("wav") {
        return None;
    }
    let name = path.file_name()?.to_str()?;
    let stem = name.strip_suffix(".wav")?;
    let session = stem.strip_suffix(".raw").unwrap_or(stem);
    uuid::Uuid::parse_str(session)
        .ok()
        .map(|_| session.to_string())
}

/// Prune by the newest file of each session. A raw and processed pair
/// always occupies a single slot in `keep_sessions`.
pub fn expired_recordings(
    entries: impl IntoIterator<Item = (PathBuf, SystemTime)>,
    retention_days: u32,
    keep_sessions: usize,
    now: SystemTime,
) -> Vec<PathBuf> {
    let mut sessions: HashMap<String, (SystemTime, Vec<PathBuf>)> = HashMap::new();
    for (path, modified) in entries {
        let Some(session) = recording_session_key(&path) else {
            continue;
        };
        let slot = sessions
            .entry(session)
            .or_insert((SystemTime::UNIX_EPOCH, Vec::new()));
        slot.0 = slot.0.max(modified);
        slot.1.push(path);
    }

    let mut doomed = Vec::new();
    sessions.retain(|_, (newest, paths)| {
        let expired = retention_days > 0
            && now
                .duration_since(*newest)
                .is_ok_and(|age| age.as_secs() > u64::from(retention_days) * 86_400);
        if expired {
            doomed.append(paths);
        }
        !expired
    });

    if sessions.len() > keep_sessions {
        let mut ordered: Vec<(SystemTime, Vec<PathBuf>)> = sessions.into_values().collect();
        // Newest first; everything past the cap is dropped.
        ordered.sort_by_key(|a| std::cmp::Reverse(a.0));
        for (_, paths) in ordered.into_iter().skip(keep_sessions) {
            doomed.extend(paths);
        }
    }
    doomed
}

/// Read every regular recording entry in `dir` and return the files that should be deleted.
pub fn recordings_to_prune(
    dir: &Path,
    retention_days: u32,
    keep_sessions: usize,
) -> std::io::Result<Vec<PathBuf>> {
    match crate::fs_ops::symlink_metadata(dir) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Ok(Vec::new()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    }
    let entries = crate::fs_ops::read_dir(dir)?
        .flatten()
        .filter_map(|entry| {
            if !entry.file_type().ok()?.is_file() {
                return None;
            }
            let path = entry.path();
            let modified = entry.metadata().ok()?.modified().ok()?;
            Some((path, modified))
        })
        .collect::<Vec<_>>();
    Ok(expired_recordings(
        entries,
        retention_days,
        keep_sessions,
        SystemTime::now(),
    ))
}

/// Session-count cap from user preferences, clamped to the hard history cap.
pub fn session_cap(max_entries: Option<u32>) -> usize {
    max_entries
        .map(|count| (count as usize).clamp(1, HISTORY_CAP))
        .unwrap_or(HISTORY_CAP)
}

pub struct RecordingExport {
    pub file_name: String,
    pub destination: Option<PathBuf>,
}

pub fn plan_export(
    session_id: &str,
    scope: crate::history::record::HistoryScope,
    preferences: &crate::UserPreferences,
) -> Option<RecordingExport> {
    let file_name = recording_export_file_name(session_id)?;
    let directory = preferences.quick_note_export_directory.trim();
    let destination = (scope == crate::history::record::HistoryScope::QuickNotes
        && !directory.is_empty())
    .then(|| Path::new(directory).join(&file_name));
    Some(RecordingExport {
        file_name,
        destination,
    })
}

impl crate::OpenLessBackend {
    pub fn recording_for_playback(&self, id: &str) -> Result<PathBuf, RecordingArchiveError> {
        locate_recording(self.data_dir(), id)
    }

    pub fn export_history_audio(
        &self,
        id: &str,
        destination: &Path,
    ) -> Result<(), RecordingArchiveError> {
        export_recording(self.data_dir(), id, destination)
    }

    pub fn available_history_materials(
        &self,
        id: &str,
        references: &[crate::HistoryReference],
    ) -> std::collections::HashSet<(String, u32)> {
        resolve_history_materials(self.data_dir(), id, references)
            .into_iter()
            .map(|(sequence, _)| (id.to_owned(), sequence))
            .collect()
    }

    /// A file can outlive a removed or replaced reference in an older snapshot.
    pub fn history_material_for_preview(
        &self,
        id: &str,
        reference: &crate::HistoryReference,
    ) -> Result<Option<PathBuf>, crate::BackendError> {
        let Some(name) = reference.stored_file.as_deref() else {
            return Ok(None);
        };
        if !self
            .read_history_entry(id)?
            .is_some_and(|entry| entry.references.contains(reference))
        {
            return Ok(None);
        }
        Ok(locate_history_material(self.data_dir(), id, name))
    }

    pub fn recording_duration(
        &self,
        session_id: &str,
    ) -> Result<Option<u64>, RecordingArchiveError> {
        match inspect_recording(self.data_dir(), session_id) {
            Ok(Some(info)) => Ok(Some(info.duration_ms)),
            Ok(None) | Err(RecordingArchiveError::UnsafePath) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{expired_recordings, session_cap};
    use crate::history::HISTORY_CAP;
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime};

    const A: &str = "11111111-1111-4111-8111-111111111111";
    const B: &str = "22222222-2222-4222-8222-222222222222";

    fn at(name: &str, seconds_ago: u64) -> (PathBuf, SystemTime) {
        (
            PathBuf::from(name),
            SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 - seconds_ago),
        )
    }

    fn now_at() -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000)
    }

    /// The regression this guards: with a cap of 1 the old file-counting prune kept
    /// `<new>.wav` and `<new>.raw.wav` (two files) and deleted *both* files of the older
    /// session, so the user's "keep 2 recordings" setting silently kept one.
    #[test]
    fn count_cap_keeps_whole_sessions_not_individual_files() {
        let old = format!("{A}.wav");
        let old_raw = format!("{A}.raw.wav");
        let new = format!("{B}.wav");
        let new_raw = format!("{B}.raw.wav");
        let doomed = expired_recordings(
            [
                at(&old, 3600),
                at(&old_raw, 3600),
                at(&new, 60),
                at(&new_raw, 60),
            ],
            0,
            1,
            now_at(),
        );
        assert!(doomed.contains(&PathBuf::from(&old)));
        assert!(doomed.contains(&PathBuf::from(&old_raw)));
        assert!(!doomed.contains(&PathBuf::from(&new)));
        assert!(
            !doomed.contains(&PathBuf::from(&new_raw)),
            "a surviving session keeps both of its files"
        );
    }

    #[test]
    fn age_prune_drops_expired_sessions_whole() {
        let old = format!("{A}.wav");
        let old_raw = format!("{A}.raw.wav");
        let new = format!("{B}.wav");
        let doomed = expired_recordings(
            [at(&old, 3 * 86_400), at(&old_raw, 3 * 86_400), at(&new, 60)],
            1,
            200,
            now_at(),
        );
        assert_eq!(doomed.len(), 2);
        assert!(doomed.contains(&PathBuf::from(&old)));
        assert!(doomed.contains(&PathBuf::from(&old_raw)));
    }

    #[test]
    fn nothing_is_dropped_below_the_cap() {
        let a = format!("{A}.wav");
        let b = format!("{B}.wav");
        assert!(expired_recordings([at(&a, 10), at(&b, 20)], 0, 5, now_at()).is_empty());
        assert!(expired_recordings([at(&a, 10)], 0, 200, now_at()).is_empty());
    }

    /// A stray `user.wav` in the recordings directory is not ours. Treating it as a session
    /// would make retention delete the user's own file.
    #[test]
    fn non_session_files_are_never_selected() {
        let a = format!("{A}.wav");
        let doomed = expired_recordings(
            [at(&a, 10), at("user.wav", 20), at("notes.txt", 99_999)],
            0,
            1,
            now_at(),
        );
        assert!(!doomed.iter().any(|path| path.ends_with("user.wav")));
        assert!(!doomed.iter().any(|path| path.ends_with("notes.txt")));
    }

    #[test]
    fn session_cap_clamps_preferences_to_the_hard_limit() {
        assert_eq!(session_cap(Some(10)), 10);
        assert_eq!(session_cap(Some(0)), 1);
        assert_eq!(session_cap(Some(99_999)), HISTORY_CAP);
        assert_eq!(session_cap(None), HISTORY_CAP);
    }

    #[test]
    fn recordings_to_prune_ignores_symlink_entries_and_symlink_directories() {
        if !crate::fs_ops::test_adapter::supports_symlinks() {
            return;
        }
        let root =
            std::env::temp_dir().join(format!("openless-prune-symlink-{}", uuid::Uuid::new_v4()));
        let real_dir = root.join("real");
        let outside = root.join("outside.wav");
        crate::fs_ops::create_dir_all(&real_dir).unwrap();
        crate::fs_ops::write(&outside, b"outside").unwrap();
        crate::fs_ops::write(real_dir.join(format!("{A}.wav")), b"real").unwrap();
        crate::fs_ops::test_adapter::symlink(&outside, real_dir.join(format!("{B}.wav"))).unwrap();

        let doomed = super::recordings_to_prune(&real_dir, 0, 0).unwrap();
        assert_eq!(doomed, vec![real_dir.join(format!("{A}.wav"))]);

        let linked_dir = root.join("linked");
        crate::fs_ops::test_adapter::symlink(&real_dir, &linked_dir).unwrap();
        assert!(super::recordings_to_prune(&linked_dir, 0, 0)
            .unwrap()
            .is_empty());

        let _ = crate::fs_ops::remove_dir_all(&root);
    }

    #[test]
    fn only_quick_notes_use_the_saved_export_directory() {
        use crate::history::record::HistoryScope;
        let mut prefs = crate::UserPreferences::default();
        assert!(super::plan_export(A, HistoryScope::QuickNotes, &prefs)
            .unwrap()
            .destination
            .is_none());
        prefs.quick_note_export_directory = "  Audio  ".into();
        let note = super::plan_export(A, HistoryScope::QuickNotes, &prefs).unwrap();
        assert_eq!(
            note.destination,
            Some(PathBuf::from("Audio").join(note.file_name))
        );
        assert!(super::plan_export(A, HistoryScope::All, &prefs)
            .unwrap()
            .destination
            .is_none());
        assert!(super::plan_export("invalid", HistoryScope::QuickNotes, &prefs).is_none());
    }
}

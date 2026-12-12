use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::history::HISTORY_CAP;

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

/// Decide which recordings to delete. Returns the files to remove; the caller performs the
/// I/O so both hosts keep their own error reporting.
///
/// `keep_sessions` is how many sessions must **survive this prune**, and it is the
/// caller's decision because the two call sites run at different moments:
/// - the Tauri host prunes *before* writing a new recording but clamps the cap to at least
///   one, so the new file is allowed to be the (n+1)-th until the next prune;
/// - the remote archive prunes while creating the new file, so the new session is not on
///   disk yet and the caller must reserve its slot (`keep - 1`).
///
/// A session whose newest file is older than `retention_days` (when non-zero) is dropped
/// whole; then the newest `keep_sessions` of the survivors are kept, also whole.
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

/// Read every entry in `dir` and return the recording files that should be deleted.
pub fn recordings_to_prune(
    dir: &Path,
    retention_days: u32,
    keep_sessions: usize,
) -> std::io::Result<Vec<PathBuf>> {
    if !crate::fs_ops::exists(dir)? {
        return Ok(Vec::new());
    }
    let entries = crate::fs_ops::read_dir(dir)?
        .flatten()
        .filter_map(|entry| {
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
            [
                at(&old, 3 * 86_400),
                at(&old_raw, 3 * 86_400),
                at(&new, 60),
            ],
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
}

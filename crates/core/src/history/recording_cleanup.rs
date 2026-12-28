//! Local-only work queue. A history deletion and its cleanup intent share one commit.
use super::*;
use crate::persistence::persistence_error;
use crate::recording_retention::canonical_recording_session_id;

const PREFIX: &str = "recording-cleanup:";

pub(super) fn enqueue(tx: &rusqlite::Transaction<'_>, id: &str) -> Result<(), BackendError> {
    if canonical_recording_session_id(id).is_some() {
        crate::store::store_meta_set(tx, &format!("{PREFIX}{id}"), "1")?;
    }
    Ok(())
}

impl HistoryStore {
    pub(crate) fn pending_recording_cleanup(&self) -> Result<Vec<String>, BackendError> {
        self.doc.read(|conn| {
            let mut query = conn
                .prepare("SELECT key FROM store_meta WHERE key GLOB ?1")
                .map_err(|_| persistence_error("prepare recording cleanup"))?;
            let rows = query
                .query_map([format!("{PREFIX}*")], |row| row.get::<_, String>(0))
                .map_err(|_| persistence_error("read recording cleanup"))?;
            let mut ids = Vec::new();
            for key in rows {
                let key = key.map_err(|_| persistence_error("decode recording cleanup"))?;
                if let Some(id) = key
                    .strip_prefix(PREFIX)
                    .and_then(canonical_recording_session_id)
                {
                    ids.push(id.to_owned());
                }
            }
            Ok(ids)
        })
    }

    pub(crate) fn finish_recording_cleanup(&self, ids: &[String]) -> Result<(), BackendError> {
        if ids.is_empty() {
            return Ok(());
        }
        crate::store::automatic_mutation(|| {
            self.doc.store(|tx| {
                for id in ids {
                    tx.execute(
                        "DELETE FROM store_meta WHERE key = ?1",
                        [format!("{PREFIX}{id}")],
                    )
                    .map_err(|_| persistence_error("finish recording cleanup"))?;
                }
                Ok(())
            })
        })
    }
}

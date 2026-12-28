use super::*;
use std::collections::BTreeSet;

#[derive(Serialize, serde::Deserialize)]
pub(super) struct Progress {
    head: String,
    files: BTreeSet<String>,
    uploaded: BTreeSet<String>,
    pub cut: u64,
    pub scopes: Scopes,
}

impl Ledger {
    pub(super) fn freeze(&self, db: &Connection, intent: &Intent) -> Result<()> {
        let progress = Progress {
            head: vault::hash(&intent.head),
            files: intent.files.iter().map(|(path, _)| path.clone()).collect(),
            uploaded: intent.uploaded.clone(),
            cut: intent.cut,
            scopes: intent.scopes.clone(),
        };
        require(progress.uploaded.is_subset(&progress.files))?;
        require(
            db.execute(
                "INSERT OR IGNORE INTO sync_intent VALUES(1,?1),(2,?2)",
                params![
                    self.seal("sync.intent", intent)?,
                    self.seal("sync.progress", &progress)?
                ],
            )
            .stored()?
                == 2,
        )
    }

    pub(super) fn note_upload(&self, db: &Connection, head: &[u8], path: &str) -> Result<()> {
        let mut progress = self.progress(db)?.ok_or(Fault::Busy)?;
        require(progress.head == vault::hash(head) && progress.files.contains(path))?;
        if progress.uploaded.insert(path.to_owned()) {
            require(
                db.execute(
                    "UPDATE sync_intent SET payload=?1 WHERE slot=2",
                    [self.seal("sync.progress", &progress)?],
                )
                .stored()?
                    == 1,
            )?;
        }
        Ok(())
    }

    pub(super) fn progress(&self, db: &Connection) -> Result<Option<Progress>> {
        let value: Option<Vec<u8>> = db
            .query_row("SELECT payload FROM sync_intent WHERE slot=2", [], |r| {
                r.get(0)
            })
            .optional()
            .stored()?;
        value.map(|v| self.unseal("sync.progress", &v)).transpose()
    }

    pub(super) fn intent_at(&self, db: &Connection) -> Result<Option<Intent>> {
        let value: Option<Vec<u8>> = db
            .query_row("SELECT payload FROM sync_intent WHERE slot=1", [], |r| {
                r.get(0)
            })
            .optional()
            .stored()?;
        let progress = self.progress(db)?;
        if value.is_none() && progress.is_none() {
            return Ok(None);
        }
        let progress = progress.ok_or(Fault::Storage)?;
        let mut intent: Intent = self.unseal("sync.intent", &value.ok_or(Fault::Storage)?)?;
        if vault::hash(&intent.head) != progress.head
            || intent.cut != progress.cut
            || intent.scopes != progress.scopes
            || !progress.uploaded.is_subset(&progress.files)
            || intent
                .files
                .iter()
                .any(|(path, _)| !progress.files.contains(path))
        {
            return Err(Fault::Storage);
        }
        intent.uploaded = progress.uploaded;
        Ok(Some(intent))
    }
}

use super::*;
use parking_lot::Mutex;
use rusqlite::{params, Connection};
use std::path::Path;

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PairedDevice {
    pub device_id: String,
    pub device_name: String,
    /// Raw Ed25519 verification key.
    pub public_key: String,
    pub clipboard_sync_enabled: bool,
    pub paired_at: u64,
}

/// Use a private database per desktop identity. Only the authenticated
/// first handshake can insert a row. Re-pairing never revives old sessions.
pub struct PairingStore(Mutex<Connection>);
impl PairingStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let db = Connection::open(path)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS remote_input_pairs(
            device_id TEXT PRIMARY KEY NOT NULL, device_name TEXT NOT NULL,
            public_key TEXT UNIQUE NOT NULL, clipboard_sync_enabled INTEGER NOT NULL DEFAULT 0,
            paired_at INTEGER NOT NULL, generation TEXT NOT NULL)",
        )?;
        Ok(Self(Mutex::new(db)))
    }
    pub fn list(&self) -> Result<Vec<PairedDevice>> {
        let db = self.0.lock();
        let mut query = db.prepare(
            "SELECT device_id, device_name, public_key, clipboard_sync_enabled, paired_at
             FROM remote_input_pairs ORDER BY device_id",
        )?;
        let rows = query.query_map([], |r| {
            Ok(PairedDevice {
                device_id: r.get(0)?,
                device_name: r.get(1)?,
                public_key: r.get(2)?,
                clipboard_sync_enabled: r.get(3)?,
                paired_at: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    pub fn revoke(&self, device_id: &str) -> Result<bool> {
        Ok(self.0.lock().execute(
            "DELETE FROM remote_input_pairs WHERE device_id=?",
            [device_id],
        )? == 1)
    }
    pub fn set_clipboard_sync_enabled(&self, device_id: &str, enabled: bool) -> Result<()> {
        ensure!(
            self.0.lock().execute(
                "UPDATE remote_input_pairs SET clipboard_sync_enabled=? WHERE device_id=?",
                params![enabled, device_id]
            )? == 1,
            "unknown device"
        );
        Ok(())
    }
    pub(super) fn pair(&self, id: &str, name: &str, key: &str) -> Result<String> {
        let generation = uuid::Uuid::new_v4().to_string();
        self.0.lock().execute(
            "INSERT INTO remote_input_pairs(device_id, device_name, public_key, paired_at, generation)
             VALUES(?,?,?,?,?)",
            params![id, name, key, now()?, generation],
        )?;
        Ok(generation)
    }
    pub(super) fn authenticate(&self, id: &str, key: &str) -> Result<String> {
        Ok(self.0.lock().query_row(
            "SELECT generation FROM remote_input_pairs WHERE device_id=? AND public_key=?",
            [id, key],
            |r| r.get(0),
        )?)
    }
    pub(super) fn authorize(&self, id: &str, generation: &str, clipboard: bool) -> Result<()> {
        let enabled: bool = self.0.lock().query_row(
            "SELECT clipboard_sync_enabled FROM remote_input_pairs
             WHERE device_id=? AND generation=?",
            [id, generation],
            |r| r.get(0),
        )?;
        ensure!(!clipboard || enabled, "clipboard sync disabled");
        Ok(())
    }
}

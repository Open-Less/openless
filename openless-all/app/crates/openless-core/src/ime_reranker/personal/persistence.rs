//! Private-directory sidecar journal. Frames are bounded, checksummed state images; a
//! snapshot compacts every four mutations. No I/O occurs before the learning privacy gate.
//! The host must supply an app-private, non-backed-up directory and serialize owners.
use super::*;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::PathBuf,
};

const MAX_FRAME: usize = 8 * 1024 * 1024;
#[derive(Serialize, Deserialize)]
struct Image {
    revision: u64,
    epoch: u64,
    next: u64,
    events: BTreeMap<u64, Event>,
    ack: Option<(u64, u64, u64)>,
}
impl Image {
    fn of(s: &Store, revision: u64) -> Self {
        Self {
            revision,
            epoch: s.epoch,
            next: s.next,
            events: s.events.clone(),
            ack: s
                .last_sample
                .map(|s| (s.session_id.0, s.editor_generation, s.context_revision)),
        }
    }
    fn valid(&self) -> bool {
        self.events.len() <= Store::MAX_EVENTS
            && self.events.iter().all(|(id, e)| {
                *id > 0
                    && *id <= self.next
                    && e.day.is_finite()
                    && e.day >= 0.
                    && Key::new(
                        e.key.namespace,
                        e.key.schema,
                        e.key.mode,
                        &e.key.reading,
                        &e.key.word,
                        e.key.context.as_deref(),
                    )
                    .is_some()
            })
    }
}
fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x100000001b3)
    })
}
fn frame(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 12);
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&checksum(bytes).to_le_bytes());
    out.extend_from_slice(bytes);
    out
}
fn frames(bytes: &[u8]) -> (Vec<Image>, usize) {
    let mut images = Vec::new();
    let mut at = 0;
    while bytes.len() - at >= 12 {
        let n = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        if n > MAX_FRAME || n > bytes.len() - at - 12 {
            break;
        }
        let data = &bytes[at + 12..at + 12 + n];
        if checksum(data) != u64::from_le_bytes(bytes[at + 4..at + 12].try_into().unwrap()) {
            break;
        }
        let Ok(image) = serde_json::from_slice::<Image>(data) else {
            break;
        };
        if !image.valid() {
            break;
        }
        images.push(image);
        at += n + 12;
    }
    (images, at)
}
fn read_bounded(path: &std::path::Path, max: u64) -> io::Result<Vec<u8>> {
    match fs::metadata(path) {
        Ok(m) if m.len() <= max => fs::read(path),
        Ok(_) => Err(io::Error::other("sidecar size limit")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}
pub struct Journal {
    dir: PathBuf,
    loaded: bool,
    previous: Vec<u8>,
    writes: usize,
    revision: u64,
    wal_len: u64,
    lease: Option<File>,
}
impl Journal {
    /// Configuration only; deliberately does not stat/open/create anything.
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            loaded: false,
            previous: Vec::new(),
            writes: 0,
            revision: 0,
            wal_len: 0,
            lease: None,
        }
    }
    pub fn is_loaded(&self) -> bool {
        self.loaded
    }
    fn atomic(&self, name: &str, data: &[u8]) -> io::Result<()> {
        let tmp = self.dir.join(format!("{name}.tmp"));
        let mut f = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&tmp)?;
        crate::fs_ops::set_private_file_permissions(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        fs::rename(tmp, self.dir.join(name))?;
        File::open(&self.dir)?.sync_all()
    }
    pub fn load(&mut self, policy: PrivacyPolicy, store: &mut Store) -> io::Result<()> {
        if !policy.permits(DataUse::Learning) || self.loaded {
            return Ok(());
        }
        fs::create_dir_all(&self.dir)?;
        crate::fs_ops::set_private_directory_permissions(&self.dir)?;
        if self.lease.is_none() {
            let lease = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(self.dir.join("owner.lock"))?;
            lease.try_lock().map_err(io::Error::other)?;
            self.lease = Some(lease);
        }
        let tomb = read_bounded(&self.dir.join("epoch"), 16)?;
        let (epoch, next) = if tomb.len() == 16 {
            (
                u64::from_le_bytes(tomb[..8].try_into().unwrap()),
                u64::from_le_bytes(tomb[8..].try_into().unwrap()),
            )
        } else if tomb.is_empty() {
            (0, 0)
        } else {
            return Err(io::Error::other("invalid tombstone"));
        };
        let snap = read_bounded(&self.dir.join("snapshot"), (MAX_FRAME + 12) as u64)?;
        let wal = read_bounded(&self.dir.join("wal"), (4 * (MAX_FRAME + 12)) as u64)?;
        let (mut images, _) = frames(&snap);
        let (logs, valid) = frames(&wal);
        images.extend(logs);
        if let Some(image) = images
            .into_iter()
            .filter(|i| i.epoch >= epoch)
            .max_by_key(|i| (i.epoch, i.revision))
        {
            self.revision = image.revision;
            store.events = image.events;
            store.next = image.next;
            store.epoch = image.epoch;
            store.last_sample = image.ack.map(|(s, e, c)| Scope {
                session_id: crate::ime_transaction::SessionId(s),
                editor_generation: e,
                context_revision: c,
            });
            store.rebuild_index();
        } else {
            store.clear();
            store.epoch = epoch;
        }
        store.next = store.next.max(next);
        // Drop a torn tail before any subsequent append, otherwise later valid records hide behind it.
        let f = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.dir.join("wal"))?;
        f.set_len(valid as u64)?;
        f.sync_all()?;
        self.writes = frames(&wal[..valid]).0.len();
        self.wal_len = valid as u64;
        self.previous = serde_json::to_vec(&Image::of(store, self.revision))?;
        self.loaded = true;
        Ok(())
    }
    pub fn save(&mut self, policy: PrivacyPolicy, store: &Store) -> io::Result<()> {
        if !policy.permits(DataUse::Learning) || !self.loaded {
            return Ok(());
        }
        let current = serde_json::to_vec(&Image::of(store, self.revision))?;
        if current == self.previous {
            return Ok(());
        }
        let revision = self
            .revision
            .checked_add(1)
            .ok_or_else(|| io::Error::other("journal revision exhausted"))?;
        let bytes = serde_json::to_vec(&Image::of(store, revision))?;
        if bytes.len() > MAX_FRAME {
            return Err(io::Error::other("sidecar frame limit"));
        }
        // Durable deletion barrier precedes every state publication. An old snapshot can
        // never revive data after clear/forget/revocation, even if compaction is interrupted.
        let mut tomb = store.epoch.to_le_bytes().to_vec();
        tomb.extend_from_slice(&store.next.to_le_bytes());
        self.atomic("epoch", &tomb)?;
        if self.writes >= 3 {
            self.atomic("snapshot", &frame(&bytes))?;
            self.atomic("wal", &[])?;
            self.writes = 0;
            self.wal_len = 0;
        } else {
            let mut f = OpenOptions::new()
                .append(true)
                .create(true)
                .open(self.dir.join("wal"))?;
            // Roll back any partial prior append before retrying it.
            f.set_len(self.wal_len)?;
            let frame = frame(&bytes);
            f.write_all(&frame)?;
            f.sync_all()?;
            self.wal_len += frame.len() as u64;
            self.writes += 1;
        }
        self.revision = revision;
        self.previous = bytes;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn policy() -> PrivacyPolicy {
        PrivacyPolicy {
            field: crate::ime_transaction::FieldKind::Normal,
            allow_personalization: true,
        }
    }
    #[test]
    fn ime_journal_recovers_tail_and_tombstone_blocks_old_snapshot() {
        let dir = std::env::temp_dir().join(format!("ime-journal-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut j = Journal::new(dir.clone());
        let mut s = Store::default();
        j.load(policy(), &mut s).unwrap();
        let k = Key::new(Namespace::Learned, 1, 0, "ni", "你", None).unwrap();
        s.reject(policy(), k.clone(), 0., false).unwrap();
        j.save(policy(), &s).unwrap();
        OpenOptions::new()
            .append(true)
            .open(dir.join("wal"))
            .unwrap()
            .write_all(b"bad tail")
            .unwrap();
        drop(j);
        let mut j = Journal::new(dir.clone());
        let mut restored = Store::default();
        j.load(policy(), &mut restored).unwrap();
        assert_eq!(restored.len(policy()), Ok(1));
        restored.reject(policy(), k, 1., false).unwrap();
        j.save(policy(), &restored).unwrap();
        let old = fs::read(dir.join("wal")).unwrap();
        restored.clear();
        j.save(policy(), &restored).unwrap();
        fs::write(dir.join("snapshot"), old).unwrap();
        fs::write(dir.join("wal"), []).unwrap();
        drop(j);
        let mut clean = Store::default();
        Journal::new(dir.clone())
            .load(policy(), &mut clean)
            .unwrap();
        assert_eq!(clean.len(policy()), Ok(0));
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn ime_compaction_snapshot_wins_over_pretruncate_wal_and_persists_ack_barrier() {
        let dir = std::env::temp_dir().join(format!("ime-compact-{}", uuid::Uuid::new_v4()));
        let mut j = Journal::new(dir.clone());
        let mut s = Store::default();
        j.load(policy(), &mut s).unwrap();
        let key = Key::new(Namespace::Learned, 1, 0, "ni", "你", None).unwrap();
        for day in 0..3 {
            s.reject(policy(), key.clone(), day as f64, false).unwrap();
            j.save(policy(), &s).unwrap();
        }
        let old_wal = fs::read(dir.join("wal")).unwrap();
        s.last_sample = Some(Scope {
            session_id: crate::ime_transaction::SessionId(7),
            editor_generation: 8,
            context_revision: 9,
        });
        s.undo(policy(), 1).unwrap(); // mutation with unchanged next/epoch requires journal revision
        j.save(policy(), &s).unwrap();
        fs::write(dir.join("wal"), old_wal).unwrap(); // crash after snapshot rename, before truncation
        drop(j);
        let mut recovered = Store::default();
        let mut j = Journal::new(dir.clone());
        j.load(policy(), &mut recovered).unwrap();
        assert_eq!(recovered.len(policy()), Ok(2));
        assert_eq!(recovered.last_sample, s.last_sample);
        assert!(!recovered.events.contains_key(&1));
        // An unchanged state does not append a duplicate ack image.
        let len = fs::metadata(dir.join("wal")).unwrap().len();
        j.save(policy(), &recovered).unwrap();
        assert_eq!(fs::metadata(dir.join("wal")).unwrap().len(), len);
        for day in 4..12 {
            recovered
                .reject(policy(), key.clone(), day as f64, false)
                .unwrap();
            j.save(policy(), &recovered).unwrap();
            assert!(fs::metadata(dir.join("wal")).unwrap().len() <= 3 * (MAX_FRAME as u64 + 12));
        }
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn ime_persistent_owner_is_exclusive_and_released_on_drop() {
        let dir = std::env::temp_dir().join(format!("ime-lease-{}", uuid::Uuid::new_v4()));
        let mut one = Journal::new(dir.clone());
        one.load(policy(), &mut Store::default()).unwrap();
        let mut two = Journal::new(dir.clone());
        assert!(two.load(policy(), &mut Store::default()).is_err());
        drop(one);
        two.load(policy(), &mut Store::default()).unwrap();
        drop(two);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn ime_private_fields_do_not_even_create_directory() {
        let dir = std::env::temp_dir().join(format!("ime-private-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut j = Journal::new(dir.clone());
        let mut s = Store::default();
        for field in [
            crate::ime_transaction::FieldKind::Password,
            crate::ime_transaction::FieldKind::Unknown,
        ] {
            let p = PrivacyPolicy {
                field,
                allow_personalization: true,
            };
            j.load(p, &mut s).unwrap();
            j.save(p, &s).unwrap();
        }
        assert!(!dir.exists());
    }
}

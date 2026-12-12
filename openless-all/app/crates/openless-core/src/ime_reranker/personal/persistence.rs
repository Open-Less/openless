//! Private-directory sidecar journal. Frames are bounded, checksummed state images; a
//! snapshot compacts every four mutations. No I/O occurs before the learning privacy gate.
//! The host must supply an app-private, non-backed-up directory and serialize owners.
use super::*;
use crate::fs_ops::{self as fs, File, OpenOptions};
use std::{
    io::{self, Write},
    path::PathBuf,
};

const MAX_FRAME: usize = 8 * 1024 * 1024;
#[derive(Serialize, Deserialize)]
struct Image {
    #[serde(default)]
    anchor: Option<(f64, f64)>,
    revision: u64,
    epoch: u64,
    next: u64,
    events: BTreeMap<u64, Event>,
    ack: Option<(u64, u64, u64)>,
}
impl Image {
    fn of(s: &Store, revision: u64) -> Self {
        #[cfg(test)]
        IMAGE_COPIES.with(|n| n.set(n.get() + 1));
        Self {
            revision,
            anchor: s.anchor,
            epoch: s.epoch,
            next: s.next,
            events: s.events.clone(),
            ack: s
                .last_sample
                .map(|s| (s.session_id.0, s.editor_generation, s.context_revision)),
        }
    }
    fn valid(&self) -> bool {
        self.anchor.is_none_or(|(day, wall)| {
            day.is_finite() && day >= 0. && wall.is_finite() && wall >= 0.
        }) && self.events.len() <= Store::MAX_EVENTS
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
    saved_version: Option<u64>,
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
            saved_version: None,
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
        fs::sync_directory(&self.dir)
    }
    fn acquire(&mut self) -> io::Result<()> {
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
        Ok(())
    }
    /// Explicit erasure reads only the epoch barrier, never personal record contents.
    fn erase(&mut self, store: &mut Store) -> io::Result<()> {
        self.acquire()?;
        let tomb = read_bounded(&self.dir.join("epoch"), 16)?;
        let epoch = if tomb.len() == 16 {
            u64::from_le_bytes(tomb[..8].try_into().unwrap())
        } else if tomb.is_empty() {
            0
        } else {
            return Err(io::Error::other("invalid tombstone"));
        };
        store.clear();
        store.epoch = epoch
            .checked_add(1)
            .ok_or_else(|| io::Error::other("epoch exhausted"))?;
        let mut barrier = store.epoch.to_le_bytes().to_vec();
        barrier.extend_from_slice(&store.next.to_le_bytes());
        // Commit the anti-resurrection barrier before removing either old image.
        self.atomic("epoch", &barrier)?;
        self.atomic("snapshot", &[])?;
        self.atomic("wal", &[])?;
        self.revision = 0;
        self.writes = 0;
        self.wal_len = 0;
        self.previous = serde_json::to_vec(&Image::of(store, 0))?;
        self.saved_version = Some(store.dirty_version());
        self.loaded = true;
        Ok(())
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
            store.anchor = image.anchor;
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
        self.saved_version = Some(store.dirty_version());
        self.loaded = true;
        Ok(())
    }
    pub fn save(&mut self, policy: PrivacyPolicy, store: &Store) -> io::Result<()> {
        if !policy.permits(DataUse::Learning)
            || !self.loaded
            || self.saved_version == Some(store.dirty_version())
        {
            return Ok(());
        }
        let current = serde_json::to_vec(&Image::of(store, self.revision))?;
        if current == self.previous {
            self.saved_version = Some(store.dirty_version());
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
        self.saved_version = Some(store.dirty_version());
        Ok(())
    }
}

/// Bounded single-writer mailbox: one in-flight image and one replaceable latest image.
/// Replacing an image is lossless because each image contains the complete event ledger,
/// epoch and acknowledgement barrier. Only flush() confirms durability.
pub struct AsyncJournal {
    dir: PathBuf,
    shared: std::sync::Arc<(std::sync::Mutex<Mailbox>, std::sync::Condvar)>,
    worker: Option<std::thread::JoinHandle<()>>,
    initial: Option<std::sync::mpsc::Receiver<io::Result<Store>>>,
    loaded: bool,
    submitted_epoch: u64,
    submitted_version: u64,
}
#[derive(Default)]
struct Mailbox {
    pending: Option<(u64, Store)>,
    submitted: u64,
    durable: u64,
    error: Option<String>,
    erase: Option<u64>,
    erasing: bool,
    erased: Option<io::Result<Store>>,
    erase_error: Option<String>,
    stop: bool,
    #[cfg(test)]
    recovery_paused: bool,
    #[cfg(test)]
    paused: bool,
}
impl AsyncJournal {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            shared: Default::default(),
            worker: None,
            initial: None,
            loaded: false,
            submitted_epoch: 0,
            submitted_version: 0,
        }
    }
    pub fn is_loaded(&self) -> bool {
        self.loaded
    }
    /// Nonblocking cold admission; only personal mutations need to wait for recovery.
    pub fn load(&mut self, policy: PrivacyPolicy, store: &mut Store) -> io::Result<()> {
        self.load_inner(policy, store, false)
    }
    /// Explicit deletion is permitted even with learning disabled. Work remains off-actor.
    pub fn erase_cold(&mut self, store: &mut Store) -> io::Result<()> {
        if self.loaded {
            return Ok(());
        }
        if self.worker.as_ref().is_some_and(|w| w.is_finished()) {
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
            self.initial = None;
        }
        {
            let (lock, wake) = &*self.shared;
            let mut m = lock.lock().unwrap();
            if m.erase.is_none() && !m.erasing && m.erased.is_none() {
                m.submitted = m
                    .submitted
                    .checked_add(1)
                    .ok_or_else(|| io::Error::other("mailbox revision exhausted"))?;
                m.erase = Some(m.submitted);
                m.erase_error = None;
                wake.notify_one();
            }
        }
        self.load_inner(
            PrivacyPolicy {
                field: crate::ime_transaction::FieldKind::Normal,
                allow_personalization: true,
            },
            store,
            true,
        )
    }
    fn load_inner(
        &mut self,
        policy: PrivacyPolicy,
        store: &mut Store,
        erase: bool,
    ) -> io::Result<()> {
        if !policy.permits(DataUse::Learning) || self.loaded {
            return Ok(());
        }
        if self.worker.is_none() {
            let dir = self.dir.clone();
            let shared = self.shared.clone();
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            self.initial = Some(rx);
            self.worker = Some(
                std::thread::Builder::new()
                    .name("ime-personal-io".into())
                    .spawn(move || {
                        let mut journal = Journal::new(dir);
                        let mut recovered = Store::default();
                        let (lock, wake) = &*shared;
                        #[cfg(test)]
                        {
                            let mut m = lock.lock().unwrap();
                            while m.recovery_paused {
                                m = wake.wait(m).unwrap();
                            }
                        }
                        // A cold explicit erase bypasses record recovery entirely. A request
                        // arriving during ordinary recovery is retained in the same mailbox.
                        let recovery = if erase {
                            Ok(())
                        } else {
                            journal.load(policy, &mut recovered)
                        };
                        if tx.send(recovery.map(|_| recovered)).is_err() {
                            return;
                        }
                        loop {
                            let mut m = lock.lock().unwrap();
                            while m.pending.is_none() && m.erase.is_none() && !m.stop {
                                m = wake.wait(m).unwrap();
                            }
                            #[cfg(test)]
                            while m.paused && !m.stop {
                                m = wake.wait(m).unwrap();
                            }
                            if let Some(revision) = m.erase.take() {
                                m.erasing = true;
                                drop(m);
                                let mut empty = Store::default();
                                let result = journal.erase(&mut empty);
                                let mut m = lock.lock().unwrap();
                                m.erasing = false;
                                match result {
                                    Ok(()) => {
                                        m.durable = revision;
                                        m.error = None;
                                        m.erased = Some(Ok(empty));
                                    }
                                    Err(e) => {
                                        m.error = Some(e.to_string());
                                        m.erase_error = Some(e.to_string());
                                        m.erased = Some(Err(e));
                                    }
                                }
                                wake.notify_all();
                                continue;
                            }
                            let Some((revision, image)) = m.pending.take() else {
                                break;
                            };
                            drop(m);
                            let result = journal.save(policy, &image);
                            let mut m = lock.lock().unwrap();
                            match result {
                                Ok(()) => {
                                    m.durable = revision;
                                    m.error = None;
                                }
                                Err(e) => {
                                    m.error = Some(e.to_string());
                                    // Retain the newest complete image on I/O failure. A later
                                    // save/flush retries; never acknowledge a failed deletion.
                                    if m.pending.is_none() {
                                        m.pending = Some((revision, image));
                                    }
                                    wake.notify_all();
                                    if m.stop {
                                        break;
                                    }
                                    m = wake
                                        .wait_timeout(m, std::time::Duration::from_millis(200))
                                        .unwrap()
                                        .0;
                                }
                            }
                            wake.notify_all();
                            if m.stop && m.pending.is_none() {
                                break;
                            }
                        }
                    })?,
            );
        }
        {
            let mut m = self.shared.0.lock().unwrap();
            if let Some(result) = m.erased.take() {
                self.initial = None; // Discard the pre-erasure recovery image/error.
                *store = result?;
                self.submitted_epoch = store.epoch;
                self.submitted_version = store.dirty_version();
                self.loaded = true;
            } else if m.erase.is_some() || m.erasing {
                return Ok(());
            }
        }
        if let Some(rx) = &self.initial {
            match rx.try_recv() {
                Ok(Ok(recovered)) => {
                    *store = recovered;
                    self.submitted_epoch = store.epoch;
                    self.submitted_version = store.dirty_version();
                    self.loaded = true;
                    self.initial = None;
                }
                Ok(Err(e)) => {
                    self.initial = None;
                    return Err(e);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return Err(io::Error::other("personal worker unavailable"))
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => (),
            }
        }
        if !self.loaded && self.initial.is_none() {
            return Err(io::Error::other("personal recovery failed"));
        }
        Ok(())
    }
    /// Optional off-hot-path startup barrier. Sensitive fields never start recovery.
    pub fn prepare(&mut self, policy: PrivacyPolicy, store: &mut Store) -> io::Result<()> {
        // A lifecycle barrier may await explicit erasure, but cannot publish a personal
        // recovery image after authorization was revoked.
        if !policy.permits(DataUse::Learning) {
            return self.flush();
        }
        self.load(policy, store)?;
        // A queued erasure wins over any pre-erasure initial image.
        self.flush()?;
        self.load(policy, store)?;
        if let Some(rx) = self.initial.take() {
            *store = rx.recv().map_err(io::Error::other)??;
            self.submitted_epoch = store.epoch;
            self.submitted_version = store.dirty_version();
            self.loaded = true;
        }
        Ok(())
    }
    pub fn needs_save(&self, store: &Store) -> bool {
        self.loaded && self.submitted_version != store.dirty_version()
    }
    pub fn save(&mut self, policy: PrivacyPolicy, store: &Store) -> io::Result<()> {
        if !self.needs_save(store)
            || (!policy.permits(DataUse::Learning) && store.epoch <= self.submitted_epoch)
        {
            return Ok(());
        }
        self.submitted_epoch = store.epoch;
        let (lock, wake) = &*self.shared;
        let mut m = lock.lock().unwrap();
        m.submitted = m
            .submitted
            .checked_add(1)
            .ok_or_else(|| io::Error::other("mailbox revision exhausted"))?;
        m.pending = Some((m.submitted, store.clone()));
        self.submitted_version = store.dirty_version();
        let error = m.error.clone();
        wake.notify_one();
        error.map_or(Ok(()), |e| Err(io::Error::other(e)))
    }
    /// Lifecycle-only durability barrier; NEVER call on a key/ack dispatch path.
    pub fn flush(&self) -> io::Result<()> {
        let (lock, wake) = &*self.shared;
        let mut m = lock.lock().unwrap();
        let target = m.submitted;
        if let Some(error) = &m.erase_error {
            return Err(io::Error::other(error.clone()));
        }
        m.error = None;
        wake.notify_one();
        while m.durable < target {
            if let Some(e) = &m.error {
                return Err(io::Error::other(e.clone()));
            }
            m = wake.wait(m).unwrap();
        }
        Ok(())
    }
}
impl Drop for AsyncJournal {
    fn drop(&mut self) {
        let _ = self.flush();
        let (lock, wake) = &*self.shared;
        lock.lock().unwrap().stop = true;
        wake.notify_one();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
thread_local! { static IMAGE_COPIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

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
    fn ime_dirty_gate_skips_images_and_mailbox_but_keeps_ack_undo_and_tombstones() {
        use crate::ime_transaction::{
            Candidate, CandidateId, CandidateSource, Dispatch, SessionId, Target, WriteResult,
        };
        let dir = std::env::temp_dir().join(format!("ime-dirty-{}", uuid::Uuid::new_v4()));
        let mut store = Store::default();
        let mut journal = AsyncJournal::new(dir.clone());
        journal.prepare(policy(), &mut store).unwrap();
        let version = store.dirty_version();
        for _ in 0..100 {
            assert!(!store.undo(policy(), 999).unwrap());
            let checkpoint = store.checkpoint(policy()).unwrap();
            store.restore(policy(), checkpoint).unwrap();
            journal.save(policy(), &store).unwrap();
        }
        assert_eq!(version, store.dirty_version());
        assert_eq!(journal.shared.0.lock().unwrap().submitted, 0);
        let mut ime = ImeTransaction::new(SessionId(42));
        ime.enter_editor(policy(), Target::Verified).unwrap();
        ime.refresh(0..0, "nihao", "", "").unwrap();
        let request = ime.reserve_candidates(CandidateSource::Local).unwrap();
        ime.publish(
            request,
            vec![Candidate::new(CandidateId(1), "你好".into(), 0..5)],
        )
        .unwrap();
        let press = ime
            .preferred_press(ime.snapshot().unwrap().candidate_revision())
            .unwrap();
        ime.pending_commit(press).unwrap();
        let Dispatch::Write(write) = ime
            .host_write(ime.scope(), ime.replace_anchor(), Target::Verified)
            .unwrap()
        else {
            panic!("write")
        };
        ime.ack(write.token, WriteResult::Applied).unwrap();
        let sample = ime.take_learning().unwrap();
        let key = Key::new(Namespace::Learned, 1, 0, "nihao", "你好", None).unwrap();
        assert_eq!(
            store.record(&sample, &ime, key.clone(), 0., false, true),
            Ok(None)
        );
        journal.save(policy(), &store).unwrap();
        let ack_version = store.dirty_version();
        assert_eq!(
            store.record(&sample, &ime, key.clone(), 0., false, true),
            Err(Error::Stale)
        );
        assert_eq!(ack_version, store.dirty_version());
        journal.save(policy(), &store).unwrap();
        assert_eq!(journal.shared.0.lock().unwrap().submitted, 1);
        journal.flush().unwrap();
        let id = store.reject(policy(), key, 0., false).unwrap();
        journal.save(policy(), &store).unwrap();
        store.undo(policy(), id).unwrap();
        journal.save(policy(), &store).unwrap();
        store.forget_word("不存在"); // tombstone is a mutation even with an empty ledger
        journal.save(policy(), &store).unwrap();
        store.revoke_namespace(Namespace::Contact);
        journal.save(policy(), &store).unwrap();
        store.clear();
        journal.save(policy(), &store).unwrap();
        journal.flush().unwrap();
        assert_eq!(journal.shared.0.lock().unwrap().submitted, 6);
        drop(journal);
        let mut recovered = Store::default();
        let mut journal = Journal::new(dir.clone());
        journal.load(policy(), &mut recovered).unwrap();
        assert_eq!(recovered.last_sample, Some(sample.scope()));
        assert_eq!(recovered.epoch, store.epoch);
        IMAGE_COPIES.with(|n| n.set(0));
        for _ in 0..100 {
            journal.save(policy(), &recovered).unwrap();
        }
        assert_eq!(IMAGE_COPIES.with(|n| n.get()), 0);
        drop(journal);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn ime_erased_journal_can_persist_new_learning() {
        let dir = std::env::temp_dir().join(format!("ime-erase-relearn-{}", uuid::Uuid::new_v4()));
        let mut journal = Journal::new(dir.clone());
        let mut store = Store::default();
        journal.load(policy(), &mut store).unwrap();
        let k = Key::new(Namespace::Learned, 1, 0, "ni", "你", None).unwrap();
        store.reject(policy(), k.clone(), 0., false).unwrap();
        journal.save(policy(), &store).unwrap();
        journal.erase(&mut store).unwrap();
        store.reject(policy(), k, 1., false).unwrap();
        journal.save(policy(), &store).unwrap();
        drop(journal);
        let mut restored = Store::default();
        Journal::new(dir.clone())
            .load(policy(), &mut restored)
            .unwrap();
        assert_eq!(restored.len(policy()).unwrap(), 1);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn ime_failed_erasure_remains_an_error_after_polling() {
        let dir = std::env::temp_dir().join(format!("ime-erase-error-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("epoch"), b"invalid").unwrap();
        let mut journal = AsyncJournal::new(dir.clone());
        journal.shared.0.lock().unwrap().recovery_paused = true;
        let mut store = Store::default();
        journal.erase_cold(&mut store).unwrap();
        journal.shared.0.lock().unwrap().recovery_paused = false;
        journal.shared.1.notify_all();
        assert!(journal.flush().is_err());
        assert!(journal.load(policy(), &mut store).is_err());
        assert!(journal.flush().is_err());
        drop(journal);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn ime_single_erase_is_retained_during_successful_or_failed_recovery() {
        for fail in [false, true] {
            let dir = std::env::temp_dir().join(format!("ime-erase-race-{}", uuid::Uuid::new_v4()));
            let mut seed = Journal::new(dir.clone());
            let mut store = Store::default();
            seed.load(policy(), &mut store).unwrap();
            let k = Key::new(Namespace::Learned, 1, 0, "ni", "你", None).unwrap();
            store.reject(policy(), k, 0., false).unwrap();
            seed.save(policy(), &store).unwrap();
            drop(seed);
            if fail {
                OpenOptions::new()
                    .write(true)
                    .open(dir.join("wal"))
                    .unwrap()
                    .set_len(40 * 1024 * 1024)
                    .unwrap();
            }
            let mut journal = AsyncJournal::new(dir.clone());
            journal.shared.0.lock().unwrap().recovery_paused = true;
            let mut cold = Store::default();
            journal.load(policy(), &mut cold).unwrap();
            // Exactly one delete while the existing worker is latched in recovery.
            journal.erase_cold(&mut cold).unwrap();
            let private = PrivacyPolicy {
                field: crate::ime_transaction::FieldKind::Normal,
                allow_personalization: false,
            };
            journal.load(private, &mut cold).unwrap();
            assert!(!journal.is_loaded());
            journal.shared.0.lock().unwrap().recovery_paused = false;
            journal.shared.1.notify_all();
            journal.prepare(private, &mut cold).unwrap();
            assert_eq!(cold.len(policy()).unwrap(), 0);
            assert!(!journal.is_loaded());
            journal.prepare(policy(), &mut cold).unwrap();
            assert_eq!(cold.len(policy()).unwrap(), 0);
            let new_key = Key::new(Namespace::Learned, 1, 0, "hao", "好", None).unwrap();
            cold.reject(policy(), new_key, 1., false).unwrap();
            journal.save(policy(), &cold).unwrap();
            journal.flush().unwrap();
            drop(journal);
            let mut restored = Store::default();
            Journal::new(dir.clone())
                .load(policy(), &mut restored)
                .unwrap();
            assert_eq!(restored.len(policy()).unwrap(), 1);
            assert!(restored.events.values().all(|event| event.key.word == "好"));
            fs::remove_dir_all(dir).unwrap();
        }
    }
    #[test]
    fn ime_async_writer_coalesces_without_blocking_and_flushes_latest_epoch() {
        let dir = std::env::temp_dir().join(format!("ime-async-{}", uuid::Uuid::new_v4()));
        let mut journal = AsyncJournal::new(dir.clone());
        let mut store = Store::default();
        journal.prepare(policy(), &mut store).unwrap();
        let shared = journal.shared.clone();
        let (lock, wake) = &*shared;
        lock.lock().unwrap().paused = true;
        let k = Key::new(Namespace::Learned, 1, 0, "ni", "你", None).unwrap();
        // Simulates arbitrarily stalled storage. Actor submissions never wait for the
        // writer and retain only one full latest state, not a growing operation queue.
        for day in 0..100 {
            store
                .reject(policy(), k.clone(), day as f64, false)
                .unwrap();
            journal.save(policy(), &store).unwrap();
        }
        assert_eq!(journal.shared.0.lock().unwrap().submitted, 100);
        assert!(journal.shared.0.lock().unwrap().pending.is_some());
        store.clear();
        let private = PrivacyPolicy {
            field: crate::ime_transaction::FieldKind::Password,
            allow_personalization: false,
        };
        journal.save(private, &store).unwrap(); // deletion barrier is allowed, not new learning
        {
            let mut m = journal.shared.0.lock().unwrap();
            m.paused = false;
        }
        wake.notify_one();
        journal.flush().unwrap();
        assert_eq!(journal.shared.0.lock().unwrap().durable, 101);
        drop(journal);
        let mut recovered = Store::default();
        let mut check = Journal::new(dir.clone());
        check.load(policy(), &mut recovered).unwrap();
        assert_eq!(recovered.len(policy()), Ok(0));
        assert_eq!(recovered.epoch, store.epoch);
        drop(check);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn ime_async_io_failure_is_not_a_durable_ack_and_can_retry() {
        let dir = std::env::temp_dir().join(format!("ime-async-retry-{}", uuid::Uuid::new_v4()));
        let mut j = AsyncJournal::new(dir.clone());
        let mut s = Store::default();
        j.prepare(policy(), &mut s).unwrap();
        fs::remove_file(dir.join("wal")).unwrap();
        fs::create_dir(dir.join("wal")).unwrap();
        let k = Key::new(Namespace::Learned, 1, 0, "ni", "你", None).unwrap();
        s.reject(policy(), k, 0., false).unwrap();
        j.save(policy(), &s).unwrap();
        assert!(j.flush().is_err());
        assert_eq!(j.shared.0.lock().unwrap().durable, 0);
        fs::remove_dir(dir.join("wal")).unwrap();
        j.flush().unwrap();
        drop(j);
        let mut recovered = Store::default();
        let mut check = Journal::new(dir.clone());
        check.load(policy(), &mut recovered).unwrap();
        assert_eq!(recovered.len(policy()), Ok(1));
        drop(check);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn ime_async_private_configuration_never_creates_directory() {
        let dir = std::env::temp_dir().join(format!("ime-no-io-{}", uuid::Uuid::new_v4()));
        let mut j = AsyncJournal::new(dir.clone());
        let private = PrivacyPolicy {
            field: crate::ime_transaction::FieldKind::Unknown,
            allow_personalization: true,
        };
        j.prepare(private, &mut Store::default()).unwrap();
        j.save(private, &Store::default()).unwrap();
        j.flush().unwrap();
        assert!(!j.is_loaded());
        assert!(!dir.exists());
    }
    #[test]
    fn age_anchor_survives_wal_and_offline_elapsed_decays_rejections() {
        let dir = std::env::temp_dir().join(format!("ime-age-{}", uuid::Uuid::new_v4()));
        let mut j = Journal::new(dir.clone());
        let mut s = Store::default();
        j.load(policy(), &mut s).unwrap();
        let k = Key::new(Namespace::Learned, 1, 0, "ni", "你", None).unwrap();
        let today = s.resume_at(20000.5);
        s.reject(policy(), k.clone(), today, false).unwrap();
        j.save(policy(), &s).unwrap();
        drop(j);
        let mut restored = Store::default();
        Journal::new(dir.clone())
            .load(policy(), &mut restored)
            .unwrap();
        let next = restored.resume_at(20007.5);
        assert_eq!(next, today + 7.);
        assert!(
            restored.features(policy(), &k, next).get(22).unwrap()
                < s.features(policy(), &k, today).get(22).unwrap()
        );
        fs::remove_dir_all(dir).unwrap();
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

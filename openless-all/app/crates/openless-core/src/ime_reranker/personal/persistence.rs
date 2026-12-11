//! Private-directory sidecar journal. Frames are bounded, checksummed state images; a
//! snapshot compacts every four mutations. No I/O occurs before the learning privacy gate.
//! The host must supply an app-private, non-backed-up directory and serialize owners.
use super::*;
use std::{fs::{self, File, OpenOptions}, io::{self, Write}, path::PathBuf};

const MAX_FRAME: usize = 8 * 1024 * 1024;
#[derive(Serialize, Deserialize)]
struct Image {
    epoch: u64,
    next: u64,
    events: BTreeMap<u64, Event>,
    ack: Option<(u64, u64, u64)>,
}
impl Image {
    fn of(s: &Store) -> Self {
        Self { epoch: s.epoch, next: s.next, events: s.events.clone(),
            ack: s.last_sample.map(|s| (s.session_id.0, s.editor_generation, s.context_revision)) }
    }
    fn valid(&self) -> bool {
        self.events.len() <= Store::MAX_EVENTS && self.events.iter().all(|(id, e)| {
            *id > 0 && *id <= self.next && e.day.is_finite() && e.day >= 0.
                && Key::new(e.key.namespace, e.key.schema, e.key.mode, &e.key.reading,
                    &e.key.word, e.key.context.as_deref()).is_some()
        })
    }
}
fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100000001b3))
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
        let n = u32::from_le_bytes(bytes[at..at+4].try_into().unwrap()) as usize;
        if n > MAX_FRAME || n > bytes.len() - at - 12 { break; }
        let data = &bytes[at+12..at+12+n];
        if checksum(data) != u64::from_le_bytes(bytes[at+4..at+12].try_into().unwrap()) { break; }
        let Ok(image) = serde_json::from_slice::<Image>(data) else { break; };
        if !image.valid() { break; }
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
    pub failures: u64,
}
impl Journal {
    /// Configuration only; deliberately does not stat/open/create anything.
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, loaded: false, previous: Vec::new(), writes: 0, failures: 0 }
    }
    fn atomic(&self, name: &str, data: &[u8]) -> io::Result<()> {
        let tmp = self.dir.join(format!("{name}.tmp"));
        let mut f = OpenOptions::new().create(true).truncate(true).write(true).open(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        fs::rename(tmp, self.dir.join(name))?;
        File::open(&self.dir)?.sync_all()
    }
    pub fn load(&mut self, policy: PrivacyPolicy, store: &mut Store) -> io::Result<()> {
        if !policy.permits(DataUse::Learning) || self.loaded { return Ok(()); }
        fs::create_dir_all(&self.dir)?;
        let tomb = read_bounded(&self.dir.join("epoch"), 8)?;
        let epoch = if tomb.len() == 8 { u64::from_le_bytes(tomb.try_into().unwrap()) }
            else if tomb.is_empty() { 0 } else { return Err(io::Error::other("invalid tombstone")); };
        let snap = read_bounded(&self.dir.join("snapshot"), (MAX_FRAME + 12) as u64)?;
        let wal = read_bounded(&self.dir.join("wal"), (4 * (MAX_FRAME + 12)) as u64)?;
        let (mut images, _) = frames(&snap);
        let (logs, valid) = frames(&wal);
        images.extend(logs);
        if let Some(image) = images.into_iter().filter(|i| i.epoch >= epoch).last() {
            store.events = image.events;
            store.next = image.next;
            store.epoch = image.epoch;
            store.last_sample = image.ack.map(|(s,e,c)| Scope { session_id: crate::ime_transaction::SessionId(s), editor_generation:e, context_revision:c });
            store.rebuild_index();
        } else { store.clear(); store.epoch = epoch; }
        // Drop a torn tail before any subsequent append, otherwise later valid records hide behind it.
        let f = OpenOptions::new().create(true).truncate(false).write(true).open(self.dir.join("wal"))?;
        f.set_len(valid as u64)?;
        f.sync_all()?;
        self.writes = frames(&wal[..valid]).0.len();
        self.previous = serde_json::to_vec(&Image::of(store))?;
        self.loaded = true;
        Ok(())
    }
    pub fn save(&mut self, policy: PrivacyPolicy, store: &Store) -> io::Result<()> {
        if !policy.permits(DataUse::Learning) || !self.loaded { return Ok(()); }
        let bytes = serde_json::to_vec(&Image::of(store))?;
        if bytes == self.previous { return Ok(()); }
        if bytes.len() > MAX_FRAME { return Err(io::Error::other("sidecar frame limit")); }
        // Durable deletion barrier precedes every state publication. An old snapshot can
        // never revive data after clear/forget/revocation, even if compaction is interrupted.
        self.atomic("epoch", &store.epoch.to_le_bytes())?;
        if self.writes >= 3 {
            self.atomic("snapshot", &frame(&bytes))?;
            self.atomic("wal", &[])?;
            self.writes = 0;
        } else {
            let mut f = OpenOptions::new().append(true).create(true).open(self.dir.join("wal"))?;
            f.write_all(&frame(&bytes))?;
            f.sync_all()?;
            self.writes += 1;
        }
        self.previous = bytes;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn policy() -> PrivacyPolicy { PrivacyPolicy { field: crate::ime_transaction::FieldKind::Normal, allow_personalization:true } }
    #[test]
    fn ime_journal_recovers_tail_and_tombstone_blocks_old_snapshot() {
        let dir = std::env::temp_dir().join(format!("ime-journal-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut j = Journal::new(dir.clone());
        let mut s = Store::default();
        j.load(policy(), &mut s).unwrap();
        let k = Key::new(Namespace::Learned,1,0,"ni","你",None).unwrap();
        s.reject(policy(),k.clone(),0.,false).unwrap();
        j.save(policy(), &s).unwrap();
        OpenOptions::new().append(true).open(dir.join("wal")).unwrap().write_all(b"bad tail").unwrap();
        let mut j = Journal::new(dir.clone());
        let mut restored = Store::default();
        j.load(policy(), &mut restored).unwrap();
        assert_eq!(restored.len(policy()), Ok(1));
        restored.reject(policy(),k,1.,false).unwrap();
        j.save(policy(), &restored).unwrap();
        let old = fs::read(dir.join("wal")).unwrap();
        restored.clear(); j.save(policy(), &restored).unwrap();
        fs::write(dir.join("snapshot"),old).unwrap();
        fs::write(dir.join("wal"),[]).unwrap();
        let mut clean = Store::default();
        Journal::new(dir.clone()).load(policy(), &mut clean).unwrap();
        assert_eq!(clean.len(policy()), Ok(0));
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn ime_private_fields_do_not_even_create_directory() {
        let dir = std::env::temp_dir().join(format!("ime-private-{}",std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut j = Journal::new(dir.clone());
        let mut s = Store::default();
        for field in [crate::ime_transaction::FieldKind::Password, crate::ime_transaction::FieldKind::Unknown] {
            let p = PrivacyPolicy {field,allow_personalization:true};
            j.load(p,&mut s).unwrap(); j.save(p,&s).unwrap();
        }
        assert!(!dir.exists());
    }
}

//! Executable reference for the host's one-writer transaction boundaries.
use openless_sync_client::*;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
type Key = (SyncScope, String);
type Rows = BTreeMap<Key, Versions>;

#[derive(Default)]
pub struct Memory {
    binding: Option<(String, String)>,
    generation: u64,
    pub anchor: Option<Anchor>,
    pub pending: Option<Intent>,
    frozen: Rows,
    seq: u64,
    dirty: BTreeMap<Key, u64>,
    base: Rows,
    pub working: Rows,
    stage: Rows,
    pub largest_stage: usize,
    pub total_staged: usize,
    pub race: bool,
}
impl Memory {
    fn cas(&self, g: u64) -> Result<()> {
        if g == self.generation {
            Ok(())
        } else {
            Err(Fault::Busy)
        }
    }
    fn touch(&mut self, key: Key) {
        self.generation += 1;
        self.seq += 1;
        self.dirty.insert(key, self.seq);
    }
    pub fn edit(&mut self, scope: SyncScope, id: &str, value: Option<&str>) {
        let key = (scope, id.to_owned());
        assert!(self.working.get(&key).is_none_or(|v| v.len() == 1));
        self.working
            .insert(key.clone(), Versions::from([value.map(str::to_owned)]));
        self.touch(key)
    }
    pub fn values(&self, scope: SyncScope, id: &str) -> Option<&Versions> {
        self.working.get(&(scope, id.to_owned()))
    }
}
impl LocalLedger for Memory {
    fn bind(&mut self, vault: &str, device: &str) -> Result<()> {
        let pair = (vault.to_owned(), device.to_owned());
        if self.binding.get_or_insert(pair.clone()) != &pair {
            return Err(Fault::Integrity);
        }
        Ok(())
    }
    fn generation(&self) -> Result<u64> {
        Ok(self.generation)
    }
    fn anchor(&self) -> Result<Option<Anchor>> {
        Ok(self.anchor.clone())
    }
    fn outbox_cut(&self, scopes: &Scopes) -> Result<u64> {
        Ok(self
            .dirty
            .iter()
            .filter_map(|((scope, _), n)| scopes.contains(scope).then_some(*n))
            .max()
            .unwrap_or(0))
    }
    fn scan(
        &self,
        scopes: &Scopes,
        checkpoint: bool,
        emit: &mut dyn FnMut(LocalRecord) -> Result<()>,
    ) -> Result<()> {
        for (key, v) in &self.working {
            if scopes.contains(&key.0) && (checkpoint || self.dirty.contains_key(key)) {
                emit(LocalRecord {
                    scope: key.0,
                    id: key.1.clone(),
                    versions: v.clone(),
                })?;
            }
        }
        Ok(())
    }
    fn save_intent(&mut self, g: u64, p: &Intent) -> Result<()> {
        self.cas(g)?;
        if self.pending.is_some()
            || (!p.recovery && p.expected.as_ref() != self.anchor.as_ref().map(|a| &a.tag))
        {
            return Err(Fault::Busy);
        }
        self.frozen = self
            .dirty
            .iter()
            .filter(|(k, n)| p.scopes.contains(&k.0) && **n <= p.cut)
            .map(|(k, _)| (k.clone(), self.working[k].clone()))
            .collect();
        self.pending = Some(p.clone());
        self.generation += 1;
        Ok(())
    }
    fn load_intent(&self) -> Result<Option<Intent>> {
        Ok(self.pending.clone())
    }
    fn record_upload(&mut self, g: u64, head: &[u8], path: &str) -> Result<()> {
        self.cas(g)?;
        let intent = self.pending.as_mut().ok_or(Fault::State)?;
        if intent.head != head || !intent.files.iter().any(|(p, _)| p == path) {
            return Err(Fault::Busy);
        }
        intent.uploaded.insert(path.to_owned());
        Ok(())
    }
    fn clear_intent(&mut self, g: u64) -> Result<()> {
        self.cas(g)?;
        self.pending = None;
        self.frozen.clear();
        self.generation += 1;
        Ok(())
    }
    fn begin_pull_stage(&mut self, g: u64) -> Result<()> {
        self.cas(g)?;
        self.stage.clear();
        Ok(())
    }
    fn stage_block_records(&mut self, rows: &[LocalRecord]) -> Result<()> {
        let size = rows
            .iter()
            .flat_map(|r| r.versions.iter().flatten())
            .map(String::len)
            .sum();
        self.largest_stage = self.largest_stage.max(size);
        self.total_staged += size;
        for row in rows {
            self.stage
                .insert((row.scope, row.id.clone()), row.versions.clone());
        }
        Ok(())
    }
    fn commit_staged_pull(&mut self, g: u64, anchor: &Anchor, outcome: Outcome) -> Result<()> {
        if std::mem::take(&mut self.race) {
            self.generation += 1;
        }
        self.cas(g)?;
        if outcome == Outcome::Published {
            let p = self.pending.as_ref().ok_or(Fault::State)?;
            self.base.append(&mut self.frozen);
            self.dirty
                .retain(|k, n| *n > p.cut || !p.scopes.contains(&k.0));
        }
        for (k, right) in std::mem::take(&mut self.stage) {
            let merged = self.working.get(&k).map_or_else(
                || right.clone(),
                |left| merge_versions(self.base.get(&k), left, &right),
            );
            if merged == right {
                self.dirty.remove(&k);
            } else {
                self.touch(k.clone());
            }
            self.base.insert(k.clone(), right);
            self.working.insert(k, merged);
        }
        self.anchor = Some(anchor.clone());
        self.clear_intent(self.generation)
    }
    fn conflicts(&self, scopes: &Scopes) -> Result<Vec<LocalRecord>> {
        let mut result = vec![];
        self.scan(scopes, true, &mut |r| {
            if r.versions.len() > 1 {
                result.push(r);
            }
            Ok(())
        })?;
        Ok(result)
    }
    fn resolve(
        &mut self,
        scope: SyncScope,
        id: &str,
        reviewed: &Versions,
        choice: Option<String>,
    ) -> Result<()> {
        if self.values(scope, id) != Some(reviewed)
            || reviewed.len() < 2
            || !reviewed.contains(&choice)
        {
            return Err(Fault::Busy);
        }
        let k = (scope, id.into());
        self.working.insert(k.clone(), Versions::from([choice]));
        self.touch(k);
        Ok(())
    }
}

#[derive(Default)]
pub struct Server {
    pub objects: BTreeMap<String, (String, Vec<u8>)>,
    pub calls: Vec<(&'static str, String)>,
    pub collisions: usize,
    pub stop: Option<Stop>,
    pub quota: Option<usize>,
    pub throttle_after: Option<usize>,
    version: u64,
}
pub enum Stop {
    Before,
    After,
}
#[derive(Clone, Default)]
pub struct Dav(pub Arc<Mutex<Server>>);
impl Dav {
    pub fn server(&self) -> std::sync::MutexGuard<'_, Server> {
        self.0.lock().unwrap()
    }
    pub fn calls(&self) -> Vec<(&'static str, String)> {
        std::mem::take(&mut self.server().calls)
    }
    fn put(&self, path: &str, tag: Option<&str>, bytes: &[u8]) -> Result<String> {
        let mut s = self.server();
        s.calls
            .push((if tag.is_some() { "PUT" } else { "CREATE" }, path.into()));
        if tag.is_some() && matches!(s.stop, Some(Stop::Before)) {
            s.stop = None;
            return Err(Fault::Offline);
        }
        if let Some(remaining) = &mut s.throttle_after {
            if *remaining == 0 {
                return Err(Fault::Status(429));
            }
            *remaining -= 1;
        }
        if let Some(quota) = s.quota {
            let used = s
                .objects
                .iter()
                .filter(|(p, _)| *p != path)
                .map(|(_, (_, v))| v.len())
                .sum::<usize>();
            if used + bytes.len() > quota {
                return Err(Fault::Status(507));
            }
        }
        if s.objects.get(path).map(|(t, _)| t.as_str()) != tag {
            s.collisions += 1;
            return Err(Fault::Precondition);
        }
        s.version += 1;
        let next = format!("\"{}\"", s.version);
        s.objects
            .insert(path.into(), (next.clone(), bytes.to_vec()));
        if tag.is_some() && matches!(s.stop, Some(Stop::After)) {
            s.stop = None;
            return Err(Fault::Offline);
        }
        Ok(next)
    }
}
impl Directory for Dav {
    async fn mkcol(&self) -> Result<()> {
        Ok(())
    }
    async fn propfind_depth0(&self) -> Result<()> {
        Ok(())
    }
    async fn get(&self, path: &str, known: Option<&str>) -> Result<Read> {
        let mut s = self.server();
        s.calls.push((
            if known.is_some() {
                "CONDITIONAL"
            } else {
                "GET"
            },
            path.into(),
        ));
        Ok(match s.objects.get(path) {
            None => Read::Missing,
            Some((tag, _)) if known == Some(tag) => Read::Unchanged,
            Some((tag, bytes)) => Read::Found {
                tag: tag.clone(),
                bytes: bytes.clone(),
            },
        })
    }
    async fn put_create_only(&self, path: &str, bytes: &[u8]) -> Result<String> {
        tokio::task::yield_now().await;
        self.put(path, None, bytes)
    }
    async fn put_if_match(&self, path: &str, tag: &str, bytes: &[u8]) -> Result<String> {
        tokio::task::yield_now().await;
        self.put(path, Some(tag), bytes)
    }
    async fn delete_if_match(&self, path: &str, tag: &str) -> Result<()> {
        let mut s = self.server();
        if s.objects.get(path).map(|(t, _)| t.as_str()) != Some(tag) {
            return Err(Fault::Precondition);
        }
        s.calls.push(("DELETE", path.into()));
        s.objects.remove(path);
        Ok(())
    }
}

pub type Actor = SyncEngine<Dav, Memory>;
pub fn attach(root: &RecoveryRoot, dav: &Dav, seed: u8, local: Memory) -> Result<Actor> {
    SyncEngine::attach(
        local,
        dav.clone(),
        root.address()?,
        DeviceIdentity::from_seed(&zeroize::Zeroizing::new([seed; 32]))?,
        SyncScope::ALL.into(),
    )
}
pub async fn setup() -> Result<(RecoveryRoot, Dav, Actor)> {
    let root = RecoveryRoot::generate()?;
    let dav = Dav::default();
    let mut a = attach(&root, &dav, 1, Memory::default())?;
    a.create(&root).await?;
    Ok((root, dav, a))
}
pub async fn peer(root: &RecoveryRoot, dav: &Dav, a: &mut Actor, seed: u8) -> Result<Actor> {
    let mut b = attach(root, dav, seed, Memory::default())?;
    let receipt = a
        .approve(b.pairing_request(&a.pin()?)?, b.identity())
        .await?;
    b.enroll(&receipt).await?;
    Ok(b)
}
pub fn tip(a: &Actor, seed: u8) -> Result<protocol::Tip> {
    let anchor = a.local.anchor.as_ref().unwrap();
    let who = DeviceIdentity::from_seed(&zeroize::Zeroizing::new([seed; 32]))?;
    let file = protocol::Tip::locator(&anchor.head)?;
    let epoch = protocol::Epoch::read(a.address(), &who, file, anchor.grants.clone())?;
    protocol::Tip::open(a.address(), &epoch, &anchor.head).map_err(Into::into)
}

//! A signed commit point with a bounded inline tail and an encrypted ancestry chain.
use crate::{
    json, parse, require, vault::*, Block, Builder, Epoch, Fault, LocalRecord, Pointer, Result,
    SyncScope, TARGET_BLOCK,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use zeroize::Zeroizing;

const INLINE: usize = 4096;
const WINDOW: usize = 32;
const LOCATOR: usize = 22;
const ROUTE: usize = 24 + 32 + 16;
const MAX_TIP: usize = 2 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Pin {
    pub height: u64,
    pub digest: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trail {
    end: u64,
    recent: Vec<String>,
    earlier: Option<Pointer>,
}
impl Trail {
    pub fn lookup(&self, height: u64) -> Result<Option<&str>> {
        let distance = self.end.checked_sub(height).ok_or(Fault::Rollback)?;
        require(height > 0 && distance > 0, Fault::Rollback)?;
        Ok(if distance <= self.recent.len() as u64 {
            Some(&self.recent[self.recent.len() - distance as usize])
        } else {
            None
        })
    }
    pub fn has_earlier(&self) -> bool {
        self.earlier.is_some()
    }
    pub fn earlier(&self) -> Result<&Pointer> {
        self.earlier.as_ref().ok_or(Fault::Rollback)
    }
    pub fn previous_page(&self, addr: &Address, wire: &[u8]) -> Result<Self> {
        let p = self.earlier()?;
        let earlier: Self = parse(&p.load(addr, "ancestry", "", wire)?)?;
        require(
            earlier.end < self.end
                && self.end - earlier.end <= WINDOW as u64
                && earlier.recent.len() == WINDOW
                && earlier.end > WINDOW as u64
                && earlier.has_earlier() == (earlier.end > WINDOW as u64 + 1),
            Fault::Rollback,
        )?;
        if let Some(prev) = &earlier.earlier {
            prev.validate(p.epoch)?;
        }
        Ok(earlier)
    }
}

/// Only retired data blocks qualify for garbage collection. Proofs and grants are retained.
#[derive(Clone, Serialize, Deserialize)]
pub struct Retired {
    pub path: String,
    pub digest: String,
    pub height: u64,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tip {
    pub height: u64,
    writer: String,
    pub trail: Trail,
    pub blocks: Vec<Block>,
    base_blocks: usize,
    pub tail: Vec<LocalRecord>,
    watermarks: BTreeMap<String, u64>,
    retired: Vec<Retired>,
}

impl Tip {
    pub fn needs_checkpoint(&self) -> bool {
        self.blocks.len().saturating_sub(self.base_blocks) >= 8
    }
    pub fn collectible<'a>(
        &'a self,
        addr: &'a Address,
        epoch: &'a Epoch,
    ) -> impl Iterator<Item = &'a Retired> {
        self.retired.iter().filter(move |r| {
            r.path != addr.tip
                && !epoch.is_grant_file(&r.path)
                && !self.blocks.iter().any(|b| b.pointer.path == r.path)
                && epoch
                    .member_ids()
                    .filter(|id| *id != addr.root)
                    .all(|id| self.watermarks.get(id).is_some_and(|h| *h >= r.height))
        })
    }
    pub fn forget_collected(&mut self, paths: &BTreeSet<String>) {
        self.retired.retain(|r| !paths.contains(&r.path));
    }
    /// Scan one record at a time. Checkpoints require all scopes to be fully materialized.
    pub fn advance<E: From<Fault>>(
        &mut self,
        b: &mut Builder<'_>,
        actor: &Device,
        compact: bool,
        scan: impl FnOnce(&mut dyn FnMut(LocalRecord) -> Result<(), E>) -> Result<(), E>,
    ) -> Result<(), E> {
        b.epoch.member(&actor.id)?;
        if self.height > 0 {
            if self.trail.recent.len() == WINDOW {
                if (self.height - 1).is_multiple_of(WINDOW as u64) {
                    let pointer = b.store("ancestry", "", &Zeroizing::new(json(&self.trail)?))?;
                    self.trail.earlier = Some(pointer);
                }
                self.trail.recent.remove(0);
            }
            self.trail.recent.push(b.parent.to_owned());
        }
        self.height = self.height.checked_add(1).ok_or(Fault::Limit)?;
        self.trail.end = self.height;
        self.writer = actor.id.clone();
        self.watermarks.insert(actor.id.clone(), self.height);
        if compact {
            self.retired
                .extend(self.blocks.drain(..).map(|block| Retired {
                    path: block.pointer.path,
                    digest: block.pointer.digest,
                    height: self.height,
                }));
            self.tail.clear();
        }
        let mut chunks = BTreeMap::<SyncScope, Chunk>::new();
        let mut spill = compact;
        let mut tail = std::mem::take(&mut self.tail);
        scan(&mut |r| {
            r.validate()?;
            if r.scope == SyncScope::Credentials || spill {
                return append(&mut chunks, &mut self.blocks, b, self.height, r).map_err(E::from);
            }
            tail.retain(|old| old.scope != r.scope || old.id != r.id);
            tail.push(r);
            if Zeroizing::new(json(&tail)?).len() > INLINE {
                spill = true;
                for row in tail.drain(..) {
                    append(&mut chunks, &mut self.blocks, b, self.height, row)?;
                }
            }
            Ok(())
        })?;
        for (scope, chunk) in chunks {
            self.blocks
                .push(Block::write(b, self.height, scope, &chunk.rows)?);
        }
        self.tail = tail;
        if compact {
            self.base_blocks = self.blocks.len();
        }
        Ok(())
    }
    fn previous<'a>(&'a self, addr: &'a Address) -> Result<&'a str> {
        if self.height == 1 {
            Ok(&addr.root)
        } else {
            self.trail
                .recent
                .last()
                .map(String::as_str)
                .ok_or(Fault::Format)
        }
    }
    pub fn seal(&self, addr: &Address, epoch: &Epoch, who: &Device) -> Result<Vec<u8>> {
        let parent = self.previous(addr)?;
        let route = addr.aad(
            "tip-link",
            &addr.tip,
            epoch.number,
            epoch.original_parent(),
            &epoch.file,
        )?;
        let aad = addr.aad("tip", &addr.tip, epoch.number, parent, &epoch.file)?;
        let body = Zeroizing::new(json(self)?);
        let mut record = Zeroizing::new(who.sign(&aad, &body)?);
        record.extend_from_slice(&body);
        let mut wire = epoch.file.as_bytes().to_vec();
        wire.extend(seal(&epoch.key, &route, &decode(parent)?)?);
        wire.extend(seal(&epoch.key, &aad, &record)?);
        require(wire.len() <= MAX_TIP, Fault::Limit)?;
        Ok(wire)
    }
    pub fn locator(wire: &[u8]) -> Result<&str> {
        require(
            (LOCATOR + ROUTE + SIGNATURE + 40..=MAX_TIP).contains(&wire.len()),
            Fault::Format,
        )?;
        let file = std::str::from_utf8(&wire[..LOCATOR]).map_err(|_| Fault::Format)?;
        require(decode(file)?.len() == 16, Fault::Format)?;
        Ok(file)
    }
    pub fn open(addr: &Address, epoch: &Epoch, wire: &[u8]) -> Result<Self> {
        require(Self::locator(wire)? == epoch.file, Fault::Integrity)?;
        let route = addr.aad(
            "tip-link",
            &addr.tip,
            epoch.number,
            epoch.original_parent(),
            &epoch.file,
        )?;
        let parent = encode(open(&epoch.key, &route, &wire[LOCATOR..LOCATOR + ROUTE])?.as_slice());
        let aad = addr.aad("tip", &addr.tip, epoch.number, &parent, &epoch.file)?;
        let plain = open(&epoch.key, &aad, &wire[LOCATOR + ROUTE..])?;
        let (sig, body) = plain.split_at(SIGNATURE);
        let tip: Self = parse(body)?;
        epoch.member(&tip.writer)?.verify(&aad, body, sig)?;
        require(
            Zeroizing::new(json(&tip)?).as_slice() == body
                && tip.height > 0
                && tip.previous(addr)? == parent
                && tip.trail.end == tip.height
                && tip.trail.has_earlier() == (tip.height > WINDOW as u64 + 1)
                && tip.trail.recent.len() as u64 == (tip.height - 1).min(WINDOW as u64)
                && tip.base_blocks <= tip.blocks.len()
                && tip.blocks.windows(2).all(|p| p[0].through <= p[1].through)
                && tip.watermarks.values().all(|h| *h <= tip.height)
                && Zeroizing::new(json(&tip.tail)?).len() <= INLINE,
            Fault::Integrity,
        )?;
        let mut names = BTreeSet::from([&addr.tip, &epoch.file]);
        if let Some(p) = &tip.trail.earlier {
            p.validate(epoch.number)?;
            require(names.insert(&p.path), Fault::Integrity)?;
        }
        for block in &tip.blocks {
            block.pointer.validate(epoch.number)?;
            require(
                (1..=tip.height).contains(&block.through) && names.insert(&block.pointer.path),
                Fault::Integrity,
            )?;
        }
        for r in &tip.retired {
            require(
                (1..=tip.height).contains(&r.height)
                    && decode(&r.path)?.len() == 16
                    && decode(&r.digest)?.len() == 32
                    && names.insert(&r.path),
                Fault::Integrity,
            )?;
        }
        for row in &tip.tail {
            require(row.scope != SyncScope::Credentials, Fault::Integrity)?;
            row.validate()?;
        }
        Ok(tip)
    }
}

#[derive(Default)]
struct Chunk {
    size: usize,
    rows: Vec<LocalRecord>,
}
fn append(
    chunks: &mut BTreeMap<SyncScope, Chunk>,
    blocks: &mut Vec<Block>,
    b: &mut Builder<'_>,
    height: u64,
    row: LocalRecord,
) -> Result<()> {
    let size = Zeroizing::new(json(&row)?).len() + 1;
    let chunk = chunks.entry(row.scope).or_default();
    if !chunk.rows.is_empty() && chunk.size + size > TARGET_BLOCK {
        blocks.push(Block::write(b, height, row.scope, &chunk.rows)?);
        *chunk = Chunk::default();
    }
    chunk.size += size;
    chunk.rows.push(row);
    Ok(())
}

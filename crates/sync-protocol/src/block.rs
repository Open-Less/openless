//! Immutable objects. Scope, encoding and logical length are authenticated inside the tip.
use crate::{json, parse, require, vault::*, Epoch, Fault, Result};
use flate2::{write::DeflateEncoder, Compression, Decompress, FlushDecompress, Status};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, io::Write};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

pub const MAX_BLOCK: usize = 8 * 1024 * 1024;
pub const TARGET_BLOCK: usize = 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub enum SyncScope {
    Core,
    History,
    Credentials,
}
impl SyncScope {
    pub const ALL: [Self; 3] = [Self::Core, Self::History, Self::Credentials];
}

/// One candidate per distinct value. None is an explicit deletion, never absence.
pub type Versions = BTreeSet<Option<String>>;
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalRecord {
    pub scope: SyncScope,
    pub id: String,
    pub versions: Versions,
}
impl LocalRecord {
    pub fn new(scope: SyncScope, id: impl Into<String>, value: Option<String>) -> Self {
        Self {
            scope,
            id: id.into(),
            versions: BTreeSet::from([value]),
        }
    }
    pub fn validate(&self) -> Result<()> {
        require(
            (1..=512).contains(&self.id.len())
                && (1..=128).contains(&self.versions.len())
                && self
                    .versions
                    .iter()
                    .flatten()
                    .map(String::len)
                    .sum::<usize>()
                    <= MAX_BLOCK,
            Fault::Limit,
        )
    }
}
impl Drop for LocalRecord {
    fn drop(&mut self) {
        self.id.zeroize();
        while let Some(mut v) = self.versions.pop_first() {
            v.zeroize();
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
struct DataKey(String);

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pointer {
    pub path: String,
    pub digest: String,
    pub epoch: u64,
    parent: String,
    key: DataKey,
}

pub type Files = Vec<(String, Vec<u8>)>;
pub struct Builder<'a> {
    pub addr: &'a Address,
    pub epoch: &'a Epoch,
    pub parent: &'a str,
    pub files: Files,
}
impl Builder<'_> {
    pub(crate) fn store(&mut self, role: &str, extra: &str, plain: &[u8]) -> Result<Pointer> {
        require(plain.len() <= MAX_BLOCK, Fault::Limit)?;
        let path = name()?;
        let key = seed()?;
        let epoch = self.epoch.number;
        let aad = self.addr.aad(role, &path, epoch, self.parent, extra)?;
        let bytes = seal(&key, &aad, plain)?;
        let digest = hash(&bytes);
        self.files.push((path.clone(), bytes));
        Ok(Pointer {
            path,
            digest,
            epoch,
            parent: self.parent.to_string(),
            key: DataKey(encode(key.as_ref())),
        })
    }
}
impl Pointer {
    pub(crate) fn validate(&self, epoch: u64) -> Result<()> {
        require(
            (1..=epoch).contains(&self.epoch)
                && decode(&self.path)?.len() == 16
                && decode(&self.digest)?.len() == 32
                && decode(&self.parent)?.len() == 32,
            Fault::Integrity,
        )
    }
    pub(crate) fn load(
        &self,
        addr: &Address,
        role: &str,
        extra: &str,
        bytes: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>> {
        require(
            bytes.len() <= MAX_BLOCK + 40 && hash(bytes) == self.digest,
            Fault::Integrity,
        )?;
        let key = Zeroizing::new(fixed(&Zeroizing::new(decode(&self.key.0)?))?);
        open(
            &key,
            &addr.aad(role, &self.path, self.epoch, &self.parent, extra)?,
            bytes,
        )
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Block {
    pub through: u64,
    pub scope: SyncScope,
    pub pointer: Pointer,
    pub compressed: bool,
    length: usize,
}
fn context(scope: SyncScope, through: u64, length: usize, compressed: bool) -> Result<String> {
    Ok(hash(json(&(scope, through, length, compressed))?))
}
impl Block {
    pub(crate) fn write(
        b: &mut Builder<'_>,
        through: u64,
        scope: SyncScope,
        rows: &[LocalRecord],
    ) -> Result<Self> {
        let raw = Zeroizing::new(json(rows)?);
        let length = raw.len();
        require(
            (1..=MAX_BLOCK).contains(&length)
                && !rows.is_empty()
                && rows.iter().all(|r| r.scope == scope),
            Fault::Limit,
        )?;
        let mut compressed = false;
        let mut packed = Zeroizing::new(Vec::new());
        if scope != SyncScope::Credentials {
            let mut encoder = DeflateEncoder::new(&mut *packed, Compression::fast());
            encoder.write_all(&raw).map_err(|_| Fault::Format)?;
            encoder.finish().map_err(|_| Fault::Format)?;
            compressed = packed.len() < length;
        }
        let extra = context(scope, through, length, compressed)?;
        let pointer = b.store("records", &extra, if compressed { &packed } else { &raw })?;
        Ok(Self {
            through,
            scope,
            pointer,
            compressed,
            length,
        })
    }
    pub fn open(&self, addr: &Address, wire: &[u8]) -> Result<Vec<LocalRecord>> {
        require(
            (1..=MAX_BLOCK).contains(&self.length)
                && !(self.scope == SyncScope::Credentials && self.compressed),
            Fault::Limit,
        )?;
        let extra = context(self.scope, self.through, self.length, self.compressed)?;
        let data = self.pointer.load(addr, "records", &extra, wire)?;
        let raw = if self.compressed {
            inflate(&data, self.length)?
        } else {
            data
        };
        require(raw.len() == self.length, Fault::Integrity)?;
        let rows: Vec<LocalRecord> = parse(&raw)?;
        require(
            !rows.is_empty() && rows.iter().all(|r| r.scope == self.scope),
            Fault::Integrity,
        )?;
        for row in &rows {
            row.validate()?;
        }
        Ok(rows)
    }
}

fn inflate(data: &[u8], length: usize) -> Result<Zeroizing<Vec<u8>>> {
    require(length <= MAX_BLOCK, Fault::Limit)?;
    let mut raw = Zeroizing::new(vec![0; length + 1]);
    let mut decoder = Decompress::new(false);
    let status = decoder
        .decompress(data, &mut raw, FlushDecompress::Finish)
        .map_err(|_| Fault::Format)?;
    require(
        status == Status::StreamEnd
            && decoder.total_in() == data.len() as u64
            && decoder.total_out() == length as u64,
        Fault::Integrity,
    )?;
    raw.truncate(length);
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_oversized_truncated_and_trailing_deflate() {
        let mut z = DeflateEncoder::new(Vec::new(), Compression::fast());
        z.write_all(&vec![1; MAX_BLOCK + 1]).unwrap();
        let data = z.finish().unwrap();
        assert!(inflate(&data, MAX_BLOCK).is_err());
        assert!(inflate(&data, MAX_BLOCK + 1).is_err());
        let mut z = DeflateEncoder::new(Vec::new(), Compression::fast());
        z.write_all(b"hello").unwrap();
        let mut data = z.finish().unwrap();
        assert!(inflate(&data[..data.len() - 1], 5).is_err());
        data.push(0);
        assert!(inflate(&data, 5).is_err());
    }
}

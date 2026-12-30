//! Opt-in personal knowledge delta contract. Never sync raw keystrokes or calibration.
//! Tombstones are permanent within an epoch; epoch advancement requires an externally
//! authenticated dataset reset. Transport authorization remains the E2EE service's job.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Kind {
    Frequency,
    NewWord,
    Rejection,
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub kind: Kind,
    pub text: String,
    pub device: String,
    pub clock: u64,
    pub value: u64,
    pub deleted: bool,
}
impl std::fmt::Debug for Record {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Record([REDACTED])")
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delta {
    pub epoch: u64,
    pub records: Vec<Record>,
}
#[derive(Default)]
pub struct Knowledge {
    epoch: u64,
    revoked: bool,
    records: BTreeMap<(Kind, String, String), Record>,
}
impl Knowledge {
    pub fn new(epoch: u64) -> Self {
        Self {
            epoch,
            ..Self::default()
        }
    }
    /// Revocation is sticky. Reauthorization requires a fresh authenticated instance.
    pub fn revoke(&mut self) {
        use zeroize::Zeroize;
        for record in self.records.values_mut() {
            record.text.zeroize();
            record.device.zeroize();
            record.value.zeroize();
        }
        // Map keys also contain personal text; wipe them before dropping.
        let records = std::mem::take(&mut self.records);
        for ((_, mut text, mut device), _) in records {
            text.zeroize();
            device.zeroize();
        }
        self.records.clear();
        self.revoked = true;
    }
    pub fn merge(&mut self, delta: Delta, sync_rejections: bool) -> Result<(), &'static str> {
        if self.revoked || delta.epoch != self.epoch {
            return Err("unauthorized epoch");
        }
        if delta.records.len() > 100_000
            || delta.records.iter().any(|r| {
                r.clock == 0
                    || r.text.is_empty()
                    || r.text.len() > 256
                    || r.device.is_empty()
                    || r.device.len() > 128
            })
        {
            return Err("invalid delta");
        }
        let mut keys: std::collections::BTreeSet<_> = self.records.keys().cloned().collect();
        keys.extend(
            delta
                .records
                .iter()
                .filter(|r| sync_rejections || r.kind != Kind::Rejection)
                .map(|r| (r.kind.clone(), r.text.clone(), r.device.clone())),
        );
        if keys.len() > 100_000 {
            return Err("dataset capacity");
        }
        for r in delta.records {
            if r.kind == Kind::Rejection && !sync_rejections {
                continue;
            }
            let key = (r.kind.clone(), r.text.clone(), r.device.clone());
            self.records
                .entry(key)
                .and_modify(|old| {
                    // Delete wins even over a later offline write. Equal clocks resolve
                    // by value, never arrival order. Per-device counters are G-counters.
                    old.deleted |= r.deleted;
                    old.clock = old.clock.max(r.clock);
                    old.value = old.value.max(r.value);
                })
                .or_insert(r);
        }
        Ok(())
    }
    pub fn value(&self, kind: Kind, text: &str) -> u64 {
        let rows: Vec<_> = self
            .records
            .values()
            .filter(|r| r.kind == kind && r.text == text)
            .collect();
        if rows.iter().any(|r| r.deleted) {
            return 0;
        }
        rows.iter().fold(0u64, |sum, r| sum.saturating_add(r.value))
    }
    /// Full causal delta, including deletion barriers for enabled kinds.
    /// No timestamp cursor may discard an enabled kind's tombstone.
    pub fn export(&self, sync_rejections: bool) -> Result<Delta, &'static str> {
        if self.revoked {
            return Err("revoked");
        }
        Ok(Delta {
            epoch: self.epoch,
            records: self
                .records
                .values()
                .filter(|r| sync_rejections || r.kind != Kind::Rejection)
                .cloned()
                .collect(),
        })
    }
    /// Incremental export against per-device acknowledged logical clocks.
    /// Producers must advance their device clock on every update. Tombstones
    /// are always retransmitted; wall clocks and server arrival time are unused.
    pub fn export_since(
        &self,
        acknowledged: &BTreeMap<String, u64>,
        sync_rejections: bool,
    ) -> Result<Delta, &'static str> {
        let mut delta = self.export(sync_rejections)?;
        delta
            .records
            .retain(|r| r.deleted || r.clock > acknowledged.get(&r.device).copied().unwrap_or(0));
        Ok(delta)
    }
    /// Reuse the existing random-nonce authenticated E2EE primitive. Dataset and
    /// epoch are authenticated as AAD; callers supply the authorized device key.
    pub fn export_encrypted(
        &self,
        key: [u8; 32],
        sync_rejections: bool,
    ) -> Result<Vec<u8>, &'static str> {
        self.export_encrypted_since(key, &BTreeMap::new(), sync_rejections)
    }
    pub fn export_encrypted_since(
        &self,
        key: [u8; 32],
        acknowledged: &BTreeMap<String, u64>,
        sync_rejections: bool,
    ) -> Result<Vec<u8>, &'static str> {
        use crate::cloud_sync_e2ee_protocol::crypto::{seal_local, DerivedKey};
        let bytes = zeroize::Zeroizing::new(
            serde_json::to_vec(&self.export_since(acknowledged, sync_rejections)?)
                .map_err(|_| "serialization")?,
        );
        seal_local(
            &DerivedKey::from_secret_bytes(zeroize::Zeroizing::new(key)),
            &self.aad(),
            &bytes,
        )
        .map_err(|_| "encryption")
    }
    pub fn merge_encrypted(
        &mut self,
        key: [u8; 32],
        ciphertext: &[u8],
        sync_rejections: bool,
    ) -> Result<(), &'static str> {
        use crate::cloud_sync_e2ee_protocol::crypto::{open_local, DerivedKey};
        if self.revoked
            || ciphertext.len()
                > crate::cloud_sync_e2ee_protocol::crypto::MAX_LOCAL_PLAINTEXT_BYTES + 1024
        {
            return Err("unauthorized or oversized");
        }
        let bytes = open_local(
            &DerivedKey::from_secret_bytes(zeroize::Zeroizing::new(key)),
            &self.aad(),
            ciphertext,
        )
        .map_err(|_| "authentication")?;
        self.merge(
            serde_json::from_slice(&bytes).map_err(|_| "invalid delta")?,
            sync_rejections,
        )
    }
    fn aad(&self) -> Vec<u8> {
        format!("openless/ime-knowledge/v1/{}", self.epoch).into_bytes()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn delta(device: &str, deleted: bool, clock: u64) -> Delta {
        Delta {
            epoch: 1,
            records: vec![Record {
                kind: Kind::Frequency,
                text: "自研".into(),
                device: device.into(),
                clock,
                value: clock,
                deleted,
            }],
        }
    }
    #[test]
    fn convergence_delete_and_replay() {
        let events = [
            delta("a", false, 2),
            delta("b", false, 3),
            delta("a", true, 1),
        ];
        let mut a = Knowledge::new(1);
        let mut b = Knowledge::new(1);
        for d in &events {
            a.merge(d.clone(), true).unwrap();
        }
        for d in events.iter().rev() {
            b.merge(d.clone(), true).unwrap();
            b.merge(d.clone(), true).unwrap();
        }
        assert_eq!(a.export(true), b.export(true));
        a.merge(delta("c", false, 999), true).unwrap();
        assert_eq!(a.value(Kind::Frequency, "自研"), 0);
    }
    #[test]
    fn counters_rejections_incremental_and_atomic_validation() {
        let mut a = Knowledge::new(1);
        a.merge(delta("a", false, 2), true).unwrap();
        a.merge(delta("b", false, 3), true).unwrap();
        assert_eq!(a.value(Kind::Frequency, "自研"), 5);
        let ack = BTreeMap::from([("a".into(), 99), ("b".into(), 99)]);
        assert!(a.export_since(&ack, true).unwrap().records.is_empty());
        a.merge(delta("a", true, 1), true).unwrap();
        assert_eq!(a.export_since(&ack, true).unwrap().records.len(), 1);
        let before = a.export(true).unwrap();
        let mut invalid = delta("c", false, 7);
        invalid.records.push(Record {
            text: "".into(),
            ..invalid.records[0].clone()
        });
        assert!(a.merge(invalid, true).is_err());
        assert_eq!(a.export(true).unwrap(), before);
        let mut rejected = delta("a", false, 1);
        rejected.records[0].kind = Kind::Rejection;
        a.merge(rejected.clone(), false).unwrap();
        assert_eq!(a.value(Kind::Rejection, "自研"), 0);
        a.merge(rejected, true).unwrap();
        assert_eq!(a.value(Kind::Rejection, "自研"), 1);
        assert!(a
            .export(false)
            .unwrap()
            .records
            .iter()
            .all(|r| r.kind != Kind::Rejection));
    }
    #[test]
    fn encrypted_epoch_tamper_and_revocation() {
        let mut a = Knowledge::new(1);
        a.merge(delta("a", false, 2), true).unwrap();
        let encrypted = a.export_encrypted([7; 32], true).unwrap();
        assert_ne!(encrypted, a.export_encrypted([7; 32], true).unwrap());
        assert!(!encrypted
            .windows("自研".len())
            .any(|w| w == "自研".as_bytes()));
        let mut tampered = encrypted.clone();
        *tampered.last_mut().unwrap() ^= 1;
        assert!(Knowledge::new(1)
            .merge_encrypted([7; 32], &tampered, true)
            .is_err());
        assert!(!format!("{:?}", a.export(true).unwrap()).contains("自研"));
        let mut b = Knowledge::new(1);
        b.merge_encrypted([7; 32], &encrypted, true).unwrap();
        assert_eq!(b.value(Kind::Frequency, "自研"), 2);
        assert!(Knowledge::new(2)
            .merge_encrypted([7; 32], &encrypted, true)
            .is_err());
        assert!(b.merge_encrypted([8; 32], &encrypted, true).is_err());
        b.revoke();
        assert_eq!(b.value(Kind::Frequency, "自研"), 0);
        assert!(b.merge_encrypted([7; 32], &encrypted, true).is_err());
        assert!(b.export(true).is_err());
    }
}

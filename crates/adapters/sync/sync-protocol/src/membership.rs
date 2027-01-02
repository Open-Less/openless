//! A recovery-rooted grant chain. Only an existing member can change membership.
use crate::{json, parse, require, vault::*, Fault, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zeroize::Zeroizing;

const MAX_MEMBERS: usize = 32;
const MAX_GRANTS: usize = 128;
const PAD_BUCKET: usize = 64 * 1024;
type Roster = BTreeMap<String, Public>;

/// Convey over a user-confirmed local pairing channel. Never uploaded as plaintext.
#[derive(Serialize, Deserialize)]
pub struct Request(Signed<Public>);
impl Request {
    pub fn create(who: &Device, addr: &Address, challenge: &str) -> Result<Self> {
        let proof = json(&(SUITE, "pair", addr, challenge))?;
        Ok(Self(Signed::issue(who, &proof, who.public().clone())?))
    }
    pub fn confirm(self, addr: &Address, challenge: &str, fingerprint: &str) -> Result<Public> {
        require(self.0.body.id()? == fingerprint, Fault::Integrity)?;
        self.0
            .verify(&self.0.body, &json(&(SUITE, "pair", addr, challenge))?)?;
        Ok(self.0.body)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub enum Change {
    Add(Public),
    Remove(String),
    Rotate,
}
impl Change {
    fn apply(&self, root: &str, members: &mut Roster) -> Result<()> {
        match self {
            Self::Add(pk) => {
                require(members.len() < MAX_MEMBERS, Fault::Limit)?;
                require(members.insert(pk.id()?, pk.clone()).is_none(), Fault::State)?;
            }
            Self::Remove(id) => {
                require(id != root && members.remove(id).is_some(), Fault::State)?;
            }
            Self::Rotate => {}
        }
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    actor: String,
    file: String,
    parent: String,
    prior: String,
    change: Change,
    slots: String,
    commitment: String,
}
type Certificate = Signed<Grant>;
#[derive(Clone, Serialize, Deserialize)]
struct Ledger(Public, Vec<Certificate>);

pub struct Epoch {
    pub file: String,
    pub number: u64,
    pub key: Secret,
    pub wire: Vec<u8>,
    ledger: Ledger,
    members: Roster,
}

fn directory(ledger: &Ledger, addr: &Address) -> Result<Roster> {
    require(Address::from_root(&ledger.0)? == *addr, Fault::Integrity)?;
    let mut members = Roster::from([(addr.root.clone(), ledger.0.clone())]);
    let mut prior = addr.root.clone();
    for (i, cert) in ledger.1.iter().enumerate() {
        let grant = &cert.body;
        require(grant.prior == prior, Fault::Integrity)?;
        let actor = members.get(&grant.actor).ok_or(Fault::Revoked)?;
        let aad = addr.aad(
            "certificate",
            &grant.file,
            i as u64 + 1,
            &grant.parent,
            &prior,
        )?;
        cert.verify(actor, &aad)?;
        grant.change.apply(&addr.root, &mut members)?;
        require(members.contains_key(&grant.actor), Fault::State)?;
        prior = hash(json(cert)?);
    }
    Ok(members)
}

impl Epoch {
    pub(crate) fn is_grant_file(&self, path: &str) -> bool {
        self.ledger.1.iter().any(|cert| cert.body.file == path)
    }
    /// Includes the recovery root. Skip that ID for device acknowledgements.
    pub fn member_ids(&self) -> impl Iterator<Item = &str> {
        self.members.keys().map(String::as_str)
    }
    pub(crate) fn historical_member(&self, id: &str) -> Result<&Public> {
        if self.ledger.0.id()? == id {
            return Ok(&self.ledger.0);
        }
        for cert in &self.ledger.1 {
            if let Change::Add(key) = &cert.body.change {
                if key.id()? == id {
                    return Ok(key);
                }
            }
        }
        Err(Fault::Revoked)
    }
    pub(crate) fn check_address(&self, addr: &Address) -> Result<()> {
        require(
            Address::from_root(&self.ledger.0)? == *addr,
            Fault::Integrity,
        )
    }
    pub fn member(&self, id: &str) -> Result<&Public> {
        self.members.get(id).ok_or(Fault::Revoked)
    }
    pub fn extends(&self, old: &Self) -> Result<()> {
        require(
            self.number >= old.number
                && self.ledger.1.len() >= old.ledger.1.len()
                && hash(json(&self.ledger.1[old.ledger.1.len() - 1])?)
                    == hash(json(old.ledger.1.last().ok_or(Fault::Format)?)?),
            Fault::Rollback,
        )
    }
    pub fn original_parent(&self) -> &str {
        &self.ledger.1[self.ledger.1.len() - 1].body.parent
    }
    pub fn issue(
        addr: &Address,
        previous: Option<&Self>,
        actor: &Device,
        change: Change,
        parent: &str,
    ) -> Result<Self> {
        let (mut ledger, mut members, prior) = if let Some(prev) = previous {
            prev.check_address(addr)?;
            prev.member(&actor.id)?;
            (
                prev.ledger.clone(),
                prev.members.clone(),
                hash(json(prev.ledger.1.last().ok_or(Fault::Format)?)?),
            )
        } else {
            require(
                Address::from_root(actor.public())? == *addr && parent == addr.root,
                Fault::Integrity,
            )?;
            (
                Ledger(actor.public().clone(), vec![]),
                Roster::from([(actor.id.clone(), actor.public().clone())]),
                addr.root.clone(),
            )
        };
        require(ledger.1.len() < MAX_GRANTS, Fault::Limit)?;
        change.apply(&addr.root, &mut members)?;
        require(members.contains_key(&actor.id), Fault::State)?;
        let number = ledger.1.len() as u64 + 1;
        let file = name()?;
        let key = seed()?;
        let count = members.len().max(4).next_power_of_two();
        let mut wire = vec![count as u8];
        for member in members.values() {
            wire.extend(member.wrap(addr, &file, number, parent, &key)?);
        }
        // Use genuine encapsulations for padding too, so the X25519 public
        // encoding always has the same distribution. No decoy receives a key.
        if members.len() < count {
            let decoy = Device::from_seed(&seed()?)?;
            for _ in members.len()..count {
                wire.extend(decoy.public().wrap(addr, &file, number, parent, &seed()?)?);
            }
        }
        let slots = hash(&wire);
        let aad = addr.aad("certificate", &file, number, parent, &prior)?;
        let grant = Grant {
            actor: actor.id.clone(),
            file: file.clone(),
            parent: parent.to_string(),
            prior,
            change,
            slots: slots.clone(),
            commitment: hash(key.as_ref()),
        };
        ledger.1.push(Signed::issue(actor, &aad, grant)?);
        let aad = addr.aad("directory", &file, number, parent, &slots)?;
        let mut padded = Zeroizing::new(json(&ledger)?);
        let size = padded.len().next_multiple_of(PAD_BUCKET);
        padded.resize(size, b' ');
        wire.extend(seal(&key, &aad, &padded)?);
        Ok(Self {
            file,
            number,
            key,
            wire,
            ledger,
            members,
        })
    }

    pub fn read(addr: &Address, who: &Device, file: &str, wire: Vec<u8>) -> Result<Self> {
        require(wire.len() <= 2 * 1024 * 1024, Fault::Limit)?;
        let count = usize::from(*wire.first().ok_or(Fault::Format)?);
        require(
            (4..=MAX_MEMBERS).contains(&count) && count.is_power_of_two(),
            Fault::Format,
        )?;
        let end = 1 + count * SLOT;
        require(wire.len() > end, Fault::Format)?;
        let (key, number, parent) = wire[1..end]
            .as_chunks::<SLOT>()
            .0
            .iter()
            .find_map(|slot| who.unwrap(addr, file, slot).ok())
            .ok_or(Fault::Revoked)?;
        require((1..=MAX_GRANTS as u64).contains(&number), Fault::Format)?;
        let slots = hash(&wire[..end]);
        let aad = addr.aad("directory", file, number, &parent, &slots)?;
        let ledger: Ledger = parse(&open(&key, &aad, &wire[end..])?)?;
        require(ledger.1.len() as u64 == number, Fault::Integrity)?;
        let grant = &ledger.1.last().ok_or(Fault::Format)?.body;
        require(
            grant.file == file
                && grant.parent == parent
                && grant.slots == slots
                && grant.commitment == hash(key.as_ref()),
            Fault::Integrity,
        )?;
        let members = directory(&ledger, addr)?;
        require(members.get(&who.id) == Some(who.public()), Fault::Revoked)?;
        require(
            members.len().max(4).next_power_of_two() == count,
            Fault::Integrity,
        )?;
        Ok(Self {
            file: file.to_string(),
            number,
            key,
            wire,
            ledger,
            members,
        })
    }
}

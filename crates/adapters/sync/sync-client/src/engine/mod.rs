//! Local-first sync. The conditional replacement of the tip is the only remote commit.
mod compact;
mod create;
mod enroll;
mod merge;
mod pull;
mod recover;
mod resolve;
mod revoke;
mod sync;
pub use merge::merge_versions;

use crate::{
    protocol::{vault::hash, Builder, Change, Epoch, Tip},
    *,
};
use std::sync::Arc;

struct State {
    tip: Tip,
    epoch: Arc<Epoch>,
    anchor: Anchor,
}
impl State {
    fn pin(&self) -> Pin {
        Pin {
            height: self.tip.height,
            digest: hash(&self.anchor.head),
        }
    }
    fn restore(addr: &Address, who: &DeviceIdentity, anchor: Anchor) -> Result<Self> {
        let file = Tip::locator(&anchor.head)?;
        let epoch = Arc::new(Epoch::read(addr, who, file, anchor.grants.clone())?);
        let tip = Tip::open(addr, &epoch, &anchor.head)?;
        Ok(Self { tip, epoch, anchor })
    }
}

pub struct SyncEngine<D, L> {
    pub local: L,
    pub directory: D,
    addr: Address,
    who: DeviceIdentity,
    current: Option<State>,
    scopes: Scopes,
}
impl<D: Directory, L: LocalLedger> SyncEngine<D, L> {
    /// Reopen an existing actor, or prepare a new one for create, enroll or recover.
    pub fn attach(
        mut local: L,
        directory: D,
        addr: Address,
        who: DeviceIdentity,
        scopes: Scopes,
    ) -> Result<Self> {
        require(!scopes.is_empty() && who.id != addr.root, Fault::State)?;
        local.bind(&addr.vault, &who.id)?;
        let current = local
            .anchor()?
            .map(|a| State::restore(&addr, &who, a))
            .transpose()?;
        Ok(Self {
            local,
            directory,
            addr,
            who,
            current,
            scopes,
        })
    }
    pub fn address(&self) -> &Address {
        &self.addr
    }
    pub fn identity(&self) -> &str {
        &self.who.id
    }
    pub fn pin(&self) -> Result<Pin> {
        Ok(self.state()?.pin())
    }
    pub fn epoch(&self) -> Result<u64> {
        Ok(self.state()?.epoch.number)
    }
    /// Current device fingerprints. The offline root cannot be revoked.
    pub fn member_ids(&self) -> Result<impl Iterator<Item = &str>> {
        Ok(self
            .state()?
            .epoch
            .member_ids()
            .filter(|id| *id != self.addr.root))
    }
    pub fn scopes(&self) -> &Scopes {
        &self.scopes
    }
    pub fn set_scopes(&mut self, scopes: Scopes) -> Result<()> {
        require(
            !scopes.is_empty() && self.local.load_intent()?.is_none_or(|p| p.scopes == scopes),
            Fault::Busy,
        )?;
        self.scopes = scopes;
        Ok(())
    }
    fn state(&self) -> Result<&State> {
        self.current.as_ref().ok_or(Fault::State)
    }
    fn fresh(&self) -> Result<()> {
        require(
            self.current.is_none() && self.local.load_intent()?.is_none(),
            Fault::State,
        )
    }
}

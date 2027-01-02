//! Inject one vault-bound directory and a transactional local ledger per sync actor.
pub use openless_sync_protocol as protocol;
pub use protocol::{
    Address, ApprovalReceipt, DeviceIdentity, LocalRecord, Pin, RecoveryRoot, Request, SyncScope,
    Versions,
};
pub mod auth;
pub mod engine;
pub mod ports;
pub mod webdav;
pub use auth::{AuthBroker, OfficialAuthBrokerClient};
pub use engine::*;
pub use ports::*;
pub use webdav::HttpWebDavDirectory;

pub type Result<T> = std::result::Result<T, Fault>;

#[derive(Debug, thiserror::Error)]
pub enum Fault {
    #[error("authentication or integrity check failed")]
    Integrity,
    #[error("device has no current grant")]
    Revoked,
    #[error("remote history does not extend the trusted checkpoint")]
    Rollback,
    #[error("remote vault or referenced object is missing")]
    Missing,
    #[error("operation requires a different local state")]
    State,
    #[error("local write raced with a pending decision")]
    Busy,
    #[error("remote precondition failed")]
    Precondition,
    #[error("strong validators unavailable")]
    Weak,
    #[error("invalid or unsupported representation")]
    Format,
    #[error("limit exceeded")]
    Limit,
    #[error("local protected storage unavailable")]
    Storage,
    #[error("transport unavailable")]
    Offline,
    #[error("HTTP {0}")]
    Status(u16),
}
impl From<protocol::Fault> for Fault {
    fn from(error: protocol::Fault) -> Self {
        use protocol::Fault as Wire;
        match error {
            Wire::Integrity => Self::Integrity,
            Wire::Revoked => Self::Revoked,
            Wire::Rollback => Self::Rollback,
            Wire::State => Self::State,
            Wire::Format => Self::Format,
            Wire::Limit => Self::Limit,
        }
    }
}

fn require(ok: bool, error: Fault) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(error)
    }
}

//! OpenLess Epsilon+ authenticated wire format. No network or persistent storage.
mod block;
pub mod identity;
pub mod membership;
mod tip;
pub mod vault;
pub use block::*;
pub use identity::{ApprovalReceipt, DeviceIdentity, RecoveryRoot};
pub use membership::{Change, Epoch, Request};
use serde::{de::DeserializeOwned, Serialize};
pub use tip::*;
pub use vault::Address;

pub type Result<T, E = Fault> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Fault {
    #[error("authentication or integrity check failed")]
    Integrity,
    #[error("device has no current grant")]
    Revoked,
    #[error("remote history does not extend the trusted checkpoint")]
    Rollback,
    #[error("operation requires a different local state")]
    State,
    #[error("invalid or unsupported representation")]
    Format,
    #[error("limit exceeded")]
    Limit,
}
fn json<T: Serialize + ?Sized>(v: &T) -> Result<Vec<u8>> {
    serde_json::to_vec(v).map_err(|_| Fault::Format)
}

fn parse<T: DeserializeOwned>(v: &[u8]) -> Result<T> {
    serde_json::from_slice(v).map_err(|_| Fault::Format)
}

fn require(condition: bool, error: Fault) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(error)
    }
}

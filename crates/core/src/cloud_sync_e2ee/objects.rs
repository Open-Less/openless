//! The replication service only sees opaque, versioned objects.
use futures_util::future::BoxFuture;

use super::ExternalSyncConfig;

pub(super) type OpenTarget = fn(&ExternalSyncConfig) -> Result<Box<dyn Objects>, StoreError>;

#[derive(Debug, Copy, Eq, PartialEq, Clone)]
pub(super) enum StoreError {
    Cancelled,
    Invalid,
    Unauthorized,
    Conflict,
    Unavailable,
    TooLarge,
    Unsafe,
    OutcomeUnknown,
}

pub(super) enum Read {
    Missing,
    Unchanged,
    Found { version: String, bytes: Vec<u8> },
}

pub(super) trait Objects: Send + Sync {
    fn identity(&self) -> &str;
    fn read<'a>(&'a self, known: Option<&'a str>) -> BoxFuture<'a, Result<Read, StoreError>>;
    /// Report OutcomeUnknown whenever a request could have committed. All other
    /// errors guarantee this dispatch was refused or never left the client.
    /// Check the permit at dispatch, after any asynchronous preflight.
    fn write<'a>(
        &'a self,
        expected: Option<&'a str>,
        body: &'a [u8],
        permit: &'a (dyn Fn() -> bool + Sync),
    ) -> BoxFuture<'a, Result<(), StoreError>>;
}

//! The replication service only sees opaque, versioned objects.
use futures_util::future::BoxFuture;

use super::ExternalSyncConfig;

pub(super) type OpenTarget = fn(&ExternalSyncConfig) -> Result<Box<dyn Objects>, StoreError>;

#[derive(Debug, Copy, Eq, PartialEq, Clone)]
pub(super) enum StoreError {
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
    fn write<'a>(
        &'a self,
        expected: Option<&'a str>,
        body: &'a [u8],
    ) -> BoxFuture<'a, Result<(), StoreError>>;
}

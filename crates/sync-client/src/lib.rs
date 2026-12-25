//! V2 document snapshots, incremental envelopes and authenticated transport.
#![forbid(unsafe_code)]

pub mod crypto;
mod delta;
pub mod transport;
pub mod types;

pub use openless_sync_protocol::{Error, Result};

#[cfg(test)]
mod service_tests;

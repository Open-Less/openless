//! Async provider ports. Cloud and local operations run on the host's Tokio
//! runtime. Dropping a returned stream drops the pending operation with it.
mod local;
mod media;
mod stream;
pub use local::*;
mod cloud;
pub use cloud::{Cloud, WebSearch};

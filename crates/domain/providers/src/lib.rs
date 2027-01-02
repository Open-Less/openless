//! Pure provider policy. Routes borrow their frozen configuration and advance
//! only after a failure while the caller still holds the same revision.
mod catalog;
mod configuration;
pub use configuration::*;
mod response;
mod routing;
pub use catalog::*;
pub use response::*;
pub use routing::*;

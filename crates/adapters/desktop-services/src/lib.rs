//! Host capabilities with no dependency on a window toolkit or concrete application.
#![forbid(unsafe_code)]
mod actions;
mod diagnostics;
mod updates;
pub use actions::Actions;
pub use diagnostics::Diagnostics;
pub use updates::Updates;
mod remote;
pub use remote::Remote;

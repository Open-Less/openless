//! Desktop lifecycle rules shared by application commands and host adapters.
//! Each operation receives its storage or platform capabilities explicitly.

mod cli;
mod defaults;
mod disclosure;
mod guide;
mod settings;
mod startup;
mod updates;

pub use cli::*;
pub use disclosure::*;
pub use guide::*;
pub use settings::*;
pub use startup::*;
pub use updates::*;

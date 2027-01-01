//! Application composition. Host entrypoints supply concrete implementations at startup.
pub mod ports;

pub use openless_facade as facade;
pub use openless_facade::CoreFacade;
pub use ports::CorePorts;

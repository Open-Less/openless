// Process teardown and the wire format can be exercised on Intel Macs too.
mod process;
mod protocol;

#[cfg(target_arch = "aarch64")]
mod install;
#[cfg(target_arch = "aarch64")]
mod package_cache;
#[cfg(target_arch = "aarch64")]
mod runtime;

#[cfg(target_arch = "aarch64")]
pub use install::{install, installed};
#[cfg(target_arch = "aarch64")]
pub use runtime::Runtime;

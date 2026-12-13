// zed-async-tar still requests xattr 0.2, which references libc::ENOATTR on Linux.
pub use xattr_current::{get, set};

//! Device-local material handles have no serialization or file access API.
//! A handle is useful only within the dictation session that owns it.
use openless_values::{MonotonicTick, SessionId};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct MaterialId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialKind {
    Text,
    Image,
    File,
    Directory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialNotice {
    TooLarge,
    CaptureFailed,
}

pub enum CopyContent {
    Text(String),
    Local {
        kind: MaterialKind,
        handle: MaterialId,
        bytes: u64,
    },
    TooLarge,
    Unavailable,
}

pub struct UserCopy {
    pub session: SessionId,
    pub revision: u64,
    pub at: MonotonicTick,
    pub content: CopyContent,
}

#[derive(Clone, PartialEq, Eq)]
pub enum DeliveryPart {
    Text(String),
    Material(MaterialId),
}

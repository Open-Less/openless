use crate::context::ReadPermissions;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[cfg(feature = "attachments")]
mod store;
#[cfg(feature = "attachments")]
pub(crate) use store::AccessStore;

const APPS: &str = "ask-app-context.json";
const READ: &str = "ask-read-context.json";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Access {
    pub apps: bool,
    pub read: ReadPermissions,
}

#[derive(Clone, Copy)]
pub enum Change {
    Apps(bool),
    Browser(bool),
    PageSelection(bool),
    VoiceHistory(bool),
    Read(ReadPermissions),
}

impl Access {
    pub fn load(folder: &Path) -> Self {
        Self {
            apps: read(folder.join(APPS)),
            read: read(folder.join(READ)),
        }
        .normalized()
    }

    fn normalized(mut self) -> Self {
        self.read.browser_selection &= self.apps && self.read.browser_tab;
        self
    }
}

fn read<T: serde::de::DeserializeOwned + Default>(path: PathBuf) -> T {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

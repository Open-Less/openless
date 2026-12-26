//! Mutation and revocation belong to the native Ask runtime.
use super::{read, Access, Change, ReadPermissions, APPS, READ};
use crate::context::DesktopContext;
use openless_core::{ask_context::ContextAuthorization, BackendError, BackendErrorCode};
use parking_lot::Mutex;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

impl Access {
    fn changed(mut self, change: Change) -> Self {
        match change {
            Change::Apps(allowed) => self.apps = allowed,
            Change::Browser(allowed) => self.read.browser_tab = allowed,
            Change::PageSelection(allowed) => self.read.browser_selection = allowed,
            Change::VoiceHistory(allowed) => self.read.voice_history = allowed,
            Change::Read(next) => self.read = next,
        }
        self.normalized()
    }

    pub(crate) fn revoked_by(self, next: Self) -> bool {
        self.intersect(next) != self
    }

    fn intersect(self, other: Self) -> Self {
        Self {
            apps: self.apps && other.apps,
            read: ReadPermissions {
                browser_tab: self.read.browser_tab && other.read.browser_tab,
                browser_selection: self.read.browser_selection && other.read.browser_selection,
                voice_history: self.read.voice_history && other.read.voice_history,
            },
        }
    }

    fn apply(self, context: &DesktopContext) {
        context.set_authorization(ContextAuthorization {
            app_metadata: self.apps,
            usage: false,
        });
        context.set_read_permissions(self.read);
    }
}

pub(crate) struct AccessStore {
    folder: PathBuf,
    writes: Mutex<()>,
}

impl AccessStore {
    pub(crate) fn load(folder: &Path, context: &DesktopContext) -> Self {
        Access::load(folder).apply(context);
        Self {
            folder: folder.to_owned(),
            writes: Mutex::new(()),
        }
    }

    pub(crate) fn update(
        &self,
        context: &DesktopContext,
        change: Change,
        revoke: impl FnOnce(),
    ) -> Result<bool, BackendError> {
        let _gate = self.writes.lock();
        let before = context.access();
        let next = before.changed(change);
        let retained = before.intersect(next);
        let revoked = retained != before;
        if revoked {
            retained.apply(context);
            revoke();
        }
        let saved_apps: bool = read(self.folder.join(APPS));
        let saved: ReadPermissions = read(self.folder.join(READ));
        if before.read != next.read || saved != next.read {
            save(&self.folder.join(READ), &next.read)?;
        }
        if before.apps != next.apps || saved_apps != next.apps {
            save(&self.folder.join(APPS), &next.apps)?;
        }
        next.apply(context);
        Ok(revoked)
    }
}

fn save(path: &Path, value: &impl serde::Serialize) -> Result<(), BackendError> {
    let write = || -> anyhow::Result<()> {
        let parent = path
            .parent()
            .ok_or_else(|| anyhow::anyhow!("No settings directory"))?;
        fs::create_dir_all(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        file.write_all(&serde_json::to_vec(value)?)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    };
    write().map_err(|_| BackendError::new(BackendErrorCode::Persistence, "askContextSaveFailed"))
}

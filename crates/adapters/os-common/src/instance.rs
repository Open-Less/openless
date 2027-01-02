use super::Events;
use openless_lifecycle_contract::*;
use openless_values::{BoxFuture, BoxStream};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

// Append only. A secondary may be newer than the running primary.
const INTENTS: [CliIntent; 8] = [
    CliIntent::ShowMain,
    CliIntent::OpenSettings,
    CliIntent::StartDictation,
    CliIntent::StopDictation,
    CliIntent::CancelDictation,
    CliIntent::Quit,
    CliIntent::ToggleDictation,
    CliIntent::ToggleQa,
];
const OFFLINE: PlatformError = PlatformError::InstanceUnreachable;

/// Use only the application's private per-user data root. The ownership lock
/// survives for the primary's lifetime, even between subscriptions.
pub struct Instance {
    root: PathBuf,
    primary: Arc<Mutex<Option<File>>>,
}
impl Instance {
    pub fn under(data: &Path) -> Self {
        Self {
            root: data.join("instance"),
            primary: Default::default(),
        }
    }
    fn file(root: &Path, name: &str) -> Result<File, PlatformError> {
        let path = root.join(name);
        if path.symlink_metadata().is_ok_and(|meta| !meta.is_file()) {
            return Err(OFFLINE);
        }
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(|_| OFFLINE)
    }
    fn claim(&self, intent: CliIntent) -> Result<InstanceRole, PlatformError> {
        let mut guard = self.primary.lock().map_err(|_| OFFLINE)?;
        if guard.is_some() {
            return Ok(InstanceRole::Primary);
        }
        std::fs::create_dir_all(&self.root).map_err(|_| OFFLINE)?;
        if self.root.is_symlink() {
            return Err(OFFLINE);
        }
        let mut queue = Self::file(&self.root, "inbox")?;
        queue.lock().map_err(|_| OFFLINE)?;
        let owner = Self::file(&self.root, "owner")?;
        match owner.try_lock() {
            Ok(()) => {
                queue.set_len(0).map_err(|_| OFFLINE)?;
                *guard = Some(owner);
                Ok(InstanceRole::Primary)
            }
            Err(std::fs::TryLockError::WouldBlock) => {
                use std::io::{Seek, SeekFrom};
                if queue.seek(SeekFrom::End(0)).map_err(|_| OFFLINE)? >= 256 {
                    return Err(OFFLINE);
                }
                let index = INTENTS.iter().position(|i| *i == intent).ok_or(OFFLINE)?;
                queue.write_all(&[index as u8]).map_err(|_| OFFLINE)?;
                Ok(InstanceRole::Forwarded)
            }
            Err(_) => Err(OFFLINE),
        }
    }
    fn next(root: &Path) -> Result<Option<CliIntent>, PlatformError> {
        let mut queue = Self::file(root, "inbox")?;
        queue.lock().map_err(|_| OFFLINE)?;
        let mut pending = Vec::new();
        (&mut queue)
            .take(257)
            .read_to_end(&mut pending)
            .map_err(|_| OFFLINE)?;
        if pending.is_empty() {
            return Ok(None);
        }
        if pending.len() > 256 || pending.iter().any(|entry| *entry as usize >= INTENTS.len()) {
            queue.set_len(0).map_err(|_| OFFLINE)?;
            return Err(OFFLINE);
        }
        use std::io::Seek;
        queue.rewind().map_err(|_| OFFLINE)?;
        queue.write_all(&pending[1..]).map_err(|_| OFFLINE)?;
        queue
            .set_len(pending.len() as u64 - 1)
            .map_err(|_| OFFLINE)?;
        Ok(Some(INTENTS[pending[0] as usize]))
    }
}
impl InstanceControl for Instance {
    fn claim_or_forward(
        &self,
        intent: CliIntent,
    ) -> BoxFuture<'_, Result<InstanceRole, PlatformError>> {
        Box::pin(async move { self.claim(intent) })
    }
    fn forwarded(&self) -> BoxStream<'static, Result<CliIntent, PlatformError>> {
        let state = (self.root.clone(), Arc::downgrade(&self.primary));
        let stream = futures::stream::unfold(state, |state| async move {
            loop {
                let entry = {
                    let owner = state.1.upgrade()?;
                    let lock = owner.lock().ok()?;
                    lock.as_ref()?;
                    Self::next(&state.0)
                };
                match entry {
                    Ok(Some(value)) => return Some((Ok(value), state)),
                    Err(err) => return Some((Err(err), state)),
                    _ => futures_timer::Delay::new(Duration::from_millis(100)).await,
                }
            }
        });
        Box::pin(Events(Box::pin(stream)))
    }
}

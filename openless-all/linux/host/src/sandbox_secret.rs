use crate::commit_epoch::{CommitEpoch, Ticket};
use openless_core::{BackendError, BackendErrorCode, SecretValue};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex, OnceLock,
};
use std::time::Duration;
#[derive(Default)]
struct State {
    vault: Option<(Ticket, Arc<oo7::file::Keyring>)>,
    opening: Option<u64>,
    locking: usize,
}
struct Sandbox {
    state: Mutex<State>,
    gate: Arc<CommitEpoch>,
}
impl Sandbox {
    fn new() -> Self {
        Self {
            state: Mutex::new(State::default()),
            gate: CommitEpoch::new(),
        }
    }
    fn ready(&self) -> bool {
        self.state
            .lock()
            .unwrap()
            .vault
            .as_ref()
            .is_some_and(|(ticket, _)| ticket.current())
    }
    fn snapshot(&self) -> Result<(Ticket, Arc<oo7::file::Keyring>), BackendError> {
        self.state
            .lock()
            .unwrap()
            .vault
            .clone()
            .filter(|(ticket, _)| ticket.current())
            .ok_or_else(denied)
    }
    fn publish(
        &self,
        ticket: &Ticket,
        vault: oo7::file::Keyring,
        cancelled: &AtomicBool,
    ) -> Result<(), BackendError> {
        self.gate
            .commit(ticket, || {
                let _publication = crate::linux_access::UNLOCK_PUBLICATION.lock().unwrap();
                if cancelled.load(Ordering::Acquire) {
                    return Err(denied());
                }
                self.state.lock().unwrap().vault = Some((ticket.clone(), Arc::new(vault)));
                Ok(())
            })
            .map_err(|_| denied())?
    }
    fn begin_lock(&self) {
        let mut state = self.state.lock().unwrap();
        state.locking += 1;
        self.gate.invalidate();
    }
    fn finish_lock(&self) {
        self.gate.serialized(|| {
            let mut state = self.state.lock().unwrap();
            state.vault = None;
            state.locking -= 1;
        });
    }
    fn lock(&self) {
        self.begin_lock();
        self.finish_lock();
    }
    fn finish_read<T>(
        &self,
        ticket: &Ticket,
        value: Result<T, BackendError>,
    ) -> Result<T, BackendError> {
        self.gate.commit(ticket, || value).map_err(|_| denied())?
    }
    fn mutate<T>(
        &self,
        ticket: &Ticket,
        write: impl FnOnce() -> Result<T, BackendError>,
    ) -> Result<T, BackendError> {
        let started = std::cell::Cell::new(false);
        self.gate.commit(ticket, || {
            started.set(true);
            let result = write();
            if result.is_err() {
                self.gate.invalidate();
                self.state.lock().unwrap().vault = None;
            }
            result
        }).map_err(|_| if started.get() {
            BackendError::new(BackendErrorCode::OutcomeUnknown,
                "Credential mutation drained or failed; unlock to reload disk state instead of replaying it")
        } else { denied() })?
    }
}
fn sandbox() -> &'static Sandbox {
    static STORE: OnceLock<Sandbox> = OnceLock::new();
    STORE.get_or_init(Sandbox::new)
}
pub(crate) fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| tokio::runtime::Runtime::new().expect("sandbox credential runtime"))
}
pub fn sandboxed() -> bool {
    std::path::Path::new("/.flatpak-info").is_file()
}
pub fn ready() -> bool {
    sandbox().ready()
}
pub fn lock() {
    sandbox().lock();
    crate::linux_access::invalidate_status();
}
pub struct LockDrain {
    pending: bool,
}
impl LockDrain {
    pub fn finish(mut self) {
        self.finish_inner();
    }
    fn finish_inner(&mut self) {
        if self.pending {
            self.pending = false;
            sandbox().finish_lock();
            crate::linux_access::invalidate_status();
        }
    }
}
impl Drop for LockDrain {
    fn drop(&mut self) {
        self.finish_inner();
    }
}
pub fn begin_lock() -> LockDrain {
    sandbox().begin_lock();
    LockDrain { pending: true }
}
fn denied() -> BackendError {
    BackendError::new(BackendErrorCode::Persistence,"Sandbox credential operation was locked or revoked; no secret result was returned. Unlock explicitly and retry").retryable(true)
}
fn storage_error() -> BackendError {
    BackendError::new(BackendErrorCode::Persistence,"Encrypted sandbox credential storage failed; existing credentials were not replaced with an empty vault").retryable(true)
}
struct Opening<'a> {
    store: &'a Sandbox,
    id: u64,
}
impl Drop for Opening<'_> {
    fn drop(&mut self) {
        let mut state = self.store.state.lock().unwrap();
        if state.opening == Some(self.id) {
            state.opening = None;
        }
    }
}
pub fn unlock(timeout: Duration, cancelled: &AtomicBool) -> Result<(), BackendError> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let store = sandbox();
    let ticket = store.gate.ticket();
    let id = NEXT.fetch_add(1, Ordering::AcqRel);
    {
        let mut state = store.state.lock().unwrap();
        if state.locking != 0 {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "Sandbox credential lock barrier is draining",
            ));
        }
        if state
            .vault
            .as_ref()
            .is_some_and(|(ticket, _)| ticket.current())
        {
            return Ok(());
        }
        if state.opening.is_some() {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "Secret Portal authorization is already pending",
            ));
        }
        state.opening = Some(id);
    }
    let _opening = Opening { store, id };
    let result=runtime().block_on(async{
        tokio::select!{
            biased;
            _=ticket.cancelled()=>Err(denied()),
            _=request_cancelled(cancelled)=>Err(denied()),
            value=tokio::time::timeout(timeout,oo7::file::Keyring::load_default())=>match value{Ok(Ok(vault))=>Ok(vault),_=>Err(denied())},
        }
    })?;
    store.publish(&ticket, result, cancelled)
}
async fn request_cancelled(cancelled: &AtomicBool) {
    while !cancelled.load(Ordering::Acquire) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
pub(crate) fn read(service: &str, account: &str) -> Result<Option<SecretValue>, BackendError> {
    let store = sandbox();
    let (ticket, vault) = store.snapshot()?;
    let value=runtime().block_on(async{
        tokio::select!{
            biased;
            _=ticket.cancelled()=>Err(denied()),
            result=async{
                let items=vault.search_items(&vec![("service",service),("username",account)]).await.map_err(|_|storage_error())?;
                if items.len()>1{return Err(storage_error());}
                items.into_iter().next().map(|item|String::from_utf8(item.secret().as_bytes().to_vec()).map(SecretValue::new).map_err(|_|storage_error())).transpose()
            }=>result,
        }
    });
    store.finish_read(&ticket, value)
}
pub(crate) fn write(service: &str, account: &str, value: &SecretValue) -> Result<(), BackendError> {
    let store = sandbox();
    let (ticket, vault) = store.snapshot()?;
    store.mutate(&ticket, || {
        runtime().block_on(async {
            vault
                .create_item(
                    "OpenLess credential",
                    &vec![("service", service), ("username", account)],
                    oo7::Secret::text(value.expose_secret()),
                    true,
                )
                .await
                .map(|_| ())
                .map_err(|_| storage_error())
        })
    })
}
pub(crate) fn remove(service: &str, account: &str) -> Result<(), BackendError> {
    let store = sandbox();
    let (ticket, vault) = store.snapshot()?;
    store.mutate(&ticket, || {
        runtime().block_on(async {
            vault
                .delete(&vec![("service", service), ("username", account)])
                .await
                .map_err(|_| storage_error())
        })
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    #[test]
    fn status_and_locked_reads_do_not_request_a_portal_secret() {
        assert!(!ready());
        assert!(read("fixture", "account").is_err());
        assert!(write("fixture", "account", &SecretValue::new("not-written")).is_err());
    }
    #[test]
    fn paused_read_and_unlock_publication_cannot_survive_lock() {
        let store = Sandbox::new();
        let read = store.gate.ticket();
        let unlock = read.clone();
        store.lock();
        assert!(!store.ready());
        assert!(store
            .finish_read(&read, Ok(SecretValue::new("must-not-return")))
            .is_err());
        assert!(store
            .gate
            .commit(&unlock, || panic!(
                "late unlock must not republish the vault"
            ))
            .is_err());
    }
    #[test]
    fn lock_drains_a_paused_physical_write_and_rejects_queued_writes() {
        let store = Arc::new(Sandbox::new());
        let ticket = store.gate.ticket();
        let queued = ticket.clone();
        let cancelled = ticket.clone();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("committed-before-lock-return");
        let (entered, ready) = mpsc::channel();
        let (release, paused) = mpsc::channel();
        let (done, locked) = mpsc::channel();
        let writer_store = store.clone();
        let writer = std::thread::spawn(move || {
            writer_store.mutate(&ticket, || {
                entered.send(()).unwrap();
                paused.recv().unwrap();
                std::fs::write(path, b"encrypted-fixture").unwrap();
                Ok(())
            })
        });
        ready.recv_timeout(Duration::from_secs(1)).unwrap();
        let locker = store.clone();
        let thread = std::thread::spawn(move || {
            locker.lock();
            done.send(()).unwrap();
        });
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            tokio::time::timeout(Duration::from_secs(1), cancelled.cancelled())
                .await
                .unwrap();
        });
        assert!(locked.recv_timeout(Duration::from_millis(30)).is_err());
        release.send(()).unwrap();
        assert_eq!(
            writer.join().unwrap().unwrap_err().code,
            BackendErrorCode::OutcomeUnknown
        );
        locked.recv_timeout(Duration::from_secs(1)).unwrap();
        thread.join().unwrap();
        assert!(directory
            .path()
            .join("committed-before-lock-return")
            .is_file());
        assert!(store
            .mutate::<()>(&queued, || panic!("queued old write must not run"))
            .is_err());
    }
    #[test]
    fn repeated_status_and_reads_share_the_cached_vault_without_reopening_portal() {
        let store = Sandbox::new();
        for _ in 0..1000 {
            assert!(!store.ready());
            assert!(store.snapshot().is_err());
        }
        let directory = tempfile::tempdir().unwrap();
        let vault = Arc::new(
            runtime()
                .block_on(oo7::file::Keyring::load(
                    &directory.path().join("cache.keyring"),
                    oo7::Secret::blob([42u8; 64]),
                ))
                .unwrap(),
        );
        let ticket = store.gate.ticket();
        store.state.lock().unwrap().vault = Some((ticket, vault.clone()));
        for _ in 0..1000 {
            assert!(store.ready());
            assert!(Arc::ptr_eq(&store.snapshot().unwrap().1, &vault));
        }
        store.lock();
        for _ in 0..1000 {
            assert!(!store.ready());
            assert!(store.snapshot().is_err());
        }
    }
    #[test]
    fn failed_delete_and_replace_are_not_committed_by_later_writes() {
        for delete in [true, false] {
            let directory = tempfile::tempdir().unwrap();
            let live = directory.path().join("live");
            let saved = directory.path().join("saved");
            std::fs::create_dir(&live).unwrap();
            let path = live.join("vault.keyring");
            let key = oo7::Secret::blob([42u8; 64]);
            let attrs = vec![("service", "test"), ("username", "A")];
            let store = Sandbox::new();
            let vault = runtime()
                .block_on(oo7::file::Keyring::load(&path, key.clone()))
                .unwrap();
            runtime()
                .block_on(vault.create_item("A", &attrs, oo7::Secret::text("original"), true))
                .unwrap();
            store
                .publish(&store.gate.ticket(), vault, &AtomicBool::new(false))
                .unwrap();
            let (ticket, vault) = store.snapshot().unwrap();
            let queued = ticket.clone();
            std::fs::rename(&live, &saved).unwrap();
            std::fs::write(&live, b"fault injection").unwrap();
            assert!(store
                .mutate(&ticket, || runtime().block_on(async {
                    if delete {
                        vault.delete(&attrs).await.map_err(|_| storage_error())
                    } else {
                        vault
                            .create_item("A", &attrs, oo7::Secret::text("failed replacement"), true)
                            .await
                            .map(|_| ())
                            .map_err(|_| storage_error())
                    }
                }))
                .is_err());
            assert!(!store.ready());
            assert!(store.snapshot().is_err());
            assert!(store
                .mutate::<()>(&queued, || panic!("stale cache must not write"))
                .is_err());
            std::fs::remove_file(&live).unwrap();
            std::fs::rename(&saved, &live).unwrap();
            let reloaded = runtime()
                .block_on(oo7::file::Keyring::load(&path, key.clone()))
                .unwrap();
            store
                .publish(&store.gate.ticket(), reloaded, &AtomicBool::new(false))
                .unwrap();
            let (ticket, vault) = store.snapshot().unwrap();
            store
                .mutate(&ticket, || {
                    runtime()
                        .block_on(vault.create_item(
                            "B",
                            &vec![("service", "test"), ("username", "B")],
                            oo7::Secret::text("unrelated"),
                            true,
                        ))
                        .map(|_| ())
                        .map_err(|_| storage_error())
                })
                .unwrap();
            let reopened = runtime()
                .block_on(oo7::file::Keyring::load(&path, key))
                .unwrap();
            let items = runtime().block_on(reopened.search_items(&attrs)).unwrap();
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].secret().as_bytes(), b"original");
        }
    }
    #[test]
    fn dropping_async_unlock_rejects_late_portal_success() {
        let store = Arc::new(Sandbox::new());
        let directory = tempfile::tempdir().unwrap();
        let vault = runtime()
            .block_on(oo7::file::Keyring::load(
                &directory.path().join("vault"),
                oo7::Secret::blob([42u8; 64]),
            ))
            .unwrap();
        let (entered, pending) = mpsc::channel();
        let (release, late) = mpsc::channel();
        let (finished, done) = mpsc::channel();
        let worker_store = store.clone();
        runtime().block_on(async {
            let mut request = Box::pin(async move {
                let cancel = crate::linux_access::UnlockCancel(Arc::new(AtomicBool::new(false)));
                let flag = cancel.0.clone();
                tokio::task::spawn_blocking(move || {
                    let ticket = worker_store.gate.ticket();
                    entered.send(()).unwrap();
                    late.recv().unwrap();
                    let result = worker_store.publish(&ticket, vault, &flag);
                    finished.send(result.is_err()).unwrap();
                })
                .await
                .unwrap();
            });
            assert!(futures_util::poll!(&mut request).is_pending());
            pending.recv_timeout(Duration::from_secs(2)).unwrap();
            drop(request);
            release.send(()).unwrap();
            assert!(done.recv_timeout(Duration::from_secs(2)).unwrap());
        });
        assert!(!store.ready());
        assert!(store.snapshot().is_err());
    }
    #[test]
    fn oo7_file_backend_round_trips_without_plaintext_storage() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("vault.keyring");
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let key = oo7::Secret::blob([42u8; 64]);
            let vault = oo7::file::Keyring::load(&path, key.clone()).await.unwrap();
            vault
                .create_item(
                    "OpenLess",
                    &vec![("service", "test"), ("username", "key")],
                    oo7::Secret::text("private-value-123"),
                    true,
                )
                .await
                .unwrap();
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o077,
                0
            );
            let disk = std::fs::read(&path).unwrap();
            assert!(!disk
                .windows(b"private-value-123".len())
                .any(|bytes| bytes == b"private-value-123"));
            let reopened = oo7::file::Keyring::load(&path, key).await.unwrap();
            assert_eq!(
                reopened
                    .search_items(&vec![("service", "test"), ("username", "key")])
                    .await
                    .unwrap()[0]
                    .secret()
                    .as_bytes(),
                b"private-value-123"
            );
            assert!(
                oo7::file::Keyring::load(&path, oo7::Secret::blob([7u8; 64]))
                    .await
                    .is_err()
            );
            assert_eq!(std::fs::read(&path).unwrap(), disk);
        });
    }
}

//! Revocation invalidates work immediately; a separate serial barrier orders
//! irreversible commits and drains them before a synchronous forget/lock returns.
use openless_core::coding_agent::CancellationToken;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex,
};
pub(crate) struct CommitEpoch {
    epoch: AtomicU64,
    cancellation: Mutex<CancellationToken>,
    serial: Mutex<()>,
}
#[derive(Clone)]
pub(crate) struct Ticket {
    epoch: u64,
    owner: Arc<CommitEpoch>,
    cancellation: CancellationToken,
}
impl CommitEpoch {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            epoch: AtomicU64::new(0),
            cancellation: Mutex::new(CancellationToken::default()),
            serial: Mutex::new(()),
        })
    }
    pub(crate) fn ticket(self: &Arc<Self>) -> Ticket {
        let token = self.cancellation.lock().unwrap();
        Ticket {
            epoch: self.epoch.load(Ordering::Acquire),
            owner: self.clone(),
            cancellation: token.clone(),
        }
    }
    pub(crate) fn invalidate(&self) {
        let mut token = self.cancellation.lock().unwrap();
        self.epoch.fetch_add(1, Ordering::AcqRel);
        token.cancel();
        *token = CancellationToken::default();
    }
    /// Does not invalidate again: useful when invalidation must precede queuing
    /// slow cleanup, while new publications are forbidden by a protocol state.
    pub(crate) fn serialized<T>(&self, work: impl FnOnce() -> T) -> T {
        let _guard = self.serial.lock().unwrap();
        work()
    }
    pub(crate) fn commit<T>(&self, ticket: &Ticket, work: impl FnOnce() -> T) -> Result<T, ()> {
        self.serialized(|| {
            if !ticket.current() {
                return Err(());
            }
            let result = work();
            if !ticket.current() {
                drop(result);
                return Err(());
            }
            Ok(result)
        })
    }
}
impl Ticket {
    pub(crate) fn current(&self) -> bool {
        self.owner.epoch.load(Ordering::Acquire) == self.epoch && !self.cancellation.is_cancelled()
    }
    pub(crate) async fn cancelled(&self) {
        self.cancellation.cancelled().await;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};
    #[test]
    fn invalidation_is_immediate_but_drain_orders_irreversible_writes() {
        let gate = CommitEpoch::new();
        let ticket = gate.ticket();
        let (entered, ready) = mpsc::channel();
        let (resume, paused) = mpsc::channel();
        let writer_gate = gate.clone();
        let writer = std::thread::spawn(move || {
            writer_gate.commit(&ticket, || {
                entered.send(()).unwrap();
                paused.recv().unwrap();
                "secret"
            })
        });
        ready.recv_timeout(Duration::from_secs(1)).unwrap();
        gate.invalidate();
        let (done, drained) = mpsc::channel();
        let cleanup_gate = gate.clone();
        let cleanup =
            std::thread::spawn(move || cleanup_gate.serialized(|| done.send(()).unwrap()));
        assert!(drained.recv_timeout(Duration::from_millis(30)).is_err());
        resume.send(()).unwrap();
        assert!(writer.join().unwrap().is_err());
        drained.recv_timeout(Duration::from_secs(1)).unwrap();
        cleanup.join().unwrap();
        assert!(gate.commit(&gate.ticket(), || 7).is_ok());
    }
    #[test]
    fn late_read_results_and_precommit_jobs_are_rejected() {
        let gate = CommitEpoch::new();
        let ticket = gate.ticket();
        gate.invalidate();
        assert!(gate
            .commit(&ticket, || panic!("old job must not run"))
            .is_err());
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(1), ticket.cancelled())
                .await
                .unwrap();
        });
    }
}

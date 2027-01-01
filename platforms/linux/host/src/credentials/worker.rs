//! Own each blocking transport on one thread. The deadline covers admission and
//! all I/O. A timed out writer cannot be overtaken, even if the caller is gone.
use openless_core::{BackendError, BackendErrorCode};
use std::sync::{
    atomic::{AtomicU8, Ordering},
    mpsc, Arc, Mutex,
};
use std::time::Instant;

type Job<S> = Box<dyn FnOnce(&mut S) + Send>;

pub(crate) struct Worker<S> {
    name: &'static str,
    sender: Mutex<Option<mpsc::SyncSender<Job<S>>>>,
}

pub(crate) fn unavailable() -> BackendError {
    BackendError::new(
        BackendErrorCode::Persistence,
        "The credential service is unavailable or timed out. Saved credentials were not changed.",
    )
    .retryable(true)
}

const PENDING: u8 = 0;
const EXPIRED: u8 = 1;
const WRITING: u8 = 2;

pub(crate) struct Request {
    deadline: Instant,
    phase: AtomicU8,
}

impl Request {
    /// Call immediately before the irreversible operation, after any preflight.
    pub(crate) fn write<T>(
        &self,
        work: impl FnOnce() -> Result<T, BackendError>,
    ) -> Result<T, BackendError> {
        if Instant::now() >= self.deadline
            || self
                .phase
                .compare_exchange(PENDING, WRITING, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            return Err(unavailable());
        }
        work()
    }

    fn expire(&self) -> BackendError {
        if self.phase.swap(EXPIRED, Ordering::AcqRel) == WRITING {
            BackendError::new(
                BackendErrorCode::OutcomeUnknown,
                "The vault stopped responding during a write. Verify the saved credential before retrying.",
            )
        } else {
            unavailable()
        }
    }
}

impl<S: Default + 'static> Worker<S> {
    pub(crate) const fn new(name: &'static str) -> Self {
        Self {
            name,
            sender: Mutex::new(None),
        }
    }

    fn submit(&self, mut job: Job<S>) -> Result<(), BackendError> {
        let mut worker = self.sender.lock().map_err(|_| unavailable())?;
        if let Some(sender) = worker.as_ref() {
            match sender.try_send(job) {
                Ok(()) => return Ok(()),
                Err(mpsc::TrySendError::Full(_)) => return Err(unavailable()),
                Err(mpsc::TrySendError::Disconnected(pending)) => job = pending,
            }
        }
        // Enough for two full 16-key channel snapshots plus concurrent status probes.
        let (sender, receiver) = mpsc::sync_channel::<Job<S>>(64);
        std::thread::Builder::new()
            .name(self.name.into())
            .spawn(move || {
                let mut state = S::default();
                for request in receiver {
                    request(&mut state);
                }
            })
            .map_err(|_| unavailable())?;
        sender.try_send(job).map_err(|_| unavailable())?;
        *worker = Some(sender);
        Ok(())
    }

    pub(crate) fn run<T: Send + 'static>(
        &self,
        deadline: Instant,
        operation: impl FnOnce(&mut S, &Request) -> Result<T, BackendError> + Send + 'static,
    ) -> Result<T, BackendError> {
        if Instant::now() >= deadline {
            return Err(unavailable());
        }
        let request = Arc::new(Request {
            deadline,
            phase: AtomicU8::new(PENDING),
        });
        let pending = request.clone();
        let (reply, receive) = mpsc::sync_channel(1);
        self.submit(Box::new(move |state| {
            if Instant::now() < deadline {
                let _ = reply.send(operation(state, &pending));
            }
        }))?;
        receive
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| request.expire())?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn blocked_writer_orders_new_writes_and_expired_requests_never_touch_the_vault() {
        let worker = Arc::new(Worker::<Vec<u8>>::new("test-vault-order"));
        let first = worker.clone();
        let (entered, ready) = mpsc::channel();
        let (resume, paused) = mpsc::channel();
        let old = std::thread::spawn(move || {
            first.run(
                Instant::now() + Duration::from_millis(300),
                move |saved, request| {
                    request.write(|| {
                        entered.send(()).unwrap();
                        paused.recv_timeout(Duration::from_secs(5)).unwrap();
                        saved.push(1);
                        Ok(())
                    })
                },
            )
        });
        ready.recv_timeout(Duration::from_secs(2)).unwrap();
        let error = old.join().unwrap().unwrap_err();
        assert_eq!(error.code, BackendErrorCode::OutcomeUnknown);
        assert!(!error.retryable);

        let error = worker
            .run(
                Instant::now() + Duration::from_millis(30),
                |saved, request| {
                    request.write(|| {
                        saved.push(2);
                        Ok(())
                    })
                },
            )
            .unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Persistence);
        assert!(error.retryable);
        assert_ne!(error.message, crate::linux_access::VAULT_LOCKED_MESSAGE);

        resume.send(()).unwrap();
        let sequence = worker
            .run(Instant::now() + Duration::from_secs(2), |saved, request| {
                request.write(|| {
                    saved.push(3);
                    Ok(saved.clone())
                })
            })
            .unwrap();
        assert_eq!(sequence, [1, 3]);
    }

    #[test]
    fn preflight_is_cancellable_and_queue_saturation_is_bounded() {
        let worker = Arc::new(Worker::<()>::new("test-vault-full"));
        let busy = worker.clone();
        let (entered, ready) = mpsc::channel();
        let (resume, paused) = mpsc::channel();
        let (result, verify) = mpsc::channel();
        let read = std::thread::spawn(move || {
            busy.run(
                Instant::now() + Duration::from_millis(250),
                move |_, request| {
                    entered.send(()).unwrap();
                    paused.recv_timeout(Duration::from_secs(5)).unwrap();
                    let outcome =
                        request.write::<()>(|| panic!("expired preflight must not write"));
                    result.send(outcome.is_err()).unwrap();
                    outcome
                },
            )
        });
        ready.recv_timeout(Duration::from_secs(2)).unwrap();
        for _ in 0..64 {
            worker.submit(Box::new(|_| ())).unwrap();
        }
        let error = worker
            .run::<()>(
                Instant::now() + Duration::from_secs(5),
                |_, _| unreachable!(),
            )
            .unwrap_err();
        assert!(error.retryable);
        let error = read.join().unwrap().unwrap_err();
        assert_eq!(error.code, BackendErrorCode::Persistence);
        assert!(error.retryable);
        resume.send(()).unwrap();
        assert!(verify.recv_timeout(Duration::from_secs(2)).unwrap());
    }
}

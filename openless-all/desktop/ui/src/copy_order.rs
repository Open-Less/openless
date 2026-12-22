use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

pub(super) struct CopyOrder {
    latest: AtomicU64,
    writer: Mutex<()>,
}

impl CopyOrder {
    pub(super) const fn new() -> Self {
        Self {
            latest: AtomicU64::new(0),
            writer: Mutex::new(()),
        }
    }

    pub(super) fn issue(&self) -> u64 {
        self.latest.fetch_add(1, Ordering::SeqCst).wrapping_add(1)
    }

    pub(super) fn current(&self, ticket: u64) -> bool {
        self.latest.load(Ordering::SeqCst) == ticket
    }

    pub(super) fn write(&self, ticket: u64, write: impl FnOnce() -> bool) -> bool {
        let _guard = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        self.current(ticket) && write()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reordered_workers_never_overwrite_latest_click() {
        let queue = CopyOrder::new();
        let old = queue.issue();
        let new = queue.issue();
        assert!(queue.write(new, || true));
        assert!(!queue.write(old, || panic!("stale write")));
    }

    #[test]
    fn in_flight_write_is_serialized_and_its_feedback_expires() {
        let queue = CopyOrder::new();
        let old = queue.issue();
        let mut new = 0;
        assert!(queue.write(old, || {
            new = queue.issue();
            assert!(queue.writer.try_lock().is_err());
            true
        }));
        assert!(!queue.current(old));
        assert!(queue.write(new, || true));
    }

    #[test]
    fn failed_write_is_not_success_and_can_be_retried() {
        let queue = CopyOrder::new();
        let ticket = queue.issue();
        assert!(!queue.write(ticket, || false));
        assert!(queue.current(ticket));
        assert!(queue.write(queue.issue(), || true));
    }
}

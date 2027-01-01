//! Submission order survives concurrent recognition, cancellation and early failure.

use std::collections::BTreeMap;
use std::future::{poll_fn, Future};
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};

/// A segment claims its position before releasing capture. Only delivery
/// (context refresh, polish, insertion and history commit) waits for its turn.
#[derive(Default, Clone)]
pub struct DeliveryOrder(Arc<Mutex<Queue>>);

#[derive(Default)]
struct Queue {
    next: u64,
    pending: BTreeMap<u64, Option<Waker>>,
}

/// Held by the submission, including after the pre-polish hook returns.
#[must_use = "keep the lease through the last delivery side effect"]
pub struct DeliveryLease {
    order: DeliveryOrder,
    position: u64,
}

impl DeliveryOrder {
    /// The future resolves to false if its submission retired before delivery.
    pub fn claim(&self) -> (impl Future<Output = bool> + Send + 'static, DeliveryLease) {
        let position = {
            let mut queue = self.0.lock().expect("delivery order lock poisoned");
            let position = queue.next;
            queue.next = position.checked_add(1).expect("delivery position overflow");
            queue.pending.insert(position, None);
            position
        };
        let order = self.clone();
        let ready = poll_fn(move |cx| {
            let mut queue = order.0.lock().expect("delivery order lock poisoned");
            if queue
                .pending
                .first_key_value()
                .is_some_and(|(&head, _)| head == position)
            {
                return Poll::Ready(true);
            }
            let Some(waiting) = queue.pending.get_mut(&position) else {
                return Poll::Ready(false);
            };
            if let Some(waker) = waiting {
                waker.clone_from(cx.waker());
            } else {
                *waiting = Some(cx.waker().clone());
            }
            Poll::Pending
        });
        (
            ready,
            DeliveryLease {
                order: self.clone(),
                position,
            },
        )
    }
}

impl Drop for DeliveryLease {
    fn drop(&mut self) {
        let (retired, next) = {
            let mut queue = self.order.0.lock().expect("delivery order lock poisoned");
            let head = queue.pending.first_key_value().map(|(&key, _)| key);
            let retired = queue.pending.remove(&self.position).flatten();
            let next = if head == Some(self.position) {
                queue
                    .pending
                    .first_entry()
                    .and_then(|mut entry| entry.get_mut().take())
            } else {
                None
            };
            (retired, next)
        };
        // A waker may re-enter the queue synchronously.
        for task in [retired, next].into_iter().flatten() {
            task.wake();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::pin::pin;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Context, Wake};

    #[derive(Default)]
    struct Counter(AtomicUsize);

    impl Wake for Counter {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn middle_cancellation_wakes_only_that_waiter_and_the_next_live_head_advances_once() {
        let order = DeliveryOrder::default();
        let (a, first) = order.claim();
        let (b, middle) = order.claim();
        let (c, last) = order.claim();
        let (mut a, mut b, mut c) = (pin!(a), pin!(b), pin!(c));
        let counter = Arc::<Counter>::default();
        let waker = Waker::from(Arc::clone(&counter));
        let mut cx = Context::from_waker(&waker);
        assert!(c.as_mut().poll(&mut cx).is_pending());
        assert!(b.as_mut().poll(&mut cx).is_pending());
        assert_eq!(a.as_mut().poll(&mut cx), Poll::Ready(true));
        drop(middle);
        assert_eq!(counter.0.load(Ordering::Relaxed), 1);
        assert_eq!(b.as_mut().poll(&mut cx), Poll::Ready(false));
        assert!(c.as_mut().poll(&mut cx).is_pending());
        drop(first);
        assert_eq!(counter.0.load(Ordering::Relaxed), 2);
        assert_eq!(c.as_mut().poll(&mut cx), Poll::Ready(true));
        drop(last);
        assert!(order.0.lock().unwrap().pending.is_empty());
    }

    #[test]
    fn a_dropped_recognizer_does_not_strand_unpolled_successors() {
        let order = DeliveryOrder::default();
        let failed = order.claim();
        let (ready, _lease) = order.claim();
        drop(failed);
        let mut cx = Context::from_waker(Waker::noop());
        assert_eq!(pin!(ready).poll(&mut cx), Poll::Ready(true));
    }
}

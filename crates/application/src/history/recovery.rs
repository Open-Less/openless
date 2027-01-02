//! Archive failure is independent of delivery. Never replay an uncertain write.
//! Recovery bodies are process-local, short-lived and excluded from projections.
use super::*;
use std::time::Duration;
use zeroize::Zeroizing;

const LIFETIME_NS: u64 = 600_000_000_000;
const CAPACITY: usize = 4;
const MAX_BYTES: usize = 2 * 1024 * 1024;

struct Text {
    original: Zeroizing<String>,
    output: Zeroizing<String>,
}
struct Notice {
    published: OperationId,
    session: SessionId,
    expires: MonotonicTick,
    reason: OperationError,
    body: Option<Text>,
}
#[derive(Default)]
pub(crate) struct Recovery(std::sync::Mutex<VecDeque<Notice>>);

impl Recovery {
    fn prune(&self, now: MonotonicTick) -> std::sync::MutexGuard<'_, VecDeque<Notice>> {
        let mut queue = self.0.lock().unwrap();
        queue.retain(|item| item.expires > now);
        queue
    }
    // Operation ids share a monotonic sequence with publication. A clear
    // cannot dismiss results reported while its store work was pending.
    pub(super) fn dismiss_before(&self, clear: OperationId) {
        self.0.lock().unwrap().retain(|n| n.published.0 > clear.0);
    }
    pub(crate) fn clear(&self) {
        self.0.lock().unwrap().clear();
    }
}

impl Core {
    pub(crate) fn unsaved(&self) -> Vec<UnsavedDictation> {
        let now = self.ports.lifecycle.clock.monotonic();
        self.history
            .recovery
            .prune(now)
            .iter()
            .map(|n| UnsavedDictation {
                session: n.session,
                remaining: Duration::from_nanos(n.expires.0 - now.0),
                reason: n.reason,
                has_original: n
                    .body
                    .as_ref()
                    .is_some_and(|b| !b.original.trim().is_empty() && b.original != b.output),
                can_copy: n.body.is_some(),
            })
            .collect()
    }
    pub(crate) async fn copy_unsaved(
        &self,
        job: &Job,
        session: SessionId,
        original: bool,
    ) -> ResultOf {
        let text = {
            let queue = self
                .history
                .recovery
                .prune(self.ports.lifecycle.clock.monotonic());
            let body = queue
                .iter()
                .find(|r| r.session == session)
                .and_then(|r| r.body.as_ref())
                .ok_or(Store(HistoryError::NotFound))?;
            let text = if original {
                &body.original
            } else {
                &body.output
            };
            if text.trim().is_empty() {
                return Err(InvalidInput);
            }
            job.commit()?;
            text.to_string()
        };
        self.ports
            .dictation
            .clipboard
            .copy(text)
            .await
            .map_err(OperationError::Document)
    }

    pub(crate) async fn record_delivery(
        self: &Arc<Self>,
        session: SessionId,
        entry: Entry,
        text: String,
        delivery: ResultOf,
    ) -> ResultOf {
        let id = entry.row.id;
        let body = (delivery.is_err()
            && text.len().saturating_add(entry.row.original_text.len()) <= MAX_BYTES
            && (!text.trim().is_empty() || !entry.row.original_text.trim().is_empty()))
        .then(|| Text {
            original: Zeroizing::new(entry.row.original_text.clone()),
            output: Zeroizing::new(text.clone()),
        });
        if let Err(reason) = self.record(entry, text).await {
            // Recording cleanup may have failed after the text was durably saved.
            let archived = self
                .ports
                .storage
                .history
                .read(id)
                .await
                .is_ok_and(|row| row.is_some());
            if !archived && !*self.shutdown.borrow() {
                let clock = self.ports.lifecycle.clock.clone();
                let now = clock.monotonic();
                let expires = MonotonicTick(now.0.saturating_add(LIFETIME_NS));
                {
                    let mut queue = self.history.recovery.prune(now);
                    if queue.len() == CAPACITY {
                        queue.pop_front();
                    }
                    queue.push_back(Notice {
                        published: self.id(),
                        session,
                        expires,
                        reason,
                        body,
                    });
                }
                self.changed(Feature::History);
                let weak = Arc::downgrade(self);
                self.background(async move {
                    clock.sleep_until(expires).await;
                    if let Some(core) = weak.upgrade() {
                        drop(core.history.recovery.prune(clock.monotonic()));
                        core.changed(Feature::History);
                    }
                });
            }
            return delivery.and(Err(reason));
        }
        delivery
    }
}

//! At most one pre-upload connection retry, disabled after any response.
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::time::Instant;

const BACKOFF: Duration = Duration::from_millis(150);
const CANCEL_POLL: Duration = Duration::from_millis(20);

async fn wait_with_cancellation<T>(
    cancelled: &AtomicBool,
    deadline: Instant,
    future: impl Future<Output = T>,
) -> anyhow::Result<T> {
    tokio::pin!(future);
    loop {
        anyhow::ensure!(!cancelled.load(Ordering::Acquire), "ASR cancelled");
        anyhow::ensure!(Instant::now() < deadline, "ASR request budget exhausted");
        tokio::select! {
            biased;
            _ = tokio::time::sleep_until(deadline) => anyhow::bail!("ASR request budget exhausted"),
            _ = tokio::time::sleep(CANCEL_POLL) => {},
            output = &mut future => {
                anyhow::ensure!(!cancelled.load(Ordering::Acquire), "ASR cancelled");
                return Ok(output);
            }
        }
    }
}

pub(super) struct Budget<'a> {
    cancelled: &'a AtomicBool,
    deadline: Instant,
    used: bool,
}

impl<'a> Budget<'a> {
    pub(super) fn new(cancelled: &'a AtomicBool, total: Duration) -> Self {
        Self {
            cancelled,
            deadline: Instant::now() + total,
            used: false,
        }
    }

    fn remaining(&self) -> anyhow::Result<Duration> {
        anyhow::ensure!(!self.cancelled.load(Ordering::Acquire), "ASR cancelled");
        let left = self.deadline.saturating_duration_since(Instant::now());
        anyhow::ensure!(!left.is_zero(), "ASR request budget exhausted");
        Ok(left)
    }

    async fn allow_retry(
        &mut self,
        connect: bool,
        timeout: bool,
        redirect: bool,
    ) -> anyhow::Result<bool> {
        if self.used || !connect || timeout || redirect || self.remaining()? <= BACKOFF {
            return Ok(false);
        }
        self.used = true;
        wait_with_cancellation(self.cancelled, self.deadline, tokio::time::sleep(BACKOFF)).await?;
        self.remaining()?;
        Ok(true)
    }

    fn received_response(&mut self) {
        // A previous chunk may already have produced billable content.
        // No later connection failure may reopen the retry budget.
        self.used = true;
    }

    /// Requires a no-redirect client: a connect failure on a redirect could follow
    /// an accepted POST. None means rebuild only this chunk, not earlier chunks.
    pub(super) async fn send(
        &mut self,
        request: reqwest::RequestBuilder,
    ) -> anyhow::Result<Option<reqwest::Response>> {
        let request = request.timeout(self.remaining()?);
        match wait_with_cancellation(self.cancelled, self.deadline, request.send()).await? {
            Ok(response) => {
                self.received_response();
                Ok(Some(response))
            }
            Err(error) => {
                if self
                    .allow_retry(error.is_connect(), error.is_timeout(), error.is_redirect())
                    .await?
                {
                    Ok(None)
                } else {
                    Err(error.into())
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_one_pre_upload_connect_failure_across_chunks() {
        let cancelled = AtomicBool::new(false);
        let mut budget = Budget::new(&cancelled, Duration::from_secs(10));
        for (connect, timeout, redirect) in [
            (false, false, false),
            (true, true, false),
            (true, false, true),
        ] {
            assert!(!budget
                .allow_retry(connect, timeout, redirect)
                .await
                .unwrap());
        }
        assert!(budget.allow_retry(true, false, false).await.unwrap());
        assert!(!budget.allow_retry(true, false, false).await.unwrap());
    }

    #[tokio::test]
    async fn response_closes_retry_budget() {
        let cancelled = AtomicBool::new(false);
        let mut budget = Budget::new(&cancelled, Duration::from_secs(10));
        budget.received_response();
        assert!(!budget.allow_retry(true, false, false).await.unwrap());
    }

    #[tokio::test]
    async fn cancellation_interrupts_pending_work() {
        let cancelled = AtomicBool::new(false);
        let (result, ()) = tokio::join!(biased;
            wait_with_cancellation(
                &cancelled,
                Instant::now() + Duration::from_secs(10),
                std::future::pending::<()>(),
            ),
            async { cancelled.store(true, Ordering::Release) }
        );
        assert!(result.unwrap_err().to_string().contains("cancelled"));
    }

    #[tokio::test]
    async fn expired_deadline_prevents_polling_request() {
        let cancelled = AtomicBool::new(false);
        let result = wait_with_cancellation(&cancelled, Instant::now(), async {
            panic!("expired requests must not be polled");
        })
        .await;
        assert!(result.unwrap_err().to_string().contains("budget exhausted"));
    }

    #[tokio::test]
    async fn exhausted_budget_or_cancel_during_backoff_prevents_resend() {
        let cancelled = AtomicBool::new(false);
        let mut exhausted = Budget::new(&cancelled, Duration::ZERO);
        assert!(exhausted.allow_retry(true, false, false).await.is_err());
        let mut budget = Budget::new(&cancelled, Duration::from_secs(10));
        let (result, ()) = tokio::join!(biased;
            budget.allow_retry(true,false,false),
            async { cancelled.store(true, Ordering::Release) }
        );
        assert!(result.is_err());
        assert!(budget.used);
    }
}

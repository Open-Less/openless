//! One connection retry per transcription, shared across chunks and hint fallback.
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::time::Instant;

const BACKOFF: Duration = Duration::from_millis(150);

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
        tokio::time::sleep(BACKOFF).await;
        self.remaining()?;
        Ok(true)
    }

    /// Requires a no-redirect client: a connect failure on a redirect could follow
    /// an accepted POST. None means rebuild only this chunk, not earlier chunks.
    pub(super) async fn send(
        &mut self,
        request: reqwest::RequestBuilder,
    ) -> anyhow::Result<Option<reqwest::Response>> {
        match request.timeout(self.remaining()?).send().await {
            Ok(response) => Ok(Some(response)),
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

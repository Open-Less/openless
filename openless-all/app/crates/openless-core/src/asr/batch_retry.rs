//! Bounded pre-upload retries shared by batch transcription clients.
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::time::Instant;

const BACKOFFS: [Duration; 3] = [Duration::ZERO, Duration::from_millis(200), Duration::from_millis(500)];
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
                anyhow::ensure!(Instant::now() < deadline, "ASR request budget exhausted");
                return Ok(output);
            }
        }
    }
}

pub(super) struct Budget<'a> {
    cancelled: &'a AtomicBool,
    deadline: Instant,
    retries: u8,
    used: u8,
}

impl<'a> Budget<'a> {
    #[cfg(test)]
    fn new(cancelled: &'a AtomicBool, total: Duration) -> Self {
        Self::with_retry_count(cancelled, total, 3)
    }

    pub(super) fn with_retry_count(cancelled: &'a AtomicBool, total: Duration, retries: u8) -> Self {
        Self { cancelled, deadline: Instant::now() + total, retries: retries.min(5), used: 0 }
    }

    fn remaining(&self) -> anyhow::Result<Duration> {
        anyhow::ensure!(!self.cancelled.load(Ordering::Acquire), "ASR cancelled");
        let left = self.deadline.saturating_duration_since(Instant::now());
        anyhow::ensure!(!left.is_zero(), "ASR request budget exhausted");
        Ok(left)
    }

    async fn allow_retry(&mut self, connect: bool, timeout: bool, redirect: bool) -> anyhow::Result<bool> {
        if self.used >= self.retries || !connect || timeout || redirect { return Ok(false); }
        self.remaining()?;
        let delay = BACKOFFS.get(self.used as usize).copied().unwrap_or(BACKOFFS[2]);
        self.used += 1;
        if !delay.is_zero() { wait_with_cancellation(self.cancelled, self.deadline, tokio::time::sleep(delay)).await?; }
        self.remaining()?;
        Ok(true)
    }

    fn received_response(&mut self) { self.retries = self.used; }

    // Receiving headers ends retry eligibility, not cancellation or the original deadline.
    pub(super) async fn read_body<T>(&self, read: impl Future<Output = T>) -> anyhow::Result<T> {
        wait_with_cancellation(self.cancelled, self.deadline, read).await
    }

    pub(super) async fn send(&mut self, request: reqwest::RequestBuilder) -> anyhow::Result<Option<reqwest::Response>> {
        let request = request.timeout(self.remaining()?);
        match wait_with_cancellation(self.cancelled, self.deadline, request.send()).await? {
            Ok(response) => { self.received_response(); Ok(Some(response)) }
            Err(error) => if self.allow_retry(error.is_connect(), error.is_timeout(), error.is_redirect()).await? { Ok(None) } else { Err(error.into()) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn stalled_body_after_headers_honors_cancel_without_retry() {
        let cancelled = AtomicBool::new(false);
        let mut budget = Budget::new(&cancelled, Duration::from_secs(10));
        budget.received_response();
        let body = async {
            cancelled.store(true, Ordering::Release);
            std::future::pending::<()>().await
        };
        let result = tokio::time::timeout(Duration::from_secs(1), budget.read_body(body)).await.unwrap();
        assert_eq!(result.unwrap_err().to_string(), "ASR cancelled");
        assert!(!budget.allow_retry(true, false, false).await.unwrap());
    }

    #[tokio::test]
    async fn body_cannot_restart_an_expired_request_budget() {
        let cancelled = AtomicBool::new(false);
        let mut budget = Budget::new(&cancelled, Duration::ZERO);
        budget.received_response();
        let result = budget.read_body(std::future::ready(())).await;
        assert_eq!(result.unwrap_err().to_string(), "ASR request budget exhausted");
    }

    #[tokio::test]
    async fn only_one_pre_upload_connect_failure_across_chunks() {
        let cancelled = AtomicBool::new(false);
        let mut budget = Budget::with_retry_count(&cancelled, Duration::from_secs(10), 1);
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
        // The first retry is immediate. Cancel during the second retry's delay.
        assert!(budget.allow_retry(true, false, false).await.unwrap());
        let (result, ()) = tokio::join!(biased;
            budget.allow_retry(true,false,false),
            async { cancelled.store(true, Ordering::Release) }
        );
        assert!(result.unwrap_err().to_string().contains("cancelled"));
        assert_eq!(budget.used, 2);
        assert!(budget.allow_retry(true, false, false).await.is_err());
        assert_eq!(budget.used, 2);
    }

    #[tokio::test]
    async fn retry_count_zero_disables_retries() {
        let cancelled = AtomicBool::new(false);
        let mut budget =
            Budget::with_retry_count(&cancelled, Duration::from_secs(10), 0);
        assert!(!budget.allow_retry(true, false, false).await.unwrap());
        assert_eq!(budget.used, 0);
    }

    #[tokio::test]
    async fn retry_count_three_allows_three_and_illegal_values_clamp_to_five() {
        let cancelled = AtomicBool::new(false);
        let mut budget =
            Budget::with_retry_count(&cancelled, Duration::from_secs(10), 3);
        for _ in 0..3 {
            assert!(budget.allow_retry(true, false, false).await.unwrap());
        }
        assert!(!budget.allow_retry(true, false, false).await.unwrap());

        let clamped =
            Budget::with_retry_count(&cancelled, Duration::from_secs(10), u8::MAX);
        assert_eq!(clamped.retries, 5);
    }

    #[tokio::test]
    async fn timeout_connect_failure_is_never_retried() {
        let cancelled = AtomicBool::new(false);
        let mut budget =
            Budget::with_retry_count(&cancelled, Duration::from_secs(10), 3);
        assert!(!budget.allow_retry(true, true, false).await.unwrap());
        assert_eq!(budget.used, 0);
    }
}

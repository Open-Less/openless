use anyhow::{Context, Result};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

/// A timed-out native call cannot be forcibly stopped. Its worker owns the
/// permit and model until it actually exits; later calls wait asynchronously.
pub async fn run_serialized_decode<T: Send + 'static>(
    gate: Arc<tokio::sync::Semaphore>,
    timeout: std::time::Duration,
    decode: impl FnOnce(Arc<AtomicBool>) -> Result<T> + Send + 'static,
) -> Result<T> {
    struct CancelOnDrop(Arc<AtomicBool>);
    impl Drop for CancelOnDrop {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }
    let cancelled = Arc::new(AtomicBool::new(false));
    let _cancel_on_drop = CancelOnDrop(Arc::clone(&cancelled));
    tokio::time::timeout(timeout, async move {
        let permit = gate
            .acquire_owned()
            .await
            .context("sherpa decode gate closed")?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            if cancelled.load(Ordering::Acquire) {
                anyhow::bail!("sherpa-onnx transcribe cancelled");
            }
            decode(cancelled)
        })
        .await
        .context("sherpa-onnx transcribe worker failed")?
    })
    .await
    .context("sherpa-onnx transcribe timeout")?
}

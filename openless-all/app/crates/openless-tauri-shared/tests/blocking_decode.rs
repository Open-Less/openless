use std::sync::{Arc, atomic::Ordering};
use anyhow::Result;
use openless_tauri_shared::asr_local::blocking_decode::*;
#[tokio::test]
async fn timed_out_or_dropped_decode_keeps_exclusive_model_ownership_until_worker_exits() {
    use std::time::Duration;
    for abort_caller in [false, true] {
        let gate = Arc::new(tokio::sync::Semaphore::new(1));
        let model = Arc::new(());
        let model_alive = Arc::downgrade(&model);
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let worker_gate = Arc::clone(&gate);
        let caller = tokio::spawn(run_serialized_decode(
            worker_gate,
            Duration::from_millis(200),
            move |cancelled| {
                let _model = model;
                let _ = started_tx.send(Arc::clone(&cancelled));
                release_rx.recv_timeout(Duration::from_secs(3))?;
                Ok(())
            },
        ));
        let cancelled = tokio::time::timeout(Duration::from_secs(2), started_rx)
            .await
            .unwrap()
            .unwrap();
        if abort_caller {
            caller.abort();
            assert!(caller.await.unwrap_err().is_cancelled());
        } else {
            assert!(caller
                .await
                .unwrap()
                .unwrap_err()
                .to_string()
                .contains("timeout"));
        }
        assert!(cancelled.load(Ordering::Acquire));
        assert!(
            model_alive.upgrade().is_some(),
            "in-flight native model must stay alive"
        );
        assert_eq!(gate.available_permits(), 0);
        let queued: Result<()> =
            run_serialized_decode(Arc::clone(&gate), Duration::from_millis(10), |_| {
                panic!("a second decode must not overlap the timed-out native call")
            })
            .await;
        assert!(queued.is_err());
        release_tx.send(()).unwrap();
        let permit = tokio::time::timeout(Duration::from_secs(2), gate.acquire_owned())
            .await
            .unwrap()
            .unwrap();
        assert!(model_alive.upgrade().is_none());
        drop(permit);
    }
}

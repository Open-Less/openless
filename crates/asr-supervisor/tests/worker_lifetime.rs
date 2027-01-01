use openless_asr_supervisor::{requested_worker, serve, LocalAsrSupervisor, WorkerError};
use std::time::Duration;

fn main() {
    if requested_worker().as_deref() == Some("test") {
        let mut late: Option<openless_asr_supervisor::Progress> = None;
        std::process::exit(serve::<String, (u32, usize)>(|action, audio, progress| {
            if let Some(previous) = late.take() {
                previous.send(&"obsolete")?;
            }
            progress.send(&std::process::id())?;
            match action.as_str() {
                "defer" => late = Some(progress),
                "reject" => anyhow::bail!("unsupported input"),
                "hang" => std::thread::sleep(Duration::from_secs(30)),
                "crash" => std::process::exit(1),
                "exit-after-reply" => {
                    std::thread::spawn(|| {
                        std::thread::sleep(Duration::from_millis(100));
                        std::process::exit(0);
                    });
                }
                _ => (),
            }
            anyhow::ensure!(audio.iter().all(|&b| b == 37));
            Ok((std::process::id(), audio.len()))
        }));
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(run());
}

async fn run() {
    let worker = LocalAsrSupervisor::new("test");
    let deadline = Duration::from_secs(5);
    let audio = vec![37; 160_000];
    let mut progress = Vec::new();
    let (pid, count): (u32, usize) = worker
        .call_with_progress(&"decode", &audio, deadline, |event| progress.push(event))
        .await
        .unwrap();
    assert_eq!(count, audio.len());
    assert_eq!(progress, [serde_json::json!(pid)]);
    assert_eq!(
        worker
            .call::<_, (u32, usize)>(&"reuse", &[], deadline)
            .await
            .unwrap()
            .0,
        pid
    );

    worker
        .call::<_, (u32, usize)>(&"defer", &[], deadline)
        .await
        .unwrap();
    let mut updates = Vec::new();
    let rejected = worker
        .call_with_progress::<_, ()>(&"reject", &[], deadline, |item| updates.push(item))
        .await;
    assert!(matches!(rejected, Err(WorkerError::Failed(reason)) if reason == "unsupported input"));
    assert_eq!(updates, [serde_json::json!(pid)]);
    assert_eq!(
        worker
            .call::<_, (u32, usize)>(&"decode", &audio, deadline)
            .await
            .unwrap(),
        (pid, audio.len())
    );

    let error = worker
        .call::<_, ()>(&"hang", &[], Duration::from_millis(150))
        .await
        .unwrap_err();
    assert!(matches!(error, WorkerError::Timeout));
    assert!(!worker.is_running());
    assert!(worker
        .call::<_, ()>(&"crash", &[], deadline)
        .await
        .unwrap_err()
        .is_process_failure());

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let pending = {
        let supervisor = worker.clone();
        tokio::spawn(async move {
            supervisor
                .call_with_progress::<_, ()>(&"hang", &[], deadline, move |id| {
                    let _ = tx.send(id);
                })
                .await
        })
    };
    let active = tokio::time::timeout(deadline, rx.recv())
        .await
        .unwrap()
        .unwrap();
    // Force a new request into the queue before the first task is abandoned.
    let queued = worker.call::<_, (u32, usize)>(&"exit-after-reply", &[], deadline);
    tokio::pin!(queued);
    tokio::select! {
        biased;
        result = &mut queued => panic!("request bypassed the active worker: {result:?}"),
        _ = tokio::task::yield_now() => {}
    }
    pending.abort();
    assert!(pending.await.unwrap_err().is_cancelled());
    let (new_pid, _) = queued.await.unwrap();
    assert_ne!(serde_json::json!(new_pid), active);

    tokio::time::timeout(deadline, async {
        while worker.is_running() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let (restarted, _): (u32, usize) = worker.call(&"decode", &[], deadline).await.unwrap();
    assert_ne!(new_pid, restarted);
    worker.stop();
    assert!(!worker.is_running());
}

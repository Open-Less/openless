//! A committed ledger change survives a full UI queue. A burst needs at
//! most one queued notification and one pending refresh, never a task per row.
use std::future::Future;

pub fn listener<F, Fut>(mut send: F) -> impl Fn() + Send + Sync
where
    F: FnMut() -> Fut + Send + 'static,
    Fut: Future<Output = bool> + Send,
{
    let (dirty, mut changes) = tokio::sync::watch::channel(());
    tokio::spawn(async move {
        while changes.changed().await.is_ok() {
            if !send().await {
                break;
            }
        }
    });
    move || {
        dirty.send_replace(());
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn last_change_survives_queue_pressure_and_bursts_are_coalesced() {
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        tx.send(0).await.unwrap();
        let (started, mut calls) = tokio::sync::mpsc::unbounded_channel();
        let changed = super::listener(move || {
            let tx = tx.clone();
            started.send(()).unwrap();
            async move { tx.send(1).await.is_ok() }
        });
        changed();
        assert_eq!(calls.recv().await, Some(()));
        for _ in 0..500 {
            changed();
        }
        drop(changed);
        assert_eq!(rx.recv().await, Some(0));
        assert_eq!(rx.recv().await, Some(1));
        assert_eq!(rx.recv().await, Some(1));
        assert_eq!(rx.recv().await, None);
    }
}

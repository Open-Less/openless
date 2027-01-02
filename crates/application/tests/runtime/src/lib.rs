//! Runtime and synchronization points for in-memory application hosts.
use std::{
    sync::atomic::{AtomicBool, Ordering::SeqCst},
    time::Duration,
};
pub use tokio;

pub async fn settle(mut condition: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(2), async {
        while !condition() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("observable effect");
}

#[derive(Default)]
pub struct Stall {
    pub blocked: AtomicBool,
    pub entered: AtomicBool,
    pub resume: tokio::sync::Notify,
}
impl Stall {
    pub fn arm(&self) {
        self.blocked.store(true, SeqCst)
    }
    pub async fn wait(&self) {
        if self.blocked.swap(false, SeqCst) {
            self.entered.store(true, SeqCst);
            self.resume.notified().await;
        }
    }
}

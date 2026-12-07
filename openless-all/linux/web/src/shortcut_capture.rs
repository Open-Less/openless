//! Serialize capture transitions with native event dispatch. A renderer announces
//! readiness only after the hotkey worker has actually released its grabs.
use std::sync::{mpsc, Mutex};
use std::time::Duration;

#[derive(Default)]
pub struct Control(Mutex<Option<(mpsc::Sender<Request>, std::thread::Thread)>>);

pub struct Request {
    pub active: bool,
    pub owner: uuid::Uuid,
    pub reply: mpsc::SyncSender<Result<(), String>>,
}

impl Control {
    pub fn attach(&self) -> mpsc::Receiver<Request> {
        let (tx, rx) = mpsc::channel();
        *self.0.lock().unwrap() = Some((tx, std::thread::current()));
        rx
    }
    pub fn set(&self, active: bool, owner: uuid::Uuid) -> Result<(), String> {
        let (tx, worker) = self
            .0
            .lock()
            .unwrap()
            .clone()
            .ok_or("Shortcut listener unavailable")?;
        let (reply, result) = mpsc::sync_channel(1);
        tx.send(Request {
            active,
            owner,
            reply,
        })
        .map_err(|_| "Shortcut listener stopped")?;
        worker.unpark();
        result
            .recv_timeout(Duration::from_secs(8))
            .map_err(|_| "Shortcut listener timed out")?
    }
}

/// Heartbeats recover from a renderer crash or a lost close request. A stale
/// close from another component must never release the current editor's grabs.
#[derive(Default)]
pub struct Lease(Option<(uuid::Uuid, std::time::Instant)>);
impl Lease {
    pub fn owner(&self) -> Option<uuid::Uuid> {
        self.0.map(|(id, _)| id)
    }
    pub fn renew(&mut self, owner: uuid::Uuid) -> Result<(), String> {
        if self.owner().is_some_and(|id| id != owner) {
            return Err("Another shortcut editor is active".into());
        }
        self.0 = Some((owner, std::time::Instant::now() + Duration::from_secs(30)));
        Ok(())
    }
    pub fn release(&mut self, owner: uuid::Uuid) -> bool {
        if self.owner() != Some(owner) {
            return false;
        }
        self.0 = None;
        true
    }
    pub fn expired(&self) -> bool {
        self.0
            .is_some_and(|(_, until)| std::time::Instant::now() >= until)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_close_and_renew_cannot_take_over_an_active_editor() {
        let a = uuid::Uuid::new_v4();
        let b = uuid::Uuid::new_v4();
        let mut lease = Lease::default();
        lease.renew(a).unwrap();
        lease.renew(a).unwrap();
        assert!(lease.renew(b).is_err());
        assert!(!lease.release(b));
        assert_eq!(lease.owner(), Some(a));
        assert!(lease.release(a));
        lease.renew(b).unwrap();
        assert!(!lease.release(a));
        lease.0 = Some((b, std::time::Instant::now()));
        assert!(lease.expired());
    }
}

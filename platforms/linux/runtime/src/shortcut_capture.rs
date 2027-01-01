use std::sync::{mpsc, Mutex};
use std::time::Duration;

#[derive(Default)]
pub struct Control(Mutex<Option<(mpsc::Sender<Request>, std::thread::Thread)>>);

/// The in-process editor releases its registration on drop, including while
/// saving. An IPC client can disappear without sending a release.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Owner {
    Desktop(uuid::Uuid),
    Client(uuid::Uuid),
}

pub struct Request {
    pub active: bool,
    pub owner: Owner,
    pub reply: mpsc::SyncSender<Result<(), String>>,
}

impl Control {
    pub fn attach(&self) -> mpsc::Receiver<Request> {
        let (tx, rx) = mpsc::channel();
        *self.0.lock().unwrap() = Some((tx, std::thread::current()));
        rx
    }
    pub fn set(&self, active: bool, owner: Owner) -> Result<(), String> {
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

#[derive(Default)]
pub struct Lease(Option<(Owner, std::time::Instant)>);
impl Lease {
    pub fn owner(&self) -> Option<Owner> {
        self.0.map(|(id, _)| id)
    }
    pub fn renew(&mut self, owner: Owner) -> Result<(), String> {
        if self.owner().is_some_and(|id| id != owner) {
            return Err("Another shortcut editor is active".into());
        }
        self.0 = Some((owner, std::time::Instant::now()));
        Ok(())
    }
    pub fn release(&mut self, owner: Owner) -> bool {
        if self.owner() != Some(owner) {
            return false;
        }
        self.0 = None;
        true
    }
    pub fn expired(&self) -> bool {
        matches!(self.0, Some((Owner::Client(_), last)) if last.elapsed() >= Duration::from_secs(30))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_close_and_renew_cannot_take_over_an_active_editor() {
        let id = uuid::Uuid::new_v4();
        let a = Owner::Desktop(id);
        let b = Owner::Client(id);
        let mut lease = Lease::default();
        lease.renew(a).unwrap();
        lease.renew(a).unwrap();
        assert!(lease.renew(b).is_err());
        assert!(!lease.release(b));
        assert_eq!(lease.owner(), Some(a));
        let stale = std::time::Instant::now() - Duration::from_secs(31);
        lease.0 = Some((a, stale));
        assert!(!lease.expired());
        assert!(lease.release(a));
        lease.renew(b).unwrap();
        assert!(!lease.release(a));
        lease.0 = Some((b, stale));
        assert!(lease.expired());
    }
}

use openless_core::{BackendError, BackendErrorCode};
use std::process::Child;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const STOP_WAIT_BUDGET: Duration = Duration::from_secs(2);

fn error(message: impl std::fmt::Display) -> BackendError {
    BackendError::new(BackendErrorCode::Provider, message.to_string())
}

fn is_reaped(child: &mut Child) -> bool {
    match child.try_wait() {
        Ok(Some(_)) => true,
        Ok(None) => false,
        Err(error) => error.raw_os_error() == Some(libc::ECHILD),
    }
}

fn kill_and_try_reap(child: &mut Child) -> bool {
    if is_reaped(child) {
        return true;
    }
    // SAFETY: our unreaped child leads its dedicated process group.
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
    is_reaped(child)
}

fn reap_detached(child: Child) {
    reap_detached_with(child, |mut child| {
        let _ = child.wait();
    });
}

fn reap_detached_with(child: Child, reap: impl FnOnce(Child) + Send + 'static) {
    let slot = Arc::new(Mutex::new(Some(child)));
    let worker_slot = Arc::clone(&slot);
    if std::thread::Builder::new()
        .name("textstream-reap".into())
        .spawn(move || {
            if let Some(child) = worker_slot.lock().unwrap().take() {
                reap(child);
            }
        })
        .is_err()
    {
        if let Some(mut child) = slot.lock().unwrap().take() {
            let _ = child.wait();
        }
    }
}

pub(super) struct Process {
    pub(super) child: Mutex<Option<Child>>,
}
impl Process {
    pub(super) fn running(&self) -> bool {
        self.child
            .lock()
            .unwrap()
            .as_mut()
            .is_some_and(|child| matches!(child.try_wait(), Ok(None)))
    }
    fn take_child(&self) -> Option<Child> {
        self.child.lock().unwrap().take()
    }
    pub(super) fn stop(&self) {
        let Some(mut child) = self.take_child() else {
            return;
        };
        if kill_and_try_reap(&mut child) {
            return;
        }
        let deadline = Instant::now() + STOP_WAIT_BUDGET;
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
            if is_reaped(&mut child) {
                return;
            }
        }
        reap_detached(child);
    }
    pub(super) fn stop_nonblocking(&self) {
        let Some(mut child) = self.take_child() else {
            return;
        };
        if kill_and_try_reap(&mut child) {
            return;
        }
        reap_detached(child);
    }
    pub(super) fn completed(&self) -> Result<(), BackendError> {
        loop {
            let status = {
                let mut slot = self.child.lock().unwrap();
                let child = slot
                    .as_mut()
                    .ok_or_else(|| error("TextStream was cancelled"))?;
                let status = child.try_wait().map_err(error)?;
                if status.is_some() {
                    slot.take();
                }
                status
            };
            if let Some(status) = status {
                return if status.success() {
                    Ok(())
                } else {
                    Err(error(format!("TextStream worker exited: {status}")))
                };
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        self.stop_nonblocking();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::sync::Arc;

    #[test]
    fn cancellation_can_reap_a_worker_that_closed_stdout_before_exiting() {
        let mut child = Command::new("/bin/sh")
            .args(["-c", "exec 1>&-; exec /bin/sleep 30"])
            .stdout(Stdio::piped())
            .process_group(0)
            .spawn()
            .unwrap();
        let pid = child.id();
        let mut stdout = child.stdout.take().unwrap();
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).unwrap();
        let process = Arc::new(Process {
            child: Mutex::new(Some(child)),
        });
        let waiting = process.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || {
            let _ = tx.send(waiting.completed());
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        process.stop();
        let completed = rx.recv_timeout(std::time::Duration::from_secs(2));
        if completed.is_err() {
            // SAFETY: this test still owns the unreaped, 30-second child in its
            // waiter; kill only its newly-created process group on regression.
            unsafe {
                libc::kill(-(pid as i32), libc::SIGKILL);
            }
        }
        reader.join().unwrap();
        assert!(
            completed.is_ok(),
            "stdout EOF must not hide the child from cancellation"
        );
        assert!(!process.running());
    }

    #[test]
    fn detached_reaper_does_not_block_caller_and_still_reaps_child() {
        let mut child = Command::new("/bin/sleep")
            .arg("30")
            .process_group(0)
            .spawn()
            .unwrap();
        let pid = child.id();
        let _ = kill_and_try_reap(&mut child);
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        reap_detached_with(child, move |mut child| {
            let _ = entered_tx.send(());
            let _ = release_rx.recv_timeout(Duration::from_secs(2));
            let _ = done_tx.send(child.wait().is_ok());
        });
        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(done_rx.try_recv().is_err(), "reaper should still be blocked");
        release_tx.send(()).unwrap();
        assert!(done_rx.recv_timeout(Duration::from_secs(2)).unwrap());
        // SAFETY: probe only the pid owned and just reaped by this test.
        let exists = unsafe { libc::kill(pid as i32, 0) };
        assert_eq!(exists, -1);
    }

    #[test]
    fn process_drop_kills_and_reaps_child_independently() {
        let child = Command::new("/bin/sleep")
            .arg("30")
            .process_group(0)
            .spawn()
            .unwrap();
        let pid = child.id();
        let process = Process {
            child: Mutex::new(Some(child)),
        };
        drop(process);
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            // SAFETY: probe only the pid spawned by this test.
            let alive = unsafe { libc::kill(pid as i32, 0) } == 0;
            if !alive {
                break;
            }
            assert!(Instant::now() < deadline, "dropped child was not reaped");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Bound process lifetime and the amount of captured stdout together. A child
/// closing stdout early, or a descendant inheriting it, cannot extend the wait.
pub fn bounded_probe_output(
    command: &mut Command,
    timeout: Duration,
    limit: usize,
) -> Option<std::process::Output> {
    output_until(command, Instant::now() + timeout, limit, || false)
}

/// Multiple commands in one operation can share a deadline and cancellation.
pub fn output_until(
    command: &mut Command,
    deadline: Instant,
    limit: usize,
    cancelled: impl Fn() -> bool,
) -> Option<std::process::Output> {
    struct ProbeChild(Child, bool);
    impl Drop for ProbeChild {
        fn drop(&mut self) {
            if !self.1 {
                unsafe {
                    libc::kill(-(self.0.id() as i32), libc::SIGKILL);
                }
                let _ = self.0.wait();
            }
        }
    }
    if cancelled() || Instant::now() >= deadline {
        return None;
    }
    let mut child = ProbeChild(
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .ok()?,
        false,
    );
    let mut stdout = child.0.stdout.take()?;
    let fd = stdout.as_raw_fd();
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return None;
    }
    let mut output = Vec::new();
    let mut eof = false;
    loop {
        if cancelled() || Instant::now() >= deadline {
            return None;
        }
        if !eof {
            let mut buffer = [0; 4096];
            match stdout.read(&mut buffer) {
                Ok(0) => eof = true,
                Ok(count) => {
                    if count > limit.saturating_sub(output.len()) {
                        return None;
                    }
                    output.extend_from_slice(&buffer[..count]);
                    continue;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return None,
            }
        }
        if eof {
            if let Some(status) = child.0.try_wait().ok()? {
                child.1 = true;
                return Some(std::process::Output {
                    status,
                    stdout: output,
                    stderr: Vec::new(),
                });
            }
        }
        let mut pollfd = libc::pollfd {
            fd: if eof { -1 } else { fd },
            events: libc::POLLIN,
            revents: 0,
        };
        let wait = deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(10) as i32;
        unsafe {
            libc::poll(&mut pollfd, 1, wait.max(1));
        }
    }
}

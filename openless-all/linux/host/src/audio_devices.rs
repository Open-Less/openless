//! Optional, event-driven audio policy notifications. No capture streams and no
//! new linked system-library requirement: missing helpers fall back to the
//! caller's bounded reconciliation. PipeWire metadata covers native defaults;
//! Pulse's subscription covers PipeWire-Pulse hotplug/profile changes.
use std::{
    io::Read,
    os::fd::{AsRawFd, OwnedFd},
    process::{Child, ChildStdout, Command, Stdio},
    time::Duration,
};

#[derive(Clone, Copy)]
enum Protocol {
    Metadata,
    Pulse,
}
impl Protocol {
    fn relevant(self, line: &str) -> bool {
        match self {
            Self::Metadata => {
                line.contains("key:'default.audio.source'")
                    || line.contains("key:'default.configured.audio.source'")
                    || line.contains("key:'default.audio.sink'")
            }
            Self::Pulse => {
                line.starts_with("Event '")
                    && [" on source #", " on server #", " on card #"]
                        .iter()
                        .any(|kind| line.contains(kind))
            }
        }
    }
}
#[derive(Default)]
struct Lines {
    bytes: Vec<u8>,
    overflow: bool,
}
impl Lines {
    fn feed(&mut self, bytes: &[u8], protocol: Protocol) -> bool {
        let mut changed = false;
        for &byte in bytes {
            if byte == b'\n' {
                if !self.overflow {
                    changed |=
                        std::str::from_utf8(&self.bytes).is_ok_and(|line| protocol.relevant(line));
                }
                self.bytes.clear();
                self.overflow = false;
            } else if !self.overflow {
                if self.bytes.len() == 16384 {
                    self.bytes.clear();
                    self.overflow = true;
                } else {
                    self.bytes.push(byte);
                }
            }
        }
        changed
    }
}
struct Subscription {
    child: Child,
    stdout: ChildStdout,
    lines: Lines,
    protocol: Protocol,
}
impl Subscription {
    fn spawn(program: &str, args: &[&str], protocol: Protocol) -> Option<Self> {
        let mut child = Command::new(program)
            .args(args)
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let stdout = child.stdout.take().expect("piped stdout");
        let mut subscription = Self {
            child,
            stdout,
            lines: Lines::default(),
            protocol,
        };
        let fd = subscription.stdout.as_raw_fd();
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return None;
        }
        // Reap an immediately failed helper through the same owned lifetime.
        if subscription.child.try_wait().ok()?.is_some() {
            return None;
        }
        Some(subscription)
    }
}
impl Drop for Subscription {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
/// Owns only control-plane subscriptions, never a microphone node.
pub struct AudioDeviceWatcher {
    subscriptions: Vec<Subscription>,
    inotify: Option<OwnedFd>,
}
impl Default for AudioDeviceWatcher {
    fn default() -> Self {
        use std::os::fd::FromRawFd;
        let subscriptions = [
            Subscription::spawn(
                "pw-metadata",
                &["--monitor", "--name", "default"],
                Protocol::Metadata,
            ),
            Subscription::spawn("pactl", &["subscribe"], Protocol::Pulse),
        ]
        .into_iter()
        .flatten()
        .collect();
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        let inotify = (fd >= 0)
            .then(|| unsafe { OwnedFd::from_raw_fd(fd) })
            .filter(|fd| unsafe {
                libc::inotify_add_watch(
                    fd.as_raw_fd(),
                    c"/dev/snd".as_ptr(),
                    libc::IN_CREATE | libc::IN_DELETE | libc::IN_ATTRIB | libc::IN_DELETE_SELF,
                ) >= 0
            });
        Self {
            subscriptions,
            inotify,
        }
    }
}
impl AudioDeviceWatcher {
    /// Wait at most `timeout`; true requests a debounced device/default refresh.
    /// A false result still allows low-frequency reconciliation and recovery
    /// when the daemon/helper is absent or restarted.
    pub fn wait(&mut self, timeout: Duration) -> bool {
        let mut fds: Vec<_> = self
            .subscriptions
            .iter()
            .map(|s| s.stdout.as_raw_fd())
            .chain(self.inotify.iter().map(AsRawFd::as_raw_fd))
            .map(|fd| libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();
        if unsafe {
            libc::poll(
                fds.as_mut_ptr(),
                fds.len() as _,
                timeout.as_millis().min(i32::MAX as u128) as i32,
            )
        } <= 0
        {
            return false;
        }
        let mut changed = false;
        let mut index = 0;
        self.subscriptions.retain_mut(|subscription| {
            let events = fds[index].revents;
            index += 1;
            let mut alive = events & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) == 0;
            if events & (libc::POLLIN | libc::POLLHUP) != 0 {
                let mut bytes = [0; 4096];
                // Bound work even if a helper floods stdout.
                for _ in 0..16 {
                    match subscription.stdout.read(&mut bytes) {
                        Ok(0) => {
                            alive = false;
                            break;
                        }
                        Ok(count) => {
                            changed |= subscription
                                .lines
                                .feed(&bytes[..count], subscription.protocol)
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(_) => {
                            alive = false;
                            break;
                        }
                    }
                }
            }
            alive
        });
        if let Some(fd) = &self.inotify {
            if fds.last().is_some_and(|fd| fd.revents != 0) {
                let mut bytes = [0u8; 4096];
                unsafe {
                    libc::read(fd.as_raw_fd(), bytes.as_mut_ptr().cast(), bytes.len());
                }
                changed = true;
            }
        }
        changed
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metadata_and_hotplug_filters_ignore_unrelated_client_noise() {
        assert!(Protocol::Metadata.relevant(
            "update: id:0 key:'default.audio.source' value:'{\"name\":\"bluez_input\"}'"
        ));
        assert!(
            Protocol::Metadata.relevant("update: id:0 key:'default.audio.source' value:'(null)'")
        );
        assert!(Protocol::Pulse.relevant("Event 'remove' on source #42"));
        assert!(Protocol::Pulse.relevant("Event 'change' on server #0"));
        assert!(Protocol::Pulse.relevant("Event 'change' on card #9"));
        assert!(!Protocol::Pulse.relevant("Event 'new' on client #42"));
        assert!(!Protocol::Metadata.relevant("key:'clock.force-rate' value:'48000'"));
    }
    #[test]
    fn fragmented_batched_invalid_and_oversized_lines_are_bounded() {
        let mut lines = Lines::default();
        assert!(!lines.feed(b"Event 'change' on sou", Protocol::Pulse));
        assert!(lines.feed(b"rce #1\nEvent 'new' on client #2\n", Protocol::Pulse));
        assert!(!lines.feed(&vec![b'x'; 20000], Protocol::Pulse));
        assert!(lines.bytes.len() <= 16384);
        assert!(!lines.feed(b"Event 'new' on source #1\n\xff\n", Protocol::Pulse));
        assert!(lines.feed(b"Event 'remove' on source #1\n", Protocol::Pulse));
    }
    #[test]
    fn missing_helpers_and_empty_watchers_degrade_without_busy_loop() {
        assert!(
            Subscription::spawn("/nonexistent/openless-helper", &[], Protocol::Pulse).is_none()
        );
        let mut watcher = AudioDeviceWatcher {
            subscriptions: vec![],
            inotify: None,
        };
        let start = std::time::Instant::now();
        assert!(!watcher.wait(Duration::from_millis(20)));
        assert!(start.elapsed() >= Duration::from_millis(15));
    }
    #[test]
    fn real_subscription_delivers_callback_and_is_reaped_on_drop() {
        let subscription = Subscription::spawn(
            "sh",
            &[
                "-c",
                "printf \"Event 'change' on source #3\\n\"; exec tail -f /dev/null",
            ],
            Protocol::Pulse,
        )
        .unwrap();
        let pid = subscription.child.id();
        let mut watcher = AudioDeviceWatcher {
            subscriptions: vec![subscription],
            inotify: None,
        };
        assert!(watcher.wait(Duration::from_secs(2)));
        drop(watcher);
        assert_eq!(unsafe { libc::kill(pid as i32, 0) }, -1);
    }
}

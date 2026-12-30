use std::{
    io::Read,
    os::fd::{AsRawFd, OwnedFd},
    process::{Child, ChildStdout, Command, Stdio},
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Protocol {
    Metadata,
    Pulse,
}
impl Protocol {
    fn from_backend_token(token: &str) -> Option<Self> {
        match token.trim().to_ascii_lowercase().as_str() {
            "pw-metadata" => Some(Self::Metadata),
            "pactl" => Some(Self::Pulse),
            _ => None,
        }
    }
}

const PW_METADATA_ARGS: &[&str] = &["--monitor", "--name", "default"];
const PACTL_SUBSCRIBE_ARGS: &[&str] = &["subscribe"];

fn device_watch_spec(spec: &str) -> Vec<(Protocol, &'static str, &'static [&'static str])> {
    let mut ordered: Vec<Protocol> = Vec::new();
    for token in spec.split(',') {
        if let Some(protocol) = Protocol::from_backend_token(token) {
            if !ordered.contains(&protocol) {
                ordered.push(protocol);
            }
        }
    }
    ordered
        .into_iter()
        .map(|protocol| match protocol {
            Protocol::Metadata => (Protocol::Metadata, "pw-metadata", PW_METADATA_ARGS),
            Protocol::Pulse => (Protocol::Pulse, "pactl", PACTL_SUBSCRIBE_ARGS),
        })
        .collect()
}

/// OPENLESS_LINUX_BACKEND_DEVICE_WATCH accepts a single value or a comma
/// list (e.g. "pactl,pw-metadata"). Named subscriptions come first only as
/// spawn order; every unmentioned subscription is appended in the
/// historical default order. inotify on /dev/snd is independent of these
/// backends and is kept either way. Unknown tokens are ignored.
fn ordered_device_watch_targets(
    spec: Option<&str>,
) -> Vec<(Protocol, &'static str, &'static [&'static str])> {
    let mut ordered = spec.map(device_watch_spec).unwrap_or_default();
    for target in [
        (Protocol::Metadata, "pw-metadata", PW_METADATA_ARGS),
        (Protocol::Pulse, "pactl", PACTL_SUBSCRIBE_ARGS),
    ] {
        if !ordered.iter().any(|existing| existing.0 == target.0) {
            ordered.push(target);
        }
    }
    ordered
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
pub struct AudioDeviceWatcher {
    subscriptions: Vec<Subscription>,
    inotify: Option<OwnedFd>,
}
impl Default for AudioDeviceWatcher {
    fn default() -> Self {
        use std::os::fd::FromRawFd;
        let subscriptions = ordered_device_watch_targets(
            crate::backend_options::get("device_watch"),
        )
        .into_iter()
        .filter_map(|(protocol, program, args)| Subscription::spawn(program, args, protocol))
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
    fn env_device_watch_order_puts_named_first_then_defaults_without_duplicates() {
        let programs = |spec: Option<&str>| -> Vec<&'static str> {
            ordered_device_watch_targets(spec)
                .into_iter()
                .map(|(_, program, _)| program)
                .collect()
        };
        assert_eq!(programs(Some("pactl")), vec!["pactl", "pw-metadata"]);
        assert_eq!(
            programs(Some("pw-metadata,pactl,pw-metadata,bogus")),
            vec!["pw-metadata", "pactl"]
        );
        assert_eq!(programs(None), vec!["pw-metadata", "pactl"]);
        assert_eq!(programs(Some("")), vec!["pw-metadata", "pactl"]);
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
    fn dropping_idle_watcher_reaps_both_subscriptions_without_an_event() {
        let subscriptions: Vec<_> = [Protocol::Metadata, Protocol::Pulse]
            .into_iter()
            .map(|protocol| Subscription::spawn("sleep", &["30"], protocol).unwrap())
            .collect();
        let pids: Vec<_> = subscriptions.iter().map(|s| s.child.id()).collect();
        drop(AudioDeviceWatcher {
            subscriptions,
            inotify: None,
        });
        for pid in pids {
            assert_eq!(unsafe { libc::kill(pid as i32, 0) }, -1);
            assert_eq!(
                std::io::Error::last_os_error().raw_os_error(),
                Some(libc::ESRCH)
            );
        }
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

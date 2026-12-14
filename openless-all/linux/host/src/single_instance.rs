use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::path::Path;
use std::sync::{Arc, Mutex};

#[cfg(target_os = "linux")]
use std::io::{BufRead, BufReader, Read, Write};
#[cfg(target_os = "linux")]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(target_os = "linux")]
use std::path::PathBuf;
#[cfg(target_os = "linux")]
use std::thread::JoinHandle;
#[cfg(target_os = "linux")]
use std::time::Duration;

use fs2::FileExt;
#[cfg(any(target_os = "linux", test))]
use openless_core::LaunchIntent;
use openless_core::{parse_cli_intent, BackendError, BackendErrorCode, CliIntent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxLaunchIntent {
    ShowMain,
    Cli(CliIntent),
}

impl LinuxLaunchIntent {
    pub fn from_args<S: AsRef<str>>(args: &[S]) -> Self {
        parse_cli_intent(args).map_or(Self::ShowMain, Self::Cli)
    }
}

#[cfg(any(target_os = "linux", test))]
fn encode_launch_intent(intent: LinuxLaunchIntent) -> Vec<u8> {
    openless_core::encode_launch_intent(match intent {
        LinuxLaunchIntent::ShowMain => LaunchIntent::ShowMain,
        LinuxLaunchIntent::Cli(intent) => LaunchIntent::Cli { intent },
    })
}

#[cfg(any(target_os = "linux", test))]
fn decode_launch_intent(message: &[u8]) -> Option<LinuxLaunchIntent> {
    match openless_core::decode_launch_intent(message)? {
        LaunchIntent::ShowMain => Some(LinuxLaunchIntent::ShowMain),
        LaunchIntent::Cli { intent } => Some(LinuxLaunchIntent::Cli(intent)),
    }
}

/// Process-lifetime file lock used before the windowing runtime starts.
pub struct SingleInstanceGuard {
    file: File,
}

impl SingleInstanceGuard {
    pub fn acquire(path: &Path) -> Result<Option<Self>, BackendError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Persistence,
                    format!("failed to create single-instance directory: {error}"),
                )
            })?;
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Persistence,
                    format!("failed to open single-instance lock: {error}"),
                )
            })?;
        match file.try_lock_exclusive() {
            Ok(()) => Ok(Some(Self { file })),
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock
                    || error.kind() == std::io::ErrorKind::PermissionDenied
                    || error.raw_os_error() == Some(33) =>
            {
                Ok(None)
            }
            Err(error) => Err(BackendError::new(
                BackendErrorCode::Platform,
                format!("failed to acquire single-instance lock: {error}"),
            )),
        }
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        let _ = fs2::FileExt::unlock(&self.file);
    }
}

pub enum SingleInstanceRole {
    Primary(SingleInstanceBroker),
    Forwarded,
}

/// Linux single-instance adapter with a Unix socket for launcher intent forwarding.
pub struct SingleInstanceBroker {
    _guard: SingleInstanceGuard,
    intents: Arc<Mutex<VecDeque<LinuxLaunchIntent>>>,
    last_error: Arc<Mutex<Option<String>>>,
    #[cfg(target_os = "linux")]
    socket_path: PathBuf,
    #[cfg(target_os = "linux")]
    shutdown: UnixStream,
    #[cfg(target_os = "linux")]
    worker: Option<JoinHandle<()>>,
}

impl SingleInstanceBroker {
    pub fn acquire_or_forward(
        lock_path: &Path,
        socket_path: &Path,
        intent: LinuxLaunchIntent,
    ) -> Result<SingleInstanceRole, BackendError> {
        #[cfg(target_os = "linux")]
        {
            if let Some(guard) = SingleInstanceGuard::acquire(lock_path)? {
                return Self::bind_primary(guard, socket_path).map(SingleInstanceRole::Primary);
            }
            forward_to_primary(socket_path, intent)?;
            Ok(SingleInstanceRole::Forwarded)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (lock_path, socket_path, intent);
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "Linux single-instance intent forwarding is unavailable on this target",
            ))
        }
    }

    pub fn drain(&self, mut apply: impl FnMut(LinuxLaunchIntent)) -> usize {
        let intents = {
            let mut pending = self.intents.lock().expect("launch intent queue poisoned");
            pending.drain(..).collect::<Vec<_>>()
        };
        let count = intents.len();
        for intent in intents {
            apply(intent);
        }
        count
    }

    pub fn take_error(&self) -> Option<String> {
        self.last_error
            .lock()
            .expect("single-instance error lock poisoned")
            .take()
    }

    #[cfg(target_os = "linux")]
    fn bind_primary(guard: SingleInstanceGuard, socket_path: &Path) -> Result<Self, BackendError> {
        use std::os::unix::fs::{FileTypeExt, PermissionsExt};

        let parent = socket_path.parent().ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidArgument,
                "single-instance socket path has no parent directory",
            )
        })?;
        std::fs::create_dir_all(parent).map_err(|error| {
            BackendError::new(
                BackendErrorCode::Persistence,
                format!("failed to create single-instance socket directory: {error}"),
            )
        })?;
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700)).map_err(
            |error| {
                BackendError::new(
                    BackendErrorCode::Persistence,
                    format!("failed to protect single-instance socket directory: {error}"),
                )
            },
        )?;
        match std::fs::symlink_metadata(socket_path) {
            Ok(metadata) if metadata.file_type().is_socket() => {
                std::fs::remove_file(socket_path).map_err(|error| {
                    BackendError::new(
                        BackendErrorCode::Platform,
                        format!("failed to remove stale single-instance socket: {error}"),
                    )
                })?;
            }
            Ok(_) => {
                return Err(BackendError::new(
                    BackendErrorCode::Platform,
                    "single-instance socket path exists and is not a Unix socket",
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(BackendError::new(
                    BackendErrorCode::Platform,
                    format!("failed to inspect single-instance socket: {error}"),
                ));
            }
        }

        let listener = UnixListener::bind(socket_path).map_err(|error| {
            BackendError::new(
                BackendErrorCode::Platform,
                format!("failed to bind single-instance socket: {error}"),
            )
        })?;
        std::fs::set_permissions(socket_path, std::fs::Permissions::from_mode(0o600)).map_err(
            |error| {
                BackendError::new(
                    BackendErrorCode::Platform,
                    format!("failed to protect single-instance socket: {error}"),
                )
            },
        )?;
        listener.set_nonblocking(true).map_err(|error| {
            BackendError::new(
                BackendErrorCode::Platform,
                format!("failed to configure single-instance socket: {error}"),
            )
        })?;

        let intents = Arc::new(Mutex::new(VecDeque::new()));
        let last_error = Arc::new(Mutex::new(None));
        let (shutdown, wake) = UnixStream::pair().map_err(single_instance_io_error)?;
        let worker_intents = Arc::clone(&intents);
        let worker_error = Arc::clone(&last_error);
        let worker = std::thread::Builder::new()
            .name("openless-single-instance".into())
            .spawn(move || loop {
                match accept_until_shutdown(&listener, &wake) {
                    Ok(Some(mut stream)) => {
                        if let Err(error) = receive_intent(&mut stream, &worker_intents) {
                            *worker_error
                                .lock()
                                .expect("single-instance error lock poisoned") =
                                Some(error.to_string());
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        *worker_error
                            .lock()
                            .expect("single-instance error lock poisoned") =
                            Some(format!("single-instance listener failed: {error}"));
                        break;
                    }
                }
            })
            .map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Platform,
                    format!("failed to start single-instance listener: {error}"),
                )
            })?;

        Ok(Self {
            _guard: guard,
            intents,
            last_error,
            socket_path: socket_path.to_path_buf(),
            shutdown,
            worker: Some(worker),
        })
    }
}

#[cfg(target_os = "linux")]
fn accept_until_shutdown(
    listener: &UnixListener,
    wake: &UnixStream,
) -> std::io::Result<Option<UnixStream>> {
    use std::io::ErrorKind;
    use std::os::fd::AsRawFd;

    let mut fds = [listener.as_raw_fd(), wake.as_raw_fd()].map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    loop {
        // SAFETY: both borrowed descriptors and the writable array live through poll.
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) } < 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        if fds[1].revents != 0 {
            return Ok(None);
        }
        if fds[0].revents & libc::POLLIN == 0 {
            return Err(std::io::Error::other(
                "single-instance listener disconnected",
            ));
        }
        // Keep accept nonblocking in case readiness was withdrawn before this call.
        match listener.accept() {
            Ok((stream, _)) => return Ok(Some(stream)),
            Err(error)
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) =>
            {
                continue;
            }
            Err(error) => return Err(error),
        }
    }
}

#[cfg(target_os = "linux")]
fn read_command(reader: impl Read) -> std::io::Result<Option<LinuxLaunchIntent>> {
    const MAX_MESSAGE_BYTES: usize = 64;
    let mut buffer = Vec::with_capacity(MAX_MESSAGE_BYTES + 1);
    let bounded = reader.take((MAX_MESSAGE_BYTES + 1) as u64);
    BufReader::with_capacity(MAX_MESSAGE_BYTES + 1, bounded).read_until(b'\n', &mut buffer)?;
    Ok(decode_launch_intent(&buffer).filter(|_| buffer.len() <= MAX_MESSAGE_BYTES))
}

#[cfg(target_os = "linux")]
fn receive_intent(
    stream: &mut UnixStream,
    intents: &Mutex<VecDeque<LinuxLaunchIntent>>,
) -> Result<(), BackendError> {
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(single_instance_io_error)?;
    let Some(intent) = read_command(&mut *stream).map_err(single_instance_io_error)? else {
        let _ = stream.write_all(b"invalid\n");
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "secondary instance sent an invalid launch intent",
        ));
    };
    intents
        .lock()
        .expect("launch intent queue poisoned")
        .push_back(intent);
    stream.write_all(b"ok\n").map_err(single_instance_io_error)
}

#[cfg(target_os = "linux")]
fn forward_to_primary(socket_path: &Path, intent: LinuxLaunchIntent) -> Result<(), BackendError> {
    let mut last_error = None;
    for _ in 0..40 {
        match UnixStream::connect(socket_path) {
            Ok(mut stream) => {
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .map_err(single_instance_io_error)?;
                stream
                    .write_all(&encode_launch_intent(intent))
                    .map_err(single_instance_io_error)?;
                stream
                    .shutdown(std::net::Shutdown::Write)
                    .map_err(single_instance_io_error)?;
                let mut acknowledgement = [0_u8; 3];
                stream
                    .read_exact(&mut acknowledgement)
                    .map_err(single_instance_io_error)?;
                if &acknowledgement == b"ok\n" {
                    return Ok(());
                }
                return Err(BackendError::new(
                    BackendErrorCode::Platform,
                    "primary instance rejected the launch intent",
                ));
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
                ) =>
            {
                last_error = Some(error);
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(error) => return Err(single_instance_io_error(error)),
        }
    }
    Err(single_instance_io_error(last_error.unwrap_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "primary instance socket did not become ready",
        )
    })))
}

#[cfg(target_os = "linux")]
fn single_instance_io_error(error: std::io::Error) -> BackendError {
    BackendError::new(
        BackendErrorCode::Platform,
        format!("single-instance communication failed: {error}"),
    )
}

#[cfg(target_os = "linux")]
impl Drop for SingleInstanceBroker {
    fn drop(&mut self) {
        // A private wakeup remains reliable even with a full backlog or an unlinked socket.
        let _ = self.shutdown.shutdown(std::net::Shutdown::Both);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        let _ = std::fs::remove_file(&self.socket_path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn command_framing_handles_fragments_and_bounds_unterminated_input() {
        let intent = LinuxLaunchIntent::Cli(CliIntent::ToggleDictation);
        let bytes = encode_launch_intent(intent);
        for split in 1..bytes.len() {
            let fragments = (&bytes[..split]).chain(&bytes[split..]);
            assert_eq!(read_command(fragments).unwrap(), Some(intent));
        }
        assert_eq!(read_command(&bytes[..bytes.len() - 1]).unwrap(), None);
        let oversized = [b'x'; 100];
        let mut input = &oversized[..];
        assert_eq!(read_command(&mut input).unwrap(), None);
        assert_eq!(input.len(), oversized.len() - 65);
    }

    #[test]
    fn launch_intent_protocol_round_trips_every_supported_action() {
        let cases = [
            LinuxLaunchIntent::ShowMain,
            LinuxLaunchIntent::Cli(CliIntent::ToggleDictation),
            LinuxLaunchIntent::Cli(CliIntent::ToggleQa),
            LinuxLaunchIntent::Cli(CliIntent::CancelDictation),
        ];
        for intent in cases {
            assert_eq!(
                decode_launch_intent(&encode_launch_intent(intent)),
                Some(intent)
            );
        }
        assert_eq!(decode_launch_intent(b"unknown\n"), None);
    }

    #[test]
    fn launcher_args_default_to_show_main_and_preserve_core_cli_intents() {
        assert_eq!(
            LinuxLaunchIntent::from_args(&["openless"]),
            LinuxLaunchIntent::ShowMain
        );
        assert_eq!(
            LinuxLaunchIntent::from_args(&["openless", "--toggle-dictation"]),
            LinuxLaunchIntent::Cli(CliIntent::ToggleDictation)
        );
    }

    #[test]
    fn second_guard_is_rejected_until_the_first_is_dropped() {
        let root = std::env::temp_dir().join(format!(
            "openless-linux-single-instance-{}",
            std::process::id()
        ));
        let path = root.join("openless.lock");
        let first = SingleInstanceGuard::acquire(&path).unwrap().unwrap();
        assert!(SingleInstanceGuard::acquire(&path).unwrap().is_none());
        drop(first);
        assert!(SingleInstanceGuard::acquire(&path).unwrap().is_some());
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn secondary_instance_forwards_intent_to_primary_queue() {
        let root = std::env::temp_dir().join(format!(
            "openless-linux-intent-forwarding-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let lock = root.join("openless.lock");
        let socket = root.join("openless.sock");
        let primary = match SingleInstanceBroker::acquire_or_forward(
            &lock,
            &socket,
            LinuxLaunchIntent::ShowMain,
        )
        .unwrap()
        {
            SingleInstanceRole::Primary(primary) => primary,
            SingleInstanceRole::Forwarded => panic!("first instance must become primary"),
        };
        assert!(matches!(
            SingleInstanceBroker::acquire_or_forward(
                &lock,
                &socket,
                LinuxLaunchIntent::Cli(CliIntent::ToggleQa),
            )
            .unwrap(),
            SingleInstanceRole::Forwarded
        ));

        let mut received = Vec::new();
        for _ in 0..40 {
            primary.drain(|intent| received.push(intent));
            if !received.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(received, vec![LinuxLaunchIntent::Cli(CliIntent::ToggleQa)]);
        assert_eq!(primary.take_error(), None);
        drop(primary);
        let _ = std::fs::remove_dir_all(root);
    }
}

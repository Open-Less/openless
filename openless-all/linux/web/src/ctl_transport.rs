//! Bounded, same-user local control transport; independent of any GUI toolkit.
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

pub const MAX_CLIENTS: usize = 32;
pub const MAX_REQUEST_BYTES: usize = 64 * 1024;

fn denied(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

pub struct SocketLease {
    path: PathBuf,
    dev: u64,
    ino: u64,
    _lock: File,
}
impl SocketLease {
    pub fn cleanup(&self) {
        if fs::symlink_metadata(&self.path)
            .is_ok_and(|m| m.file_type().is_socket() && m.dev() == self.dev && m.ino() == self.ino)
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}
impl Drop for SocketLease {
    fn drop(&mut self) {
        self.cleanup();
    }
}

/// A saturated old listener must not block a new instance during stale checks.
pub(crate) fn socket_is_active(path: &Path) -> io::Result<bool> {
    let bytes = path.as_os_str().as_bytes();
    let mut address = unsafe { std::mem::zeroed::<libc::sockaddr_un>() };
    if bytes.len() >= address.sun_path.len() || bytes.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid control socket path",
        ));
    }
    address.sun_family = libc::AF_UNIX as _;
    for (out, byte) in address.sun_path.iter_mut().zip(bytes) {
        *out = *byte as _;
    }
    let fd = unsafe {
        libc::socket(
            libc::AF_UNIX,
            libc::SOCK_STREAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            0,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let size = (std::mem::size_of::<libc::sa_family_t>() + bytes.len() + 1) as libc::socklen_t;
    if unsafe {
        libc::connect(
            fd.as_raw_fd(),
            (&address as *const libc::sockaddr_un).cast(),
            size,
        )
    } == 0
    {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ECONNREFUSED) => Ok(false),
        Some(libc::EINPROGRESS | libc::EAGAIN | libc::EALREADY) => Ok(true),
        _ => Err(error),
    }
}

pub fn bind(path: &Path) -> io::Result<(UnixListener, Arc<SocketLease>)> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| denied("Control socket requires a private parent directory"))?;
    match DirBuilder::new().mode(0o700).create(parent) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    let uid = unsafe { libc::geteuid() };
    let metadata = fs::symlink_metadata(parent)?;
    if !metadata.is_dir() || metadata.uid() != uid || metadata.mode() & 0o077 != 0 {
        return Err(denied("Control socket directory must be owned by this user, private (0700), and not a symlink"));
    }
    let name = path
        .file_name()
        .ok_or_else(|| denied("Control socket filename is missing"))?;
    let mut lock_name = name.to_os_string();
    lock_name.push(".lock");
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(parent.join(lock_name))?;
    let metadata = lock.metadata()?;
    if !metadata.is_file() || metadata.uid() != uid || metadata.mode() & 0o077 != 0 {
        return Err(denied(
            "Control socket lock is not private or not owned by this user",
        ));
    }
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            "Control socket is owned by another instance",
        ));
    }
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if !metadata.file_type().is_socket() || metadata.uid() != uid {
                return Err(denied(
                    "Refusing to replace a non-socket, symlink, or foreign control path",
                ));
            }
            if socket_is_active(path)? {
                return Err(io::Error::new(
                    io::ErrorKind::AddrInUse,
                    "Control socket is active",
                ));
            }
            fs::remove_file(path)?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let listener = UnixListener::bind(path)?;
    let metadata = fs::symlink_metadata(path)?;
    let lease = Arc::new(SocketLease {
        path: path.to_owned(),
        dev: metadata.dev(),
        ino: metadata.ino(),
        _lock: lock,
    });
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok((listener, lease))
}

pub fn same_user(stream: &UnixStream) -> io::Result<()> {
    let mut cred = std::mem::MaybeUninit::<libc::ucred>::uninit();
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    if unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            cred.as_mut_ptr().cast(),
            &mut len,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    if len as usize != std::mem::size_of::<libc::ucred>() {
        return Err(denied("Invalid control peer credentials"));
    }
    if unsafe { cred.assume_init().uid } != unsafe { libc::geteuid() } {
        return Err(denied("Control peer belongs to another user"));
    }
    Ok(())
}

pub struct ClientPermit(Arc<AtomicUsize>);
impl ClientPermit {
    pub fn acquire(count: &Arc<AtomicUsize>) -> Option<Self> {
        let mut current = count.load(Ordering::Acquire);
        loop {
            if current >= MAX_CLIENTS {
                return None;
            }
            match count.compare_exchange_weak(
                current,
                current + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Some(Self(count.clone())),
                Err(actual) => current = actual,
            }
        }
    }
}
impl Drop for ClientPermit {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

pub fn read_request(stream: &mut UnixStream, budget: Duration) -> io::Result<String> {
    read_line(stream, budget, MAX_REQUEST_BYTES)
}

pub fn read_response(stream: &mut UnixStream, budget: Duration) -> io::Result<String> {
    read_line(stream, budget, 4 * 1024 * 1024)
}

fn read_line(stream: &mut UnixStream, budget: Duration, limit: usize) -> io::Result<String> {
    let deadline = Instant::now() + budget;
    let mut bytes = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Control request deadline exceeded",
            ));
        }
        stream.set_read_timeout(Some(remaining))?;
        let mut buffer = [0; 4096];
        let allowed = buffer.len().min(limit + 1 - bytes.len());
        let count = match stream.read(&mut buffer[..allowed]) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "Control request must end with a newline",
            ));
        }
        let end = buffer[..count]
            .iter()
            .position(|b| *b == b'\n')
            .map(|i| i + 1);
        bytes.extend_from_slice(&buffer[..end.unwrap_or(count)]);
        if bytes.len() > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Control message exceeds its byte limit",
            ));
        }
        if end.is_some() {
            return String::from_utf8(bytes).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidData, "Control request must be UTF-8")
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::fs::symlink;
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            Self(std::env::temp_dir().join(format!(
                "openless-ctl-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            )))
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn private_socket_permissions_lock_and_owned_cleanup() {
        let temp = Temp::new();
        let path = temp.0.join("control.sock");
        let (listener, lease) = bind(&path).unwrap();
        assert_eq!(fs::metadata(&temp.0).unwrap().mode() & 0o777, 0o700);
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        assert!(bind(&path).is_err());
        assert!(path.exists());
        let client = UnixStream::connect(&path).unwrap();
        let (server, _) = listener.accept().unwrap();
        same_user(&client).unwrap();
        same_user(&server).unwrap();
        drop(listener);
        drop(lease);
        assert!(!path.exists());
    }
    #[test]
    fn refuses_symlinks_files_public_dirs_and_preserves_active_sockets() {
        let temp = Temp::new();
        fs::create_dir(&temp.0).unwrap();
        fs::set_permissions(&temp.0, fs::Permissions::from_mode(0o700)).unwrap();
        let path = temp.0.join("control.sock");
        fs::write(&path, b"keep").unwrap();
        assert!(bind(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"keep");
        fs::remove_file(&path).unwrap();
        symlink("missing", &path).unwrap();
        assert!(bind(&path).is_err());
        assert!(fs::symlink_metadata(&path)
            .unwrap()
            .file_type()
            .is_symlink());
        fs::remove_file(&path).unwrap();
        let active = UnixListener::bind(&path).unwrap();
        assert!(bind(&path).is_err());
        assert!(path.exists());
        drop(active);
        fs::remove_file(&path).unwrap();
        fs::set_permissions(&temp.0, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(bind(&path).is_err());
    }
    #[test]
    fn stale_socket_recovers_but_cleanup_never_deletes_replacement() {
        // A parallel test's fork can keep the listener alive until exec even
        // after we drop it. Isolate the stale-socket lifecycle from those forks.
        const CHILD: &str = "OPENLESS_TEST_STALE_SOCKET_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "ctl::transport::tests::stale_socket_recovers_but_cleanup_never_deletes_replacement",
                ])
                .env(CHILD, "1")
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        let temp = Temp::new();
        fs::create_dir(&temp.0).unwrap();
        fs::set_permissions(&temp.0, fs::Permissions::from_mode(0o700)).unwrap();
        let path = temp.0.join("control.sock");
        drop(UnixListener::bind(&path).unwrap());
        let (listener, lease) = bind(&path).unwrap();
        fs::remove_file(&path).unwrap();
        fs::write(&path, b"replacement").unwrap();
        drop(listener);
        drop(lease);
        assert_eq!(fs::read(&path).unwrap(), b"replacement");
    }
    #[test]
    fn rejects_symlinked_parent_and_lock() {
        let temp = Temp::new();
        fs::create_dir(&temp.0).unwrap();
        fs::set_permissions(&temp.0, fs::Permissions::from_mode(0o700)).unwrap();
        let alias = temp.0.join("alias");
        symlink(&temp.0, &alias).unwrap();
        assert!(bind(&alias.join("control.sock")).is_err());
        symlink("missing", temp.0.join("control.sock.lock")).unwrap();
        assert!(bind(&temp.0.join("control.sock")).is_err());
    }
    #[test]
    fn request_limits_utf8_deadline_and_connection_slots() {
        let (mut a, mut b) = UnixStream::pair().unwrap();
        b.write_all(b"{\"cmd\":\"status\"}\n").unwrap();
        assert_eq!(
            read_request(&mut a, Duration::from_secs(1)).unwrap(),
            "{\"cmd\":\"status\"}\n"
        );
        let (mut a, mut b) = UnixStream::pair().unwrap();
        let writer = std::thread::spawn(move || {
            let _ = b.write_all(&vec![b'x'; MAX_REQUEST_BYTES + 1]);
        });
        assert!(read_request(&mut a, Duration::from_secs(1)).is_err());
        drop(a);
        writer.join().unwrap();
        let (mut a, mut b) = UnixStream::pair().unwrap();
        b.write_all(&[255, b'\n']).unwrap();
        assert!(read_request(&mut a, Duration::from_secs(1)).is_err());
        let (mut a, _b) = UnixStream::pair().unwrap();
        let start = Instant::now();
        assert!(read_request(&mut a, Duration::from_millis(30)).is_err());
        assert!(start.elapsed() < Duration::from_secs(1));
        let count = Arc::new(AtomicUsize::new(0));
        let permits = (0..MAX_CLIENTS)
            .map(|_| ClientPermit::acquire(&count).unwrap())
            .collect::<Vec<_>>();
        assert!(ClientPermit::acquire(&count).is_none());
        drop(permits);
        assert_eq!(count.load(Ordering::Acquire), 0);
    }
}

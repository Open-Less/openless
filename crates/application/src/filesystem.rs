//! Host-implemented filesystem handles. No native object or descriptor escapes
//! these contracts; dropping a handle must release its resources and locks.
use std::ffi::OsString;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

pub trait FileHandle: Read + Write + Seek + Send + Sync + std::fmt::Debug {
    fn metadata(&self) -> io::Result<Metadata>;
    fn sync_all(&self) -> io::Result<()>;
    fn sync_data(&self) -> io::Result<()>;
    fn set_len(&self, len: u64) -> io::Result<()>;
    fn lock(&self) -> io::Result<()>;
    /// Contention must be reported as WouldBlock; dropping the handle releases the lock.
    fn try_lock(&self) -> io::Result<()>;
    /// Acquire a shared, nonblocking reader lease, exclusive against maintenance.
    fn try_lock_shared(&self) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[derive(Debug)]
pub struct File(Box<dyn FileHandle>);
impl File {
    pub fn new(handle: impl FileHandle + 'static) -> Self {
        Self(Box::new(handle))
    }
    pub fn metadata(&self) -> io::Result<Metadata> {
        self.0.metadata()
    }
    pub fn sync_all(&self) -> io::Result<()> {
        self.0.sync_all()
    }
    pub fn sync_data(&self) -> io::Result<()> {
        self.0.sync_data()
    }
    pub fn set_len(&self, len: u64) -> io::Result<()> {
        self.0.set_len(len)
    }
    pub fn lock(&self) -> io::Result<()> {
        self.0.lock()
    }
    pub fn try_lock_shared(&self) -> io::Result<()> {
        self.0.try_lock_shared()
    }
    pub fn try_lock(&self) -> io::Result<()> {
        self.0.try_lock()
    }
}
impl Read for File {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.0.read(bytes)
    }
}
impl Write for File {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
impl Seek for File {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.0.seek(position)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileType {
    File,
    Directory,
    Symlink,
    Other,
}
impl FileType {
    pub fn is_file(&self) -> bool {
        *self == Self::File
    }
    pub fn is_dir(&self) -> bool {
        *self == Self::Directory
    }
    pub fn is_symlink(&self) -> bool {
        *self == Self::Symlink
    }
}

/// Immutable data, not a native metadata handle. Timestamp errors are retained
/// without keeping any native object alive.
#[derive(Clone, Debug)]
pub struct Metadata {
    pub kind: FileType,
    pub length: u64,
    pub modified_time: Result<SystemTime, io::ErrorKind>,
}
impl Metadata {
    pub fn is_file(&self) -> bool {
        self.kind.is_file()
    }
    pub fn is_dir(&self) -> bool {
        self.kind.is_dir()
    }
    pub fn file_type(&self) -> FileType {
        self.kind
    }
    pub fn len(&self) -> u64 {
        self.length
    }
    pub fn is_empty(&self) -> bool {
        self.length == 0
    }
    pub fn modified(&self) -> io::Result<SystemTime> {
        self.modified_time.map_err(Into::into)
    }
}

/// Directory traversal and follow-link metadata queries stay with the Host.
pub trait DirectoryEntry: Send + Sync + std::fmt::Debug {
    fn path(&self) -> PathBuf;
    fn file_name(&self) -> OsString;
    fn metadata(&self) -> io::Result<Metadata>;
    fn file_type(&self) -> io::Result<FileType>;
}
#[derive(Debug)]
pub struct DirEntry(Box<dyn DirectoryEntry>);
impl DirEntry {
    pub fn new(entry: impl DirectoryEntry + 'static) -> Self {
        Self(Box::new(entry))
    }
    pub fn path(&self) -> PathBuf {
        self.0.path()
    }
    pub fn file_name(&self) -> OsString {
        self.0.file_name()
    }
    pub fn metadata(&self) -> io::Result<Metadata> {
        self.0.metadata()
    }
    pub fn file_type(&self) -> io::Result<FileType> {
        self.0.file_type()
    }
}
pub type ReadDir = Box<dyn Iterator<Item = io::Result<DirEntry>> + Send>;

/// Ordinary data, not a native OpenOptions builder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenOptions {
    pub read: bool,
    pub write: bool,
    pub append: bool,
    pub create: bool,
    pub create_new: bool,
    pub truncate: bool,
}

/// Host-owned blocking filesystem. Core retains publication, recovery and E2EE policy.
/// Implementations must preserve create-new exclusivity, atomic same-volume rename,
/// owner-only Unix secrets, and the host's directory durability semantics.
pub trait FileSystemPort: Send + Sync {
    fn open(&self, path: &Path, options: &OpenOptions) -> std::io::Result<File>;
    fn read_dir(&self, path: &Path) -> std::io::Result<ReadDir>;
    fn symlink_metadata(&self, path: &Path) -> std::io::Result<Metadata>;
    /// Only immutable system aliases may stand in for a physical directory.
    fn is_system_directory_alias(&self, _path: &Path) -> std::io::Result<bool> {
        Ok(false)
    }
    fn create_dir_all(&self, path: &Path) -> std::io::Result<()>;
    fn create_dir(&self, path: &Path) -> std::io::Result<()>;
    fn remove_dir(&self, path: &Path) -> std::io::Result<()>;
    fn remove_dir_all(&self, path: &Path) -> std::io::Result<()>;
    fn hard_link(&self, from: &Path, to: &Path) -> std::io::Result<()>;
    fn copy(&self, from: &Path, to: &Path) -> std::io::Result<u64>;
    /// Materialize one validated regular archive member. The Host owns native
    /// permissions and timestamps; Core owns path, size and entry-type validation.
    fn write_archive_file(
        &self,
        path: &Path,
        source: &mut dyn std::io::Read,
        mode: u32,
        modified_seconds: Option<u64>,
    ) -> std::io::Result<()>;
    fn canonicalize(&self, path: &Path) -> std::io::Result<PathBuf>;
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>>;
    fn write(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()>;
    fn create_private_file(&self, path: &Path) -> std::io::Result<File>;
    fn create_hidden_private_file(&self, path: &Path) -> std::io::Result<File>;
    fn open_file_for_sync(&self, path: &Path) -> std::io::Result<File>;
    fn create_private_directory(&self, path: &Path) -> std::io::Result<()>;
    fn set_private_directory_permissions(&self, path: &Path) -> std::io::Result<()>;
    fn set_private_file_permissions(&self, path: &Path) -> std::io::Result<()>;
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()>;
    fn sync_directory(&self, path: &Path) -> std::io::Result<()>;
    fn remove_file(&self, path: &Path) -> std::io::Result<()>;
    fn metadata(&self, path: &Path) -> std::io::Result<Metadata>;
    /// Classify native link failures without exposing errno knowledge to Core.
    fn hard_link_unsupported(&self, error: &std::io::Error) -> bool {
        matches!(
            error.kind(),
            std::io::ErrorKind::Unsupported | std::io::ErrorKind::PermissionDenied
        )
    }
    /// Publish already-flushed bytes by atomic rename. The caller must treat a
    /// subsequent directory-sync failure as an unknown publication outcome.
    /// A supplied sibling temporary path keeps collision/recovery policy in Core.
    fn atomic_write(
        &self,
        temporary: &Path,
        destination: &Path,
        bytes: &[u8],
    ) -> std::io::Result<()> {
        use std::io::Write;
        let mut file = self.create_private_file(temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        self.rename(temporary, destination)
    }
    fn exists(&self, path: &Path) -> std::io::Result<bool> {
        match self.metadata(path) {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }
}

// A process has one host. A repository must never switch adapters mid-transaction.
static FILESYSTEM: OnceLock<Arc<dyn FileSystemPort>> = OnceLock::new();

pub fn install(port: Arc<dyn FileSystemPort>) -> Result<(), Arc<dyn FileSystemPort>> {
    FILESYSTEM.set(port)
}

pub fn installed() -> io::Result<&'static dyn FileSystemPort> {
    FILESYSTEM.get().map(Arc::as_ref).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotConnected,
            "host filesystem port is not installed",
        )
    })
}

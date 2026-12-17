//! Host-implemented filesystem handles. No native object or descriptor escapes
//! these contracts; dropping a handle must release its resources and locks.
use std::ffi::OsString;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::time::SystemTime;

pub trait FileHandle: Read + Write + Seek + Send + Sync + std::fmt::Debug {
    fn metadata(&self) -> io::Result<Metadata>;
    /// Opaque change identity for a sandbox installation; unsupported ports always reverify.
    fn installation_stamp(&self) -> Option<[u64; 7]> {
        None
    }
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
    pub(crate) fn installation_stamp(&self) -> Option<[u64; 7]> {
        self.0.installation_stamp()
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

//! Native filesystem adapter. No publication/recovery policy belongs here.
use openless_application::filesystem::{self as port, FileHandle, FileSystemPort};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::Arc,
};

pub struct LocalFileSystem;

#[cfg(feature = "test-support")]
pub fn supports_symlinks() -> bool {
    cfg!(unix)
}
#[cfg(feature = "test-support")]
pub fn symlink(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(from, to)
    }
    #[cfg(not(unix))]
    {
        let _ = (from, to);
        Err(io::ErrorKind::Unsupported.into())
    }
}

fn private_file_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}

fn private_permissions(path: &Path, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
        Ok(())
    }
}
fn file_type(kind: fs::FileType) -> port::FileType {
    if kind.is_file() {
        port::FileType::File
    } else if kind.is_dir() {
        port::FileType::Directory
    } else if kind.is_symlink() {
        port::FileType::Symlink
    } else {
        port::FileType::Other
    }
}
fn metadata(value: fs::Metadata) -> port::Metadata {
    port::Metadata {
        kind: file_type(value.file_type()),
        length: value.len(),
        modified_time: value.modified().map_err(|e| e.kind()),
    }
}
#[derive(Debug)]
struct NativeFile(File);
impl Read for NativeFile {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.0.read(bytes)
    }
}
impl Write for NativeFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
impl Seek for NativeFile {
    fn seek(&mut self, offset: SeekFrom) -> io::Result<u64> {
        self.0.seek(offset)
    }
}
impl FileHandle for NativeFile {
    fn metadata(&self) -> io::Result<port::Metadata> {
        self.0.metadata().map(metadata)
    }
    fn sync_all(&self) -> io::Result<()> {
        self.0.sync_all()
    }
    fn sync_data(&self) -> io::Result<()> {
        self.0.sync_data()
    }
    fn set_len(&self, len: u64) -> io::Result<()> {
        self.0.set_len(len)
    }
    fn lock(&self) -> io::Result<()> {
        self.0.lock()
    }
    fn try_lock_shared(&self) -> io::Result<()> {
        self.0.try_lock_shared().map_err(|error| match error {
            std::fs::TryLockError::WouldBlock => io::ErrorKind::WouldBlock.into(),
            std::fs::TryLockError::Error(error) => error,
        })
    }
    fn try_lock(&self) -> io::Result<()> {
        self.0.try_lock().map_err(|error| match error {
            std::fs::TryLockError::WouldBlock => io::ErrorKind::WouldBlock.into(),
            std::fs::TryLockError::Error(error) => error,
        })
    }
}
fn handle(file: File) -> port::File {
    port::File::new(NativeFile(file))
}
#[derive(Debug)]
struct NativeEntry(fs::DirEntry);
impl port::DirectoryEntry for NativeEntry {
    fn path(&self) -> std::path::PathBuf {
        self.0.path()
    }
    fn file_name(&self) -> std::ffi::OsString {
        self.0.file_name()
    }
    fn metadata(&self) -> io::Result<port::Metadata> {
        self.0.metadata().map(metadata)
    }
    fn file_type(&self) -> io::Result<port::FileType> {
        self.0.file_type().map(file_type)
    }
}

impl FileSystemPort for LocalFileSystem {
    fn open(&self, path: &Path, options: &port::OpenOptions) -> io::Result<port::File> {
        OpenOptions::new()
            .read(options.read)
            .write(options.write)
            .append(options.append)
            .create(options.create)
            .create_new(options.create_new)
            .truncate(options.truncate)
            .open(path)
            .map(handle)
    }
    fn read_dir(&self, path: &Path) -> io::Result<port::ReadDir> {
        Ok(Box::new(fs::read_dir(path)?.map(|entry| {
            entry.map(|entry| port::DirEntry::new(NativeEntry(entry)))
        })))
    }
    fn symlink_metadata(&self, path: &Path) -> io::Result<port::Metadata> {
        let value = fs::symlink_metadata(path)?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if value.file_attributes() & 0x400 != 0 {
                return Ok(port::Metadata { kind: port::FileType::Symlink, ..metadata(value) });
            }
        }
        Ok(metadata(value))
    }
    #[cfg(target_os = "macos")]
    fn is_system_directory_alias(&self, path: &Path) -> io::Result<bool> {
        Ok(path == Path::new("/var") && fs::canonicalize(path)? == Path::new("/private/var"))
    }
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        fs::create_dir_all(path)
    }
    fn create_dir(&self, path: &Path) -> io::Result<()> {
        fs::create_dir(path)
    }
    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        fs::remove_dir(path)
    }
    fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
        fs::remove_dir_all(path)
    }
    fn hard_link(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::hard_link(from, to)
    }
    fn hard_link_unsupported(&self, error: &io::Error) -> bool {
        matches!(
            error.kind(),
            io::ErrorKind::Unsupported | io::ErrorKind::PermissionDenied
        ) || matches!(error.raw_os_error(), Some(1) | Some(95))
    }
    fn copy(&self, from: &Path, to: &Path) -> io::Result<u64> {
        fs::copy(from, to)
    }
    fn write_archive_file(
        &self,
        path: &Path,
        source: &mut dyn Read,
        mode: u32,
        modified_seconds: Option<u64>,
    ) -> io::Result<()> {
        // Extraction uses a fresh staging tree. Never follow an attacker-created
        // final-component symlink or truncate an unexpected existing entry.
        let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
        io::copy(source, &mut file)?;
        // Match tar's default regular-file extraction: epoch zero becomes one,
        // access/modified times are equal, special permission bits are stripped.
        if let Some(seconds) = modified_seconds {
            let seconds = seconds.max(1) as i64;
            let epoch = std::time::SystemTime::UNIX_EPOCH;
            let delta = std::time::Duration::from_secs(seconds.unsigned_abs());
            let time = if seconds < 0 {
                epoch.checked_sub(delta)
            } else {
                epoch.checked_add(delta)
            }
            .ok_or(io::ErrorKind::InvalidInput)?;
            file.set_times(fs::FileTimes::new().set_accessed(time).set_modified(time))?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(mode & 0o777))?;
        }
        #[cfg(windows)]
        {
            if mode & 0o200 == 0 {
                let mut permissions = file.metadata()?.permissions();
                permissions.set_readonly(true);
                file.set_permissions(permissions)?;
            }
        }
        #[cfg(not(any(unix, windows)))]
        let _ = mode;
        Ok(())
    }
    fn canonicalize(&self, path: &Path) -> io::Result<std::path::PathBuf> {
        fs::canonicalize(path)
    }
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(path)
    }
    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        fs::write(path, bytes)
    }
    fn create_private_file(&self, path: &Path) -> io::Result<port::File> {
        private_file_options().open(path).map(handle)
    }
    /// Create an exclusive private file with the host's hidden attribute.
    /// On Unix the caller supplies the dot-prefixed leaf.
    fn create_hidden_private_file(&self, path: &Path) -> io::Result<port::File> {
        let options = &mut private_file_options();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
            options.attributes(FILE_ATTRIBUTE_HIDDEN);
        }
        options.open(path).map(handle)
    }
    fn open_file_for_sync(&self, path: &Path) -> io::Result<port::File> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        options.write(true);
        options.open(path).map(handle)
    }
    fn create_private_directory(&self, path: &Path) -> io::Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(path)?;
        }
        #[cfg(not(unix))]
        fs::create_dir_all(path)?;
        self.set_private_directory_permissions(path)
    }
    fn set_private_directory_permissions(&self, path: &Path) -> io::Result<()> {
        private_permissions(path, 0o700)
    }
    fn set_private_file_permissions(&self, path: &Path) -> io::Result<()> {
        private_permissions(path, 0o600)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }
    fn sync_directory(&self, path: &Path) -> io::Result<()> {
        #[cfg(unix)]
        {
            File::open(path)?.sync_all()
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            Ok(())
        }
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }
    fn metadata(&self, path: &Path) -> io::Result<port::Metadata> {
        fs::metadata(path).map(metadata)
    }
    fn exists(&self, path: &Path) -> io::Result<bool> {
        path.try_exists()
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn only_the_system_var_alias_is_trusted() {
    let fs = LocalFileSystem;
    assert!(fs.is_system_directory_alias(Path::new("/var")).unwrap());
    assert!(!fs.is_system_directory_alias(Path::new("/var/folders")).unwrap());
    assert!(!fs.is_system_directory_alias(Path::new("/tmp/var")).unwrap());
}

#[cfg(test)]
#[test]
fn hidden_creation_is_explicit_and_never_overwrites_an_existing_file() {
    let dir = std::env::temp_dir().join(format!("openless-hidden-file-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let hidden = dir.join(".attachment");
    let ordinary = dir.join(".copy2.png");
    drop(LocalFileSystem.create_hidden_private_file(&hidden).unwrap());
    drop(LocalFileSystem.create_private_file(&ordinary).unwrap());
    assert!(LocalFileSystem.create_hidden_private_file(&ordinary).is_err());
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        assert_ne!(fs::metadata(&hidden).unwrap().file_attributes() & 2, 0);
        assert_eq!(fs::metadata(&ordinary).unwrap().file_attributes() & 2, 0);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&hidden).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(test, unix))]
#[test]
fn persisted_secrets_are_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let directory = std::env::temp_dir().join(format!("openless-private-{}", std::process::id()));
    let fs = LocalFileSystem;
    fs.create_private_directory(&directory).unwrap();
    let path = directory.join("secret");
    let _ = fs.remove_file(&path);
    fs.create_private_file(&path).unwrap();
    assert_eq!(
        std::fs::metadata(&directory).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    fs.remove_file(&path).unwrap();
    std::fs::remove_dir(directory).unwrap();
}

#[cfg(test)]
#[test]
fn archive_stream_preserves_contents_and_legacy_timestamp_normalization() {
    let directory =
        std::env::temp_dir().join(format!("openless-archive-port-{}", std::process::id()));
    let fs = LocalFileSystem;
    fs.create_dir_all(&directory).unwrap();
    let path = directory.join("entry");
    fs.write_archive_file(&path, &mut io::Cursor::new(b"model"), 0o4751, Some(0))
        .unwrap();
    assert_eq!(fs.read(&path).unwrap(), b"model");
    assert_eq!(
        fs.write_archive_file(&path, &mut io::Cursor::new(b"replacement"), 0o600, None)
            .unwrap_err()
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs.read(&path).unwrap(), b"model");
    assert_eq!(
        fs.metadata(&path).unwrap().modified().unwrap(),
        std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1)
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o7777,
            0o751
        );
    }
    fs.remove_file(&path).unwrap();
    fs.remove_dir(&directory).unwrap();
}

/// Never replace an adapter underneath in-flight work.
pub fn install() {
    let _ = port::install(Arc::new(LocalFileSystem));
}

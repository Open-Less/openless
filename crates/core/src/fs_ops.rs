//! Filesystem dispatch only. Native implementations belong to the host.
pub use openless_application::filesystem::{File, Metadata, ReadDir};
use openless_application::filesystem::{self as port, FileSystemPort};
use std::{io, path::Path};

#[cfg(test)]
pub(crate) use openless_adapters_storage::filesystem as test_adapter;

fn filesystem() -> io::Result<&'static dyn FileSystemPort> {
    #[cfg(test)]
    if port::installed().is_err() {
        test_adapter::install();
    }
    port::installed()
}

pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    filesystem()?.read(path.as_ref())
}
pub fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    filesystem()?.write(path.as_ref(), bytes.as_ref())
}
/// Publish through a supplied sibling temporary path. The caller owns cleanup
/// and must sync the parent directory separately after successful publication.
pub fn atomic_write(temporary: &Path, destination: &Path, bytes: &[u8]) -> io::Result<()> {
    filesystem()?.atomic_write(temporary, destination, bytes)
}
pub fn create_private_file(path: &Path) -> io::Result<File> {
    filesystem()?.create_private_file(path)
}
pub fn create_hidden_private_file(path: &Path) -> io::Result<File> {
    filesystem()?.create_hidden_private_file(path)
}
pub fn open_file_for_sync(path: &Path) -> io::Result<File> {
    filesystem()?.open_file_for_sync(path)
}
pub fn create_private_directory(path: impl AsRef<Path>) -> io::Result<()> {
    filesystem()?.create_private_directory(path.as_ref())
}
pub fn set_private_directory_permissions(path: &Path) -> io::Result<()> {
    filesystem()?.set_private_directory_permissions(path)
}
pub fn set_private_file_permissions(path: &Path) -> io::Result<()> {
    filesystem()?.set_private_file_permissions(path)
}
pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    filesystem()?.rename(from.as_ref(), to.as_ref())
}
pub fn sync_directory(path: &Path) -> io::Result<()> {
    filesystem()?.sync_directory(path)
}
pub fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
    filesystem()?.remove_file(path.as_ref())
}
pub fn metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
    filesystem()?.metadata(path.as_ref())
}
pub fn exists(path: impl AsRef<Path>) -> io::Result<bool> {
    filesystem()?.exists(path.as_ref())
}
pub fn is_file(path: impl AsRef<Path>) -> bool {
    metadata(path).is_ok_and(|metadata| metadata.is_file())
}
pub fn is_dir(path: impl AsRef<Path>) -> bool {
    metadata(path).is_ok_and(|metadata| metadata.is_dir())
}

pub fn hard_link_unsupported(error: &io::Error) -> bool {
    filesystem().is_ok_and(|fs| fs.hard_link_unsupported(error))
}

pub fn open_file(path: impl AsRef<Path>) -> io::Result<File> {
    OpenOptions::new().read(true).open(path)
}
pub fn create_file(path: impl AsRef<Path>) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
}
pub fn read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
    // Never attach FromUtf8Error: its Debug representation retains file bytes,
    // which may contain credentials. Match std's data-free decoding error.
    String::from_utf8(read(path)?).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "stream did not contain valid UTF-8",
        )
    })
}
pub fn read_dir(path: impl AsRef<Path>) -> io::Result<ReadDir> {
    filesystem()?.read_dir(path.as_ref())
}
pub fn is_system_directory_alias(path: &Path) -> io::Result<bool> {
    filesystem()?.is_system_directory_alias(path)
}
pub fn symlink_metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
    filesystem()?.symlink_metadata(path.as_ref())
}
pub fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    filesystem()?.create_dir_all(path.as_ref())
}
pub fn create_dir(path: impl AsRef<Path>) -> io::Result<()> {
    filesystem()?.create_dir(path.as_ref())
}
pub fn remove_dir(path: impl AsRef<Path>) -> io::Result<()> {
    filesystem()?.remove_dir(path.as_ref())
}
pub fn remove_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    filesystem()?.remove_dir_all(path.as_ref())
}
pub fn hard_link(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    filesystem()?.hard_link(from.as_ref(), to.as_ref())
}
pub fn copy(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<u64> {
    filesystem()?.copy(from.as_ref(), to.as_ref())
}
pub fn write_archive_file(
    path: &Path,
    source: &mut dyn io::Read,
    mode: u32,
    modified_seconds: Option<u64>,
) -> io::Result<()> {
    filesystem()?.write_archive_file(path, source, mode, modified_seconds)
}
pub fn canonicalize(path: impl AsRef<Path>) -> io::Result<std::path::PathBuf> {
    filesystem()?.canonicalize(path.as_ref())
}

/// Platform-neutral option builder; only the injected host opens the handle.
#[derive(Debug, Clone)]
pub struct OpenOptions(port::OpenOptions);
impl Default for OpenOptions {
    fn default() -> Self {
        Self::new()
    }
}
impl OpenOptions {
    pub fn new() -> Self {
        Self(port::OpenOptions::default())
    }
    pub fn read(&mut self, value: bool) -> &mut Self {
        self.0.read = value;
        self
    }
    pub fn write(&mut self, value: bool) -> &mut Self {
        self.0.write = value;
        self
    }
    pub fn append(&mut self, value: bool) -> &mut Self {
        self.0.append = value;
        self
    }
    pub fn create(&mut self, value: bool) -> &mut Self {
        self.0.create = value;
        self
    }
    pub fn create_new(&mut self, value: bool) -> &mut Self {
        self.0.create_new = value;
        self
    }
    pub fn truncate(&mut self, value: bool) -> &mut Self {
        self.0.truncate = value;
        self
    }
    pub fn open(&self, path: impl AsRef<Path>) -> io::Result<File> {
        filesystem()?.open(path.as_ref(), &self.0)
    }
}

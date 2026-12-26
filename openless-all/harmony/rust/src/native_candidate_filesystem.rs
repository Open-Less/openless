//! Read-only filesystem port for the pinned native candidate Core.
//! Candidate resource loading only needs trusted installed files. Mutations stay unavailable.
use native_candidate_core::{filesystem as candidate_fs, fs_ops, ports::FileSystemPort};
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

struct CandidateFileSystem;

fn unavailable<T>() -> io::Result<T> {
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        "candidate filesystem is read-only",
    ))
}

fn metadata(value: std::fs::Metadata) -> candidate_fs::Metadata {
    let kind = value.file_type();
    candidate_fs::Metadata {
        kind: if kind.is_file() {
            candidate_fs::FileType::File
        } else if kind.is_dir() {
            candidate_fs::FileType::Directory
        } else if kind.is_symlink() {
            candidate_fs::FileType::Symlink
        } else {
            candidate_fs::FileType::Other
        },
        length: value.len(),
        modified_time: value.modified().map_err(|error| error.kind()),
    }
}

impl FileSystemPort for CandidateFileSystem {
    fn open(&self, _: &Path, _: &candidate_fs::OpenOptions) -> io::Result<candidate_fs::File> {
        unavailable()
    }
    fn read_dir(&self, _: &Path) -> io::Result<candidate_fs::ReadDir> {
        unavailable()
    }
    fn symlink_metadata(&self, path: &Path) -> io::Result<candidate_fs::Metadata> {
        std::fs::symlink_metadata(path).map(metadata)
    }
    fn create_dir_all(&self, _: &Path) -> io::Result<()> {
        unavailable()
    }
    fn create_dir(&self, _: &Path) -> io::Result<()> {
        unavailable()
    }
    fn remove_dir(&self, _: &Path) -> io::Result<()> {
        unavailable()
    }
    fn remove_dir_all(&self, _: &Path) -> io::Result<()> {
        unavailable()
    }
    fn hard_link(&self, _: &Path, _: &Path) -> io::Result<()> {
        unavailable()
    }
    fn copy(&self, _: &Path, _: &Path) -> io::Result<u64> {
        unavailable()
    }
    fn write_archive_file(
        &self,
        _: &Path,
        _: &mut dyn io::Read,
        _: u32,
        _: Option<u64>,
    ) -> io::Result<()> {
        unavailable()
    }
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        std::fs::canonicalize(path)
    }
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }
    fn write(&self, _: &Path, _: &[u8]) -> io::Result<()> {
        unavailable()
    }
    fn create_private_file(&self, _: &Path) -> io::Result<candidate_fs::File> {
        unavailable()
    }
    fn open_file_for_sync(&self, _: &Path) -> io::Result<candidate_fs::File> {
        unavailable()
    }
    fn create_private_directory(&self, _: &Path) -> io::Result<()> {
        unavailable()
    }
    fn set_private_directory_permissions(&self, _: &Path) -> io::Result<()> {
        unavailable()
    }
    fn set_private_file_permissions(&self, _: &Path) -> io::Result<()> {
        unavailable()
    }
    fn rename(&self, _: &Path, _: &Path) -> io::Result<()> {
        unavailable()
    }
    fn sync_directory(&self, _: &Path) -> io::Result<()> {
        unavailable()
    }
    fn remove_file(&self, _: &Path) -> io::Result<()> {
        unavailable()
    }
    fn metadata(&self, path: &Path) -> io::Result<candidate_fs::Metadata> {
        std::fs::metadata(path).map(metadata)
    }
}

pub fn install() {
    let _ = fs_ops::install(Arc::new(CandidateFileSystem));
}

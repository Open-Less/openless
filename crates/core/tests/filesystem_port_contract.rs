use openless_application::filesystem::FileSystemPort;
use openless_adapters_storage::filesystem as native;

struct Directory(std::path::PathBuf);
impl Directory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("openless-fs-port-{}", uuid::Uuid::new_v4()));
        native::LocalFileSystem
            .create_private_directory(&path)
            .unwrap();
        Self(path)
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn private_creation_is_exclusive_and_atomic_publication_replaces_without_truncation() {
    let directory = Directory::new();
    let fs = native::LocalFileSystem;
    let destination = directory.0.join("secret");
    let temporary = directory.0.join("temporary");
    fs.write(&destination, b"previous").unwrap();
    fs.atomic_write(&temporary, &destination, b"replacement")
        .unwrap();
    fs.sync_directory(&directory.0).unwrap();
    assert_eq!(fs.read(&destination).unwrap(), b"replacement");
    assert!(!fs.exists(&temporary).unwrap());
    assert_eq!(
        fs.create_private_file(&destination).unwrap_err().kind(),
        std::io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs.read(&destination).unwrap(), b"replacement");
    fs.open_file_for_sync(&destination)
        .unwrap()
        .sync_all()
        .unwrap();
    fs.remove_file(&destination).unwrap();
    assert!(!fs.exists(&destination).unwrap());
}

#[test]
fn failed_rename_retains_old_destination_and_recoverable_temporary() {
    let directory = Directory::new();
    let fs = native::LocalFileSystem;
    let destination = directory.0.join("occupied-directory");
    fs.create_dir(&destination).unwrap();
    let temporary = directory.0.join("temporary");
    assert!(fs
        .atomic_write(&temporary, &destination, b"secret")
        .is_err());
    assert!(fs.metadata(&destination).unwrap().is_dir());
    assert_eq!(fs.read(&temporary).unwrap(), b"secret");
}

#[test]
fn temporary_collision_never_overwrites_either_file() {
    let directory = Directory::new();
    let fs = native::LocalFileSystem;
    let destination = directory.0.join("destination");
    let temporary = directory.0.join("temporary");
    fs.write(&destination, b"previous").unwrap();
    fs.write(&temporary, b"other-writer").unwrap();
    assert_eq!(
        fs.atomic_write(&temporary, &destination, b"replacement")
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs.read(&destination).unwrap(), b"previous");
    assert_eq!(fs.read(&temporary).unwrap(), b"other-writer");
}

#[test]
fn existence_probes_preserve_native_missing_and_non_directory_behavior() {
    let directory = Directory::new();
    let fs = native::LocalFileSystem;
    let file = directory.0.join("file");
    fs.write(&file, b"text").unwrap();
    for path in [&file, &directory.0.join("missing"), &file.join("child")] {
        assert_eq!(
            fs.exists(path).map_err(|error| error.kind()),
            path.try_exists().map_err(|error| error.kind())
        );
    }
    assert_eq!(
        openless_core::fs_ops::read_to_string(&file).unwrap(),
        "text"
    );
    fs.write(&file, b"\xffNEVER_LOG_SECRET").unwrap();
    let error = openless_core::fs_ops::read_to_string(&file).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    assert!(!format!("{error:?}").contains("NEVER_LOG_SECRET"));
    assert!(!format!("{error:?}").contains("bytes:"));
}

#[test]
fn abstract_native_handles_preserve_locks_seek_options_and_metadata_snapshots() {
    use std::io::{Read, Seek, SeekFrom, Write};
    let directory = Directory::new();
    let path = directory.0.join("handles");
    let mut first = openless_core::fs_ops::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .unwrap();
    first.write_all(b"abc").unwrap();
    first.sync_data().unwrap();
    first.lock().unwrap();
    let second = openless_core::fs_ops::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    assert_eq!(
        second.try_lock().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    let snapshot = first.metadata().unwrap();
    first.set_len(2).unwrap();
    assert_eq!(snapshot.len(), 3);
    assert_eq!(first.metadata().unwrap().len(), 2);
    first.seek(SeekFrom::Start(0)).unwrap();
    let mut bytes = Vec::new();
    first.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, b"ab");
    drop(first);
    second.try_lock().unwrap();
    drop(second);
    let mut append = openless_core::fs_ops::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    append.write_all(b"d").unwrap();
    append.sync_all().unwrap();
    drop(append);
    assert_eq!(native::LocalFileSystem.read(&path).unwrap(), b"abd");
    let entry = native::LocalFileSystem
        .read_dir(&directory.0)
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    assert_eq!(entry.path(), path);
    assert_eq!(entry.file_name(), "handles");
    assert!(entry.file_type().unwrap().is_file());
    assert_eq!(entry.metadata().unwrap().len(), 3);
}

#[test]
fn host_dispatch_is_stable_and_forwards_reads_metadata_and_deletes() {
    // Integration tests link the production dispatcher, with no implicit I/O fallback.
    assert_eq!(openless_core::fs_ops::metadata(std::env::temp_dir()).unwrap_err().kind(), std::io::ErrorKind::NotConnected);
    native::install();
    let directory = Directory::new();
    let path = directory.0.join("dispatch");
    openless_core::fs_ops::atomic_write(&directory.0.join("temporary"), &path, b"bytes").unwrap();
    openless_core::fs_ops::sync_directory(&directory.0).unwrap();
    assert_eq!(openless_core::fs_ops::read(&path).unwrap(), b"bytes");
    assert!(openless_core::fs_ops::exists(&path).unwrap());
    assert_eq!(openless_core::fs_ops::metadata(&path).unwrap().len(), 5);
    assert!(openless_application::filesystem::install(std::sync::Arc::new(native::LocalFileSystem)).is_err());
    openless_core::fs_ops::remove_file(&path).unwrap();
    assert!(!openless_core::fs_ops::exists(&path).unwrap());
}

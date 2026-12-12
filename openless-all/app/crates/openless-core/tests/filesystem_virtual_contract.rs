//! This binary never opens a native file. It exercises dispatch, publication
//! failures, locks and directory/metadata access against an in-memory Host.
use openless_core::{filesystem::*, fs_ops as fs, ports::FileSystemPort};
use std::{
    collections::BTreeMap,
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::SystemTime,
};

#[derive(Debug, Default)]
struct Node {
    bytes: Mutex<Vec<u8>>,
    locked: AtomicBool,
}
#[derive(Debug)]
struct MemoryFile {
    node: Arc<Node>,
    offset: u64,
    owns_lock: AtomicBool,
    fail_sync: Arc<AtomicBool>,
    events: Arc<Mutex<Vec<&'static str>>>,
}
impl Drop for MemoryFile {
    fn drop(&mut self) {
        if self.owns_lock.load(Ordering::SeqCst) {
            self.node.locked.store(false, Ordering::SeqCst);
        }
    }
}
fn snapshot(length: usize) -> Metadata {
    Metadata {
        kind: FileType::File,
        length: length as u64,
        modified_time: Ok(SystemTime::UNIX_EPOCH),
    }
}
impl Read for MemoryFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let bytes = self.node.bytes.lock().unwrap();
        let start = (self.offset as usize).min(bytes.len());
        let len = buf.len().min(bytes.len() - start);
        buf[..len].copy_from_slice(&bytes[start..start + len]);
        self.offset += len as u64;
        Ok(len)
    }
}
impl Write for MemoryFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.events.lock().unwrap().push("write");
        let mut bytes = self.node.bytes.lock().unwrap();
        let end = self.offset as usize + buf.len();
        let size = end.max(bytes.len());
        bytes.resize(size, 0);
        bytes[self.offset as usize..end].copy_from_slice(buf);
        self.offset = end as u64;
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.events.lock().unwrap().push("flush");
        Ok(())
    }
}
impl Seek for MemoryFile {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        let value = match position {
            SeekFrom::Start(value) => i128::from(value),
            SeekFrom::Current(value) => i128::from(self.offset) + i128::from(value),
            SeekFrom::End(value) => {
                self.node.bytes.lock().unwrap().len() as i128 + i128::from(value)
            }
        };
        self.offset = u64::try_from(value).map_err(|_| io::ErrorKind::InvalidInput)?;
        Ok(self.offset)
    }
}
impl FileHandle for MemoryFile {
    fn metadata(&self) -> io::Result<Metadata> {
        Ok(snapshot(self.node.bytes.lock().unwrap().len()))
    }
    fn sync_all(&self) -> io::Result<()> {
        self.events.lock().unwrap().push("sync_all");
        if self.fail_sync.load(Ordering::SeqCst) {
            Err(io::ErrorKind::StorageFull.into())
        } else {
            Ok(())
        }
    }
    fn sync_data(&self) -> io::Result<()> {
        self.events.lock().unwrap().push("sync_data");
        Ok(())
    }
    fn set_len(&self, len: u64) -> io::Result<()> {
        self.node.bytes.lock().unwrap().resize(len as usize, 0);
        Ok(())
    }
    fn lock(&self) -> io::Result<()> {
        self.try_lock()
    }
    fn try_lock(&self) -> io::Result<()> {
        self.node
            .locked
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| io::ErrorKind::WouldBlock)?;
        self.owns_lock.store(true, Ordering::SeqCst);
        Ok(())
    }
}
#[derive(Debug)]
struct Entry(PathBuf, Metadata);
impl DirectoryEntry for Entry {
    fn path(&self) -> PathBuf {
        self.0.clone()
    }
    fn file_name(&self) -> std::ffi::OsString {
        self.0.file_name().unwrap().to_owned()
    }
    fn metadata(&self) -> io::Result<Metadata> {
        Ok(self.1.clone())
    }
    fn file_type(&self) -> io::Result<FileType> {
        Ok(self.1.kind)
    }
}
#[derive(Default)]
struct MemoryFs {
    files: Mutex<BTreeMap<PathBuf, Arc<Node>>>,
    fail_sync: Arc<AtomicBool>,
    events: Arc<Mutex<Vec<&'static str>>>,
}
impl FileSystemPort for MemoryFs {
    fn open(&self, path: &Path, options: &OpenOptions) -> io::Result<File> {
        if path == Path::new("virtual/live.wav") {
            assert!(options.private && options.read && options.write && options.create_new);
        }
        let mut files = self.files.lock().unwrap();
        if options.create_new && files.contains_key(path) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        if !files.contains_key(path) && !(options.create || options.create_new) {
            return Err(io::ErrorKind::NotFound.into());
        }
        let node = files.entry(path.into()).or_default().clone();
        if options.truncate {
            node.bytes.lock().unwrap().clear();
        }
        let offset = if options.append {
            node.bytes.lock().unwrap().len() as u64
        } else {
            0
        };
        Ok(File::new(MemoryFile {
            node,
            offset,
            owns_lock: AtomicBool::new(false),
            fail_sync: self.fail_sync.clone(),
            events: self.events.clone(),
        }))
    }
    fn read_dir(&self, _: &Path) -> io::Result<ReadDir> {
        let entries: Vec<_> = self
            .files
            .lock()
            .unwrap()
            .iter()
            .map(|(path, node)| {
                Ok(DirEntry::new(Entry(
                    path.clone(),
                    snapshot(node.bytes.lock().unwrap().len()),
                )))
            })
            .collect();
        // Preserve per-entry enumeration errors rather than filtering them out.
        Ok(Box::new(entries.into_iter().chain(std::iter::once(Err(
            io::ErrorKind::PermissionDenied.into(),
        )))))
    }
    fn metadata(&self, path: &Path) -> io::Result<Metadata> {
        Ok(snapshot(self.read(path)?.len()))
    }
    fn symlink_metadata(&self, path: &Path) -> io::Result<Metadata> {
        self.metadata(path)
    }
    fn create_dir_all(&self, _: &Path) -> io::Result<()> {
        Ok(())
    }
    fn create_dir(&self, _: &Path) -> io::Result<()> {
        Ok(())
    }
    fn remove_dir(&self, _: &Path) -> io::Result<()> {
        Ok(())
    }
    fn remove_dir_all(&self, _: &Path) -> io::Result<()> {
        Ok(())
    }
    fn hard_link(&self, _: &Path, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    fn copy(&self, from: &Path, to: &Path) -> io::Result<u64> {
        let bytes = self.read(from)?;
        self.write(to, &bytes)?;
        Ok(bytes.len() as u64)
    }
    fn write_archive_file(
        &self,
        path: &Path,
        source: &mut dyn Read,
        _: u32,
        _: Option<u64>,
    ) -> io::Result<()> {
        let mut file = self.create_private_file(path)?;
        io::copy(source, &mut file)?;
        Ok(())
    }
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        Ok(path.into())
    }
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        Ok(self
            .files
            .lock()
            .unwrap()
            .get(path)
            .ok_or(io::ErrorKind::NotFound)?
            .bytes
            .lock()
            .unwrap()
            .clone())
    }
    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.open(
            path,
            &OpenOptions {
                write: true,
                create: true,
                truncate: true,
                ..Default::default()
            },
        )?
        .write_all(bytes)
    }
    fn create_private_file(&self, path: &Path) -> io::Result<File> {
        self.open(
            path,
            &OpenOptions {
                write: true,
                create_new: true,
                ..Default::default()
            },
        )
    }
    fn open_file_for_sync(&self, path: &Path) -> io::Result<File> {
        self.open(
            path,
            &OpenOptions {
                read: true,
                ..Default::default()
            },
        )
    }
    fn create_private_directory(&self, _: &Path) -> io::Result<()> {
        Ok(())
    }
    fn set_private_directory_permissions(&self, _: &Path) -> io::Result<()> {
        Ok(())
    }
    fn set_private_file_permissions(&self, _: &Path) -> io::Result<()> {
        Ok(())
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.events.lock().unwrap().push("rename");
        let mut files = self.files.lock().unwrap();
        let node = files.remove(from).ok_or(io::ErrorKind::NotFound)?;
        files.insert(to.into(), node);
        Ok(())
    }
    fn sync_directory(&self, _: &Path) -> io::Result<()> {
        self.events.lock().unwrap().push("sync_directory");
        Ok(())
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.files
            .lock()
            .unwrap()
            .remove(path)
            .ok_or(io::ErrorKind::NotFound)?;
        Ok(())
    }
}

#[test]
fn virtual_filesystem_controls_every_handle_operation_and_failed_durability_blocks_publication() {
    use openless_core::wav_archive::StreamingWavWriter;

    let host = Arc::new(MemoryFs::default());
    assert!(fs::install(host.clone()).is_ok());
    let path = Path::new("virtual/live.wav");
    let mut writer = StreamingWavWriter::create_live(path.into()).unwrap();
    writer.append(&[1, 2]).unwrap();
    assert!(StreamingWavWriter::create_live(path.into()).is_err());
    assert_eq!(&fs::read(path).unwrap()[44..], &[1, 2]);
    drop(writer);
    fs::remove_file(path).unwrap();
    let temp = Path::new("virtual/staging");
    let dest = Path::new("virtual/published");
    fs::write(dest, b"old").unwrap();
    host.events.lock().unwrap().clear();
    fs::atomic_write(temp, dest, b"new").unwrap();
    fs::sync_directory(Path::new("virtual")).unwrap();
    assert_eq!(
        *host.events.lock().unwrap(),
        ["write", "sync_all", "rename", "sync_directory"]
    );
    let mut a = fs::open_file(dest).unwrap();
    let b = fs::open_file(dest).unwrap();
    a.lock().unwrap();
    assert_eq!(b.try_lock().unwrap_err().kind(), io::ErrorKind::WouldBlock);
    a.sync_data().unwrap();
    a.set_len(4).unwrap();
    a.seek(SeekFrom::Start(0)).unwrap();
    let mut bytes = vec![];
    a.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, b"new\0");
    assert_eq!(a.metadata().unwrap().len(), 4);
    drop(a);
    b.try_lock().unwrap();
    drop(b);
    let saved = fs::metadata(dest).unwrap();
    fs::write(dest, b"newer").unwrap();
    assert_eq!(saved.len(), 4);
    assert_eq!(fs::metadata(dest).unwrap().len(), 5);
    host.fail_sync.store(true, Ordering::SeqCst);
    host.events.lock().unwrap().clear();
    assert_eq!(
        fs::atomic_write(temp, dest, b"not-published")
            .unwrap_err()
            .kind(),
        io::ErrorKind::StorageFull
    );
    assert_eq!(*host.events.lock().unwrap(), ["write", "sync_all"]);
    assert_eq!(fs::read(dest).unwrap(), b"newer");
    assert_eq!(fs::read(temp).unwrap(), b"not-published");
    let archive = Path::new("virtual/archive");
    fs::write_archive_file(archive, &mut io::Cursor::new(b"asset"), 0o600, None).unwrap();
    assert_eq!(fs::read(archive).unwrap(), b"asset");
    assert_eq!(
        fs::write_archive_file(archive, &mut io::Cursor::new(b"other"), 0o600, None)
            .unwrap_err()
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    let mut entries = fs::read_dir("virtual").unwrap();
    let entry = entries.next().unwrap().unwrap();
    assert!(entry.file_type().unwrap().is_file());
    assert!(entry.metadata().unwrap().is_file());
    assert!(entry.path().starts_with("virtual"));
    assert!(!entry.file_name().is_empty());
    assert_eq!(
        entries.last().unwrap().unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert!(fs::hard_link_unsupported(
        &io::ErrorKind::Unsupported.into()
    ));
}

//! A launcher may redirect stderr to a pipe and wait for the GUI to exit before
//! reading it. The UI and audio callbacks must never wait for that reader.

use std::io::{self, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender};

const CAPACITY: usize = 64;
const MAX_RECORD: usize = 16 * 1024;
static DROPPED: AtomicUsize = AtomicUsize::new(0);

#[cfg(windows)]
pub(super) fn configure(builder: &mut env_logger::Builder) {
    use std::os::windows::io::{AsHandle, AsRawHandle};
    use windows::Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::{GetFileType, FILE_TYPE_PIPE},
    };

    let stderr = io::stderr();
    let raw = HANDLE(stderr.as_raw_handle());
    if raw.is_invalid() || unsafe { GetFileType(raw) } != FILE_TYPE_PIPE {
        return;
    }
    // The worker owns a separate handle so a blocked write never holds the
    // standard library's global stderr lock.
    if let Ok(handle) = stderr.as_handle().try_clone_to_owned() {
        if let Ok(pipe) = Pipe::start(std::fs::File::from(handle)) {
            builder.target(env_logger::Target::Pipe(Box::new(pipe)));
        }
    }
}

pub(super) fn dropped() -> Option<usize> {
    let count = DROPPED.load(Ordering::Relaxed);
    (count > 0).then_some(count)
}

struct Pipe(SyncSender<Box<[u8]>>);

impl Pipe {
    fn start(mut sink: impl Write + Send + 'static) -> io::Result<Self> {
        let (tx, rx) = sync_channel::<Box<[u8]>>(CAPACITY);
        std::thread::Builder::new()
            .name("openless-stderr".into())
            .spawn(move || {
                for record in rx {
                    if sink.write_all(&record).is_err() {
                        DROPPED.fetch_add(1, Ordering::Relaxed);
                    }
                }
            })?;
        Ok(Self(tx))
    }
}

impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() > MAX_RECORD || self.0.try_send(buf.into()).is_err() {
            DROPPED.fetch_add(1, Ordering::Relaxed);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        // env_logger flushes after each record. Waiting here would block the caller.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn backpressure_never_blocks_the_log_producer() {
        let (tx, rx) = sync_channel(1);
        let before = dropped().unwrap_or_default();
        let mut pipe = Pipe(tx);
        pipe.write_all(b"first").unwrap();
        pipe.write_all(b"second").unwrap();
        pipe.write_all(&vec![0; MAX_RECORD + 1]).unwrap();
        pipe.flush().unwrap();
        assert_eq!(dropped(), Some(before + 2));
        assert_eq!(&*rx.recv().unwrap(), b"first");
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn accepted_records_are_written_in_order() {
        struct Sink(mpsc::Sender<Vec<u8>>);
        impl Write for Sink {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.0.send(bytes.to_vec()).unwrap();
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let (tx, rx) = mpsc::channel();
        let mut pipe = Pipe::start(Sink(tx)).unwrap();
        for message in [b"one", b"two"] {
            pipe.write_all(message).unwrap();
        }
        drop(pipe);
        for message in [b"one", b"two"] {
            assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), message);
        }
    }
}

use anyhow::Result;
use async_channel::Sender;
use openless_core::{parse_cli_intent, CliIntent, HostAction};
use openless_ui::HostMessage;
use std::{
    fs::{File, OpenOptions},
    path::Path,
};

pub struct Owner {
    _endpoint: platform::Endpoint,
    _lease: File,
}

pub fn own(
    root: &Path,
    events: Sender<HostMessage>,
    requested: Option<CliIntent>,
) -> Result<Option<Owner>> {
    let lease = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join("desktop.lock"))?;
    let acquired = match lease.try_lock() {
        Ok(()) => true,
        Err(std::fs::TryLockError::WouldBlock) => false,
        Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
    };
    let Some(endpoint) = platform::connect(&events, requested, acquired)? else {
        return Ok(None);
    };
    Ok(Some(Owner {
        _endpoint: endpoint,
        _lease: lease,
    }))
}

fn message(args: impl Iterator<Item = impl AsRef<str>>) -> HostMessage {
    let args: Vec<_> = args.take(64).collect();
    match parse_cli_intent(&args) {
        Some(intent) => HostMessage::Command(intent),
        None => HostMessage::Action(HostAction::ShowMain),
    }
}

pub(crate) async fn deliver(events: &Sender<HostMessage>, message: HostMessage) -> bool {
    matches!(
        tokio::time::timeout(std::time::Duration::from_millis(250), events.send(message)).await,
        Ok(Ok(()))
    )
}

fn args(requested: Option<CliIntent>) -> &'static str {
    match requested {
        Some(CliIntent::ToggleDictation) => "openless\0--toggle-dictation",
        Some(CliIntent::CancelDictation) => "openless\0--cancel-dictation",
        Some(CliIntent::ToggleQa) => "openless\0--toggle-qa",
        None => "openless",
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::{
        fs,
        io::{ErrorKind, Read, Write},
        os::unix::{
            fs::{FileTypeExt, MetadataExt, PermissionsExt},
            net::UnixStream,
        },
        path::PathBuf,
        time::Duration,
    };
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::UnixListener,
    };
    pub(super) struct Endpoint {
        file: PathBuf,
        inode: u64,
        worker: tokio::task::JoinHandle<()>,
    }
    impl Drop for Endpoint {
        fn drop(&mut self) {
            self.worker.abort();
            if fs::symlink_metadata(&self.file)
                .is_ok_and(|m| m.ino() == self.inode && m.file_type().is_socket())
            {
                let _ = fs::remove_file(&self.file);
            }
        }
    }
    pub(super) fn connect(
        events: &Sender<HostMessage>,
        requested: Option<CliIntent>,
        acquired: bool,
    ) -> Result<Option<Endpoint>> {
        let id = crate::build_identity::BUNDLE_ID.replace(['.', '-'], "_");
        let mut file = PathBuf::from(format!("/tmp/{id}_si.sock"));
        if file.as_os_str().len() >= 100 {
            let hash =
                crate::cache_key(id.as_bytes());
            file = PathBuf::from(format!("/tmp/ol-{hash}.sock"));
        }
        let uid = unsafe { libc::geteuid() };
        for attempt in 0..21 {
            if let Ok(info) = fs::symlink_metadata(&file) {
                anyhow::ensure!(
                    info.uid() == uid && info.file_type().is_socket(),
                    "Unsafe application socket path"
                );
                match UnixStream::connect(&file) {
                    Ok(mut stream) => {
                        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
                        stream.write_all(b".\0\0")?;
                        stream.write_all(args(requested).as_bytes())?;
                        stream.shutdown(std::net::Shutdown::Write)?;
                        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
                        let mut ack = [0];
                        stream.read_exact(&mut ack)?;
                        anyhow::ensure!(ack == [1], "OpenLess did not accept the command");
                        return Ok(None);
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            ErrorKind::NotFound | ErrorKind::ConnectionRefused
                        ) =>
                    {
                        if acquired
                            && fs::symlink_metadata(&file).is_ok_and(|now| now.ino() == info.ino())
                        {
                            fs::remove_file(&file)?;
                        }
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            if acquired {
                break;
            }
            anyhow::ensure!(attempt < 20, "OpenLess is still starting");
            std::thread::sleep(Duration::from_millis(25));
        }
        let listener = UnixListener::bind(&file)?;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600))?;
        let inode = fs::metadata(&file)?.ino();
        let events = events.clone();
        let worker = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                if !socket.peer_cred().is_ok_and(|peer| peer.uid() == uid) {
                    continue;
                }
                let mut bytes = Vec::new();
                if let Ok(Ok(n)) = tokio::time::timeout(
                    Duration::from_secs(1),
                    (&mut socket).take(8193).read_to_end(&mut bytes),
                )
                .await
                {
                    if n <= 8192 {
                        if let Some((_, argv)) = String::from_utf8_lossy(&bytes).split_once("\0\0")
                        {
                            let accepted = deliver(&events, message(argv.split('\0'))).await;
                            let _ = socket.write_all(&[u8::from(accepted)]).await;
                        }
                    }
                }
            }
        });
        Ok(Some(Endpoint {
            file,
            inode,
            worker,
        }))
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{
        cell::RefCell,
        ptr::{null, null_mut},
        time::Duration,
    };
    use windows_sys::Win32::{
        Foundation::{
            CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT, WPARAM,
        },
        System::{
            DataExchange::COPYDATASTRUCT, LibraryLoader::GetModuleHandleW, Threading::CreateMutexW,
        },
        UI::WindowsAndMessaging::*,
    };
    thread_local! {
        static EVENTS:RefCell<Option<Sender<HostMessage>>>=const{RefCell::new(None)};
    }
    pub(super) struct Endpoint {
        mutex: HANDLE,
        window: HWND,
    }
    impl Drop for Endpoint {
        fn drop(&mut self) {
            unsafe {
                if !self.window.is_null() {
                    DestroyWindow(self.window);
                    EVENTS.with(|events| events.borrow_mut().take());
                }
                CloseHandle(self.mutex);
            }
        }
    }
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }
    unsafe extern "system" fn handler(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message != WM_COPYDATA {
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        let Some(data) = (lparam as *const COPYDATASTRUCT).as_ref() else {
            return 0;
        };
        if data.lpData.is_null() || data.cbData > 8192 {
            return 0;
        }
        let separator = match data.dwData {
            1543 => '\0',
            1542 => '|',
            _ => return 0,
        };
        let bytes = std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize);
        let text = String::from_utf8_lossy(bytes);
        EVENTS.with(|events| {
            let events = events.borrow();
            let Some(tx) = events.as_ref() else { return 0 };
            let command = super::message(text.trim_end_matches('\0').split(separator).skip(1));
            LRESULT::from(crate::desktop_host::runtime::handle().block_on(deliver(tx, command)))
        })
    }
    pub(super) fn connect(
        events: &Sender<HostMessage>,
        requested: Option<CliIntent>,
        acquired: bool,
    ) -> Result<Option<Endpoint>> {
        let id = crate::build_identity::BUNDLE_ID;
        let class = wide(&format!("{id}-sic"));
        let title = wide(&format!("{id}-siw"));
        let name = wide(&format!("{id}-sim"));
        unsafe {
            let mutex = CreateMutexW(null(), 0, name.as_ptr());
            let already = GetLastError() == ERROR_ALREADY_EXISTS;
            anyhow::ensure!(!mutex.is_null(), "Cannot reserve the desktop instance");
            let mut endpoint = Endpoint {
                mutex,
                window: null_mut(),
            };
            if already || !acquired {
                let data = format!(".\0{}", args(requested));
                let packet = COPYDATASTRUCT {
                    dwData: 1543,
                    cbData: data.len() as u32,
                    lpData: data.as_ptr() as _,
                };
                for _ in 0..25 {
                    let other = FindWindowW(class.as_ptr(), title.as_ptr());
                    if !other.is_null() {
                        let mut pid = 0;
                        GetWindowThreadProcessId(other, &mut pid);
                        if pid != 0 {
                            AllowSetForegroundWindow(pid);
                        }
                        let mut accepted: usize = 0;
                        anyhow::ensure!(
                            SendMessageTimeoutW(
                                other,
                                WM_COPYDATA,
                                0,
                                &packet as *const _ as LPARAM,
                                SMTO_ABORTIFHUNG,
                                3000,
                                &mut accepted
                            ) != 0
                                && accepted != 0,
                            "OpenLess is busy"
                        );
                        return Ok(None);
                    }
                    std::thread::sleep(Duration::from_millis(30))
                }
                anyhow::bail!("OpenLess is still starting");
            }
            let module = GetModuleHandleW(null());
            let target = WNDCLASSW {
                lpfnWndProc: Some(handler),
                hInstance: module,
                lpszClassName: class.as_ptr(),
                ..Default::default()
            };
            anyhow::ensure!(RegisterClassW(&target) != 0, "Cannot register the launcher");
            EVENTS.with(|slot| slot.replace(Some(events.clone())));
            endpoint.window = CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                module,
                null(),
            );
            anyhow::ensure!(!endpoint.window.is_null(), "Cannot open launcher window");
            Ok(Some(endpoint))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn full_queue_waits_for_cancel_and_reports_timeout_or_closed_receiver() {
        let (send, inbox) = async_channel::bounded(1);
        send.try_send(HostMessage::Quit).unwrap();
        let cancel = || message(args(Some(CliIntent::CancelDictation)).split('\0'));
        let pending = deliver(&send, cancel());
        tokio::pin!(pending);
        tokio::select! {
            biased;
            _ = &mut pending => panic!("cancel must wait for queue space"),
            _ = std::future::ready(()) => {}
        }
        assert!(matches!(inbox.recv().await, Ok(HostMessage::Quit)));
        assert!(pending.await);
        let id = openless_core::SessionId::new();
        assert!(!deliver(&send, HostMessage::RecordingEscape(id)).await);
        assert!(matches!(
            inbox.recv().await,
            Ok(HostMessage::Command(CliIntent::CancelDictation))
        ));
        assert!(inbox.is_empty());
        drop(inbox);
        assert!(!deliver(&send, cancel()).await);
    }
}

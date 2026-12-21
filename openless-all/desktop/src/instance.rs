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
    if let Some(intent) = requested {
        let _ = events.try_send(HostMessage::Command(intent));
    }
    Ok(Some(Owner {
        _endpoint: endpoint,
        _lease: lease,
    }))
}

fn forward(events: &Sender<HostMessage>, args: impl Iterator<Item = impl AsRef<str>>) {
    let args: Vec<_> = args.take(64).collect();
    let message = match parse_cli_intent(&args) {
        Some(intent) => HostMessage::Command(intent),
        None => HostMessage::Action(HostAction::ShowMain),
    };
    let _ = events.try_send(message);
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
        io::{ErrorKind, Write},
        os::unix::{
            fs::{FileTypeExt, MetadataExt, PermissionsExt},
            net::UnixStream,
        },
        path::PathBuf,
        time::Duration,
    };
    use tokio::{io::AsyncReadExt, net::UnixListener};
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
                openless_desktop_host::remote_server::tls_identity::fingerprint_sha256(id.as_bytes());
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
                let Ok((socket, _)) = listener.accept().await else {
                    break;
                };
                if !socket.peer_cred().is_ok_and(|peer| peer.uid() == uid) {
                    continue;
                }
                let mut bytes = Vec::new();
                if let Ok(Ok(n)) = tokio::time::timeout(
                    Duration::from_secs(1),
                    socket.take(8193).read_to_end(&mut bytes),
                )
                .await
                {
                    if n <= 8192 {
                        if let Some((_, argv)) = String::from_utf8_lossy(&bytes).split_once("\0\0")
                        {
                            forward(&events, argv.split('\0'))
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
            if let Some(tx) = events.borrow().as_ref() {
                forward(tx, text.trim_end_matches('\0').split(separator).skip(1))
            }
        });
        1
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
                        anyhow::ensure!(
                            SendMessageTimeoutW(
                                other,
                                WM_COPYDATA,
                                0,
                                &packet as *const _ as LPARAM,
                                SMTO_ABORTIFHUNG,
                                3000,
                                null_mut()
                            ) != 0,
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

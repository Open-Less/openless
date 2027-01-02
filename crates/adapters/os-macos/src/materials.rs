//! Session ownership is independent of observation. A stopped recorder may
//! still be finishing delivery while the next recorder opens its own stream.
use futures::channel::mpsc;
use openless_dictation_contract::*;
use openless_values::{BoxStream, SessionId, Stream};
use std::{
    collections::HashMap,
    ffi::c_void,
    pin::Pin,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    task::{Context, Poll},
};

unsafe extern "C" {
    fn ol_observe_copies(session: u64, enabled: bool);
    fn ol_mixed(focus: *mut c_void, parts: *const Piece, len: usize) -> i32;
}
struct Material {
    kind: i32,
    data: Arc<[u8]>,
}
struct Capture {
    send: mpsc::Sender<Result<UserCopy, HostError>>,
    saved: HashMap<MaterialId, Material>,
    bytes: usize,
}
static SESSIONS: LazyLock<Mutex<HashMap<SessionId, Capture>>> = LazyLock::new(Mutex::default);

struct Copies(SessionId, mpsc::Receiver<Result<UserCopy, HostError>>);
impl Stream for Copies {
    type Item = Result<UserCopy, HostError>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        futures::Stream::poll_next(Pin::new(&mut self.1), cx)
    }
}
impl Drop for Copies {
    fn drop(&mut self) {
        self.1.close();
        unsafe { ol_observe_copies(self.0.0, false) }
    }
}
pub fn references(session: SessionId) -> Option<BoxStream<'static, Result<UserCopy, HostError>>> {
    if crate::isolated() {
        return None;
    }
    let (send, receive) = mpsc::channel(64);
    SESSIONS.lock().ok()?.insert(
        session,
        Capture {
            send,
            saved: HashMap::new(),
            bytes: 0,
        },
    );
    unsafe { ol_observe_copies(session.0, true) }
    Some(Box::pin(Copies(session, receive)))
}
pub fn release(session: SessionId) {
    if let Ok(mut sessions) = SESSIONS.lock() {
        sessions.remove(&session);
    }
}
pub fn image(session: SessionId, id: MaterialId) -> Option<Vec<u8>> {
    let sessions = SESSIONS.lock().ok()?;
    let item = sessions.get(&session)?.saved.get(&id)?;
    (item.kind == 1).then(|| item.data.to_vec())
}

#[unsafe(no_mangle)]
extern "C" fn ol_copied(session: u64, revision: u64, kind: i32, data: *const u8, len: usize) {
    static ID: AtomicU64 = AtomicU64::new(1);
    let session = SessionId(session);
    let Ok(mut sessions) = SESSIONS.lock() else {
        return;
    };
    let Some(capture) = sessions.get_mut(&session) else {
        return;
    };
    if capture.send.is_closed() || capture.saved.len() >= 64 {
        return;
    }
    let content = if len > 20 * 1024 * 1024 || capture.bytes + len > 100 * 1024 * 1024 {
        CopyContent::TooLarge
    } else if data.is_null() || len == 0 {
        return;
    } else {
        // Borrowed from an immutable NSData until this callback returns.
        let bytes = unsafe { std::slice::from_raw_parts(data, len) };
        capture.bytes += len;
        if kind == 0 {
            let Ok(text) = std::str::from_utf8(bytes) else {
                return;
            };
            CopyContent::Text(text.into())
        } else {
            let handle = MaterialId(ID.fetch_add(1, Ordering::Relaxed));
            capture.saved.insert(
                handle,
                Material {
                    kind,
                    data: bytes.into(),
                },
            );
            CopyContent::Local {
                kind: match kind {
                    1 => MaterialKind::Image,
                    2 => MaterialKind::File,
                    _ => MaterialKind::Directory,
                },
                handle,
                bytes: len as u64,
            }
        }
    };
    let _ = capture.send.try_send(Ok(UserCopy {
        session,
        revision,
        at: openless_os_common::now(),
        content,
    }));
}

#[repr(C)]
struct Piece {
    kind: i32,
    data: *const u8,
    len: usize,
}
pub(crate) fn mixed(
    focus: *mut c_void,
    session: SessionId,
    parts: &[DeliveryPart],
) -> Result<i32, HostError> {
    let sessions = SESSIONS.lock().map_err(|_| HostError::Unavailable)?;
    let capture = sessions.get(&session).ok_or(HostError::StaleReceipt)?;
    let mut pieces = Vec::new();
    for part in parts {
        let (kind, data) = match part {
            DeliveryPart::Text(s) => (0, s.as_bytes()),
            DeliveryPart::Material(id) => {
                let item = capture.saved.get(id).ok_or(HostError::StaleReceipt)?;
                (item.kind, &*item.data)
            }
        };
        pieces.push(Piece {
            kind,
            data: data.as_ptr(),
            len: data.len(),
        });
    }
    Ok(unsafe { ol_mixed(focus, pieces.as_ptr(), pieces.len()) })
}

//! The desktop worker owns the native registrations. Keep blocking portal and
//! D-Bus transitions off the GPUI thread, including when the view disappears.
use openless_linux_control::native_control::ShortcutControl;
use std::{
    sync::{Arc, OnceLock},
    time::Duration,
};
use uuid::Uuid;

static CONTROL: OnceLock<Arc<ShortcutControl>> = OnceLock::new();

pub(super) fn bind(control: Arc<ShortcutControl>) {
    let _ = CONTROL.set(control);
}

pub struct ShortcutCapture {
    _until_drop: tokio::sync::oneshot::Sender<()>,
}

impl ShortcutCapture {
    pub fn start(owner: Uuid) -> (Self, async_channel::Receiver<Result<(), String>>) {
        let (ready, receiver) = async_channel::unbounded();
        let (until_drop, mut dropped) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let Some(control) = CONTROL.get().cloned() else {
                let _ = ready
                    .send(Err("Shortcut listener unavailable".into()))
                    .await;
                return;
            };
            let mut initial = true;
            loop {
                let pause = control.clone();
                let result = tokio::task::spawn_blocking(move || pause.set(true, owner))
                    .await
                    .map_err(|error| error.to_string())
                    .and_then(|result| result);
                if let Err(error) = result {
                    let _ = ready.send(Err(error)).await;
                    break;
                }
                if initial {
                    initial = false;
                    if ready.send(Ok(())).await.is_err() {
                        break;
                    }
                }
                tokio::select! {
                    _ = &mut dropped => break,
                    _ = tokio::time::sleep(Duration::from_secs(10)) => (),
                }
            }
            // Even an abandoned or timed-out acquisition may be sitting in the
            // worker's queue. Release after acquire, using the same owner id.
            let _ = tokio::task::spawn_blocking(move || control.set(false, owner)).await;
        });
        (
            Self {
                _until_drop: until_drop,
            },
            receiver,
        )
    }
}

use super::Events;
use futures::channel::{mpsc, oneshot};
use openless_lifecycle_contract::*;
use openless_values::{BoxFuture, BoxStream};
use std::sync::Mutex;

#[derive(Debug, PartialEq, Eq, Copy, Clone)]
pub enum UiEffect {
    Window(Window, WindowAction),
    Tray(TrayState),
    Notify(Notification),
}
pub struct UiRequest {
    pub effect: UiEffect,
    done: oneshot::Sender<Result<(), PlatformError>>,
}
impl UiRequest {
    pub fn finish(self, result: Result<(), PlatformError>) {
        let _ = self.done.send(result);
    }
}

/// The host drains requests on its UI thread and acknowledges native completion.
#[derive(Default)]
pub struct Shell {
    ui: Mutex<Option<mpsc::Sender<UiRequest>>>,
    actions: Mutex<Option<mpsc::Sender<Result<CliIntent, PlatformError>>>>,
}
impl Shell {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn events(&self) -> Result<mpsc::Receiver<UiRequest>, PlatformError> {
        let mut receiver = self.ui.lock().unwrap();
        if receiver.as_ref().is_some_and(|sender| !sender.is_closed()) {
            return Err(PlatformError::Unavailable);
        }
        let (tx, rx) = mpsc::channel(64);
        *receiver = Some(tx);
        Ok(rx)
    }
    pub fn trigger(&self, intent: CliIntent) -> Result<(), PlatformError> {
        self.actions
            .lock()
            .unwrap()
            .as_mut()
            .ok_or(PlatformError::Unavailable)?
            .try_send(Ok(intent))
            .map_err(|_| PlatformError::Unavailable)
    }
    fn dispatch(&self, effect: UiEffect) -> BoxFuture<'_, Result<(), PlatformError>> {
        Box::pin(async move {
            let (done, result) = oneshot::channel();
            self.ui
                .lock()
                .unwrap()
                .as_mut()
                .ok_or(PlatformError::Unavailable)?
                .try_send(UiRequest { effect, done })
                .map_err(|_| PlatformError::Unavailable)?;
            result.await.map_err(|_| PlatformError::Unavailable)?
        })
    }
}
impl TrayControl for Shell {
    fn set_state(&self, state: TrayState) -> BoxFuture<'_, Result<(), PlatformError>> {
        self.dispatch(UiEffect::Tray(state))
    }
    fn actions(&self) -> BoxStream<'static, Result<CliIntent, PlatformError>> {
        let (mut tx, rx) = mpsc::channel(32);
        let mut current = self.actions.lock().unwrap();
        if current.as_ref().is_some_and(|sender| !sender.is_closed()) {
            let _ = tx.try_send(Err(PlatformError::Unavailable));
        } else {
            *current = Some(tx);
        }
        Box::pin(Events(rx))
    }
}
impl WindowControl for Shell {
    fn perform(&self, w: Window, a: WindowAction) -> BoxFuture<'_, Result<(), PlatformError>> {
        self.dispatch(UiEffect::Window(w, a))
    }
}
impl NotificationSink for Shell {
    fn notify(&self, n: Notification) -> BoxFuture<'_, Result<(), PlatformError>> {
        self.dispatch(UiEffect::Notify(n))
    }
}

pub fn tray_intent(index: usize) -> Option<CliIntent> {
    [
        CliIntent::ShowMain,
        CliIntent::OpenSettings,
        CliIntent::StartDictation,
        CliIntent::StopDictation,
        CliIntent::CancelDictation,
        CliIntent::Quit,
    ]
    .get(index)
    .copied()
}
pub fn notification_text(n: Notification) -> &'static str {
    match n {
        Notification::CopiedToClipboard => "Copied to clipboard",
        Notification::PermissionRequired(_) => "OpenLess needs permission. Check system settings.",
        Notification::UpdateAvailable => "An update is available.",
        Notification::StartupApprovalRequired => "Approve OpenLess in Login Items.",
    }
}
pub fn tray_status(state: TrayState) -> &'static str {
    match state {
        TrayState::Idle => "OpenLess",
        TrayState::Recording => "OpenLess • Recording",
        TrayState::Processing => "OpenLess • Processing",
        TrayState::NeedsAttention => "OpenLess • Needs attention",
    }
}

use super::*;
use futures::{FutureExt, StreamExt, channel::mpsc};
use openless_desktop_ui_kit::{
    self as kit, Client, Intent, Placement, WindowEvent, WindowScene, WindowStyle,
};
use openless_desktop_views::{Desktop, Effect, HostEvent, MenuItem, Presentation, Surface};
use serde_json::{Value, json};
use std::{
    cell::Cell,
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

static QUIT: AtomicBool = AtomicBool::new(false);

/// Forwarded Quit must use the same draft guard as the menu and the Dock.
pub struct Instance(pub Arc<os::Instance>);
impl InstanceControl for Instance {
    fn claim_or_forward(
        &self,
        intent: CliIntent,
    ) -> BoxFuture<'_, std::result::Result<InstanceRole, PlatformError>> {
        self.0.claim_or_forward(intent)
    }
    fn forwarded(&self) -> BoxStream<'static, std::result::Result<CliIntent, PlatformError>> {
        Box::pin(Intents(self.0.forwarded()))
    }
}
type Forwarded = std::result::Result<CliIntent, PlatformError>;
struct Intents(BoxStream<'static, Forwarded>);
impl Stream for Intents {
    type Item = Forwarded;
    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Forwarded>> {
        loop {
            match self.0.as_mut().poll_next(cx) {
                std::task::Poll::Ready(Some(Ok(CliIntent::Quit))) => {
                    QUIT.store(true, Ordering::Release)
                }
                other => return other,
            }
        }
    }
}

#[derive(Default)]
struct Windows {
    visible: bool,
    activate: bool,
    assistant: bool,
    tray: Vec<u8>,
    status: bool,
    received_viewport: bool,
}
impl Windows {
    fn show(&mut self) {
        self.visible = true;
        self.activate = true
    }
    fn request(&mut self, request: os::UiRequest) {
        use os::UiEffect;
        let accepted = match request.effect {
            UiEffect::Tray(state) => {
                self.status = os::tray(os::tray_status(state));
                self.status
            }
            UiEffect::Window(window, action) => {
                // Onboarding shares the main native window. The facade projection
                // owns overlay lifetime and swaps the guide out on completion.
                match (window, action) {
                    (Window::Main, WindowAction::Hide) => self.visible = false,
                    (Window::Onboarding, WindowAction::Hide) => {}
                    (Window::Main | Window::Onboarding, _) => self.show(),
                    _ => {}
                }
                true
            }
            UiEffect::Notify(note) => {
                !os::isolated() && os::notify("OpenLess", os::notification_text(note))
            }
        };
        request.finish(accepted.then_some(()).ok_or(PlatformError::Unavailable))
    }
    fn event(&mut self, desktop: &mut Desktop, event: WindowEvent) {
        match event {
            WindowEvent::QuitRequested => desktop.host(HostEvent::QuitRequested),
            WindowEvent::Reopen => {
                self.show();
                desktop.host(HostEvent::Reactivated)
            }
            WindowEvent::CloseRequested(id) => desktop.host(HostEvent::Close(surface(id))),
            WindowEvent::Input(id, input) => desktop.input(surface(id), input),
            WindowEvent::Viewport(1, [width, height]) => {
                self.received_viewport = true;
                desktop.host(HostEvent::Viewport { width, height })
            }
            WindowEvent::Appearance(1, theme) => desktop.host(HostEvent::Appearance {
                theme,
                reduce_motion: os::reduce_motion(),
            }),
            WindowEvent::Active(1, true) => desktop.host(HostEvent::Reactivated),
            WindowEvent::Active(1, false) => os::capture_shortcut(false),
            _ => {}
        }
    }
    fn frames(&mut self, rendered: Presentation) -> Vec<WindowScene> {
        let Presentation {
            main,
            capsule,
            assistant,
            preview,
            suggestions,
            tray,
            ..
        } = rendered;
        let items = serde_json::to_vec(&menu(&tray)).expect("tray JSON");
        if self.tray != items && (self.status || os::tray("OpenLess")) && os::menu(&items) {
            self.tray = items;
            self.status = true
        }
        let mut frames = vec![WindowScene {
            id: 1,
            style: WindowStyle::Native {
                title: "OpenLess".into(),
                visible: self.visible,
            },
            scene: main,
            placement: Some(Placement::Centered([1060., 740.])),
            activate: std::mem::take(&mut self.activate),
        }];
        let was_open = self.assistant;
        self.assistant = assistant.is_some();
        for (id, surface) in [(2, capsule), (3, preview), (4, assistant), (5, suggestions)] {
            let Some(panel) = surface else { continue };
            let style = if panel.focusable {
                WindowStyle::Panel
            } else {
                WindowStyle::Overlay {
                    input_regions: panel.input_regions,
                }
            };
            let placement = if matches!(id, 2 | 5) {
                Placement::Bottom {
                    size: panel.size,
                    inset: 22.,
                }
            } else {
                Placement::Centered(panel.size)
            };
            frames.push(WindowScene {
                id,
                style,
                scene: panel.scene,
                placement: Some(placement),
                activate: panel.focusable && !was_open,
            });
        }
        frames
    }
}
fn menu(rows: &[MenuItem]) -> Vec<Value> {
    rows.iter()
        .map(|m| {
            json!({
                "id": m.id,
                "label": m.label,
                "enabled": m.enabled,
                "checked": m.checked,
                "children": menu(&m.children)
            })
        })
        .collect()
}
fn surface(id: u64) -> Surface {
    match id {
        1 => Surface::Main,
        2 => Surface::Capsule,
        3 => Surface::Preview,
        4 => Surface::Assistant,
        5 => Surface::Suggestions,
        _ => Surface::Tray,
    }
}

pub fn run(
    mut requests: mpsc::Receiver<os::UiRequest>,
    mut launched: tokio::task::JoinHandle<Result<Connected>>,
) -> Result<()> {
    let (tx, mut windows) = mpsc::unbounded();
    let failure = Rc::new(Cell::new(None));
    let reason = failure.clone();
    let mut native = Windows::default();
    let mut running = None;
    let mut day = os::DeviceClock.local_day();
    let mut first_frame = false;
    let mut tick = tokio::time::interval(Duration::from_millis(160));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let updates = async move || {
        if running.is_none() {
            let connected = loop {
                tokio::select! {
                    biased;
                    Some(request) = requests.next() => native.request(request),
                    result = &mut launched => match result.unwrap_or(Err("startup worker")) {
                        Ok(connected) => break connected,
                        Err(error) => {
                            reason.set(Some(error));
                            return None;
                        }
                    },
                }
            };
            let Connected { core, host, seed } = connected;
            if let Ok(Projection::Lifecycle(LifecycleState::MigrationFailed(error))) = core
                .snapshot(SnapshotRequest::Lifecycle)
                .await
                .map(|s| s.projection)
            {
                eprintln!("OpenLess migration failed ({error:?})");
                native.show()
            }
            let env = resources::environment(&host.profile);
            let mut desktop = Desktop::new(Client::new(core), env, seed);
            desktop.host(host.note_directory());
            running = Some((desktop, host));
        }
        let (desktop, host) = running.as_mut()?;
        if first_frame {
            host.diagnostics.first_frame();
            first_frame = false;
        }
        tokio::select! {
            Some(request) = requests.next() => native.request(request),
            Some(event) = windows.next() => native.event(desktop, event),
            () = desktop.next() => {},
            _ = tick.tick() => {
                let now = os::DeviceClock.wall_time();
                desktop.host(HostEvent::Tick { now, uptime: os::DeviceClock.monotonic() });
                let today = os::DeviceClock.local_day();
                if today != day {
                    day = today;
                    desktop.host(HostEvent::Calendar(resources::days(now)));
                }
            }
        }
        // Reconcile ready receipts in a bounded batch before repainting.
        for _ in 0..48 {
            if let Ok(event) = windows.try_recv() {
                native.event(desktop, event)
            } else if let Ok(request) = requests.try_recv() {
                native.request(request)
            } else if desktop.next().now_or_never().is_none() {
                break;
            }
        }
        if std::mem::take(&mut native.received_viewport) {
            host.diagnostics.window_ready();
            first_frame = true;
        }
        if QUIT.swap(false, Ordering::AcqRel) {
            desktop.host(HostEvent::QuitRequested)
        }
        for id in os::tray_actions() {
            desktop.input(Surface::Tray, Intent::Activate(id))
        }
        if let Some(chord) = os::shortcut() {
            desktop.host(HostEvent::Chord(chord))
        }
        for effect in desktop.take_effects() {
            match effect {
                Effect::ShowMain => native.show(),
                Effect::HideMain => native.visible = false,
                Effect::Quit => return None,
                effect => {
                    if let Some(event) = host.perform(effect).await {
                        desktop.host(event)
                    }
                }
            }
        }
        Some(native.frames(desktop.render()))
    };
    kit::run_windows(
        Vec::new(),
        move |event| {
            let _ = tx.unbounded_send(event);
        },
        updates,
    )
    .map_err(|_| "native window")?;
    failure.take().map_or(Ok(()), Err)
}

use super::*;
use futures::{FutureExt, StreamExt, channel::mpsc};
#[cfg(target_os = "macos")]
use openless_desktop_ui_kit::Intent;
use openless_desktop_ui_kit::{
    self as kit, Client, Placement, WindowEvent, WindowScene, WindowStyle,
};
#[cfg(target_os = "macos")]
use openless_desktop_views::MenuItem;
use openless_desktop_views::{Desktop, Effect, HostEvent, Presentation, Surface};
#[cfg(target_os = "macos")]
use os::shell_ready;
#[cfg(target_os = "macos")]
use serde_json::{Value, json};
#[cfg(not(target_os = "macos"))]
use std::future::pending as shell_ready;
use std::{
    cell::Cell,
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

static QUIT: AtomicBool = AtomicBool::new(false);

/// Forwarded Quit must use the same draft guard as the menu and the Dock.
pub struct Instance(pub Arc<openless_os_common::Instance>);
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
    preview: bool,
    #[cfg(target_os = "macos")]
    tray: Vec<u8>,
    #[cfg(target_os = "macos")]
    status: bool,
    received_viewport: bool,
}
impl Windows {
    fn show(&mut self) {
        self.visible = true;
        self.activate = true
    }
    fn request(&mut self, request: UiRequest) {
        if let UiEffect::Window(window, action) = request.effect {
            match (window, action) {
                (Window::Main, WindowAction::Hide) => self.visible = false,
                (Window::Onboarding, WindowAction::Hide) => {}
                (Window::Main | Window::Onboarding, _) => self.show(),
                _ => {}
            }
            request.finish(Ok(()));
        } else {
            os::handle(request);
        }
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
                reduce_motion: resources::reduce_motion(),
            }),
            WindowEvent::Active(1, true) => desktop.host(HostEvent::Reactivated),
            #[cfg(target_os = "macos")]
            WindowEvent::Active(1, false) => os::capture_shortcut(false),
            _ => {}
        }
    }
    #[cfg(target_os = "macos")]
    fn sync_tray(&mut self, tray: &[MenuItem]) {
        let items = serde_json::to_vec(&menu(tray)).expect("tray JSON");
        if self.tray != items && (self.status || os::tray("OpenLess")) && os::menu(&items) {
            self.tray = items;
            self.status = true
        }
    }
    fn frames(&mut self, rendered: Presentation, displays: &[u32]) -> Vec<WindowScene> {
        let Presentation {
            main,
            capsule,
            assistant,
            preview,
            suggestions,
            ..
        } = rendered;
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
        let preview_open = std::mem::replace(&mut self.preview, preview.is_some());
        let assistant_open = std::mem::replace(&mut self.assistant, assistant.is_some());
        for (id, surface, was_open) in [
            (2, capsule, false),
            (3, preview, preview_open),
            (4, assistant, assistant_open),
            (5, suggestions, false),
        ] {
            let Some(panel) = surface else { continue };
            let style = if panel.focusable {
                WindowStyle::Panel
            } else {
                WindowStyle::Overlay {
                    input_regions: panel.input_regions,
                }
            };
            let (id, placement) = match (id, displays) {
                (2, [first, others @ ..]) => {
                    let on_display = |display| {
                        (
                            CAPSULE_DISPLAY_BASE + u64::from(display),
                            Placement::BottomOn {
                                size: panel.size,
                                inset: 22.,
                                display,
                            },
                        )
                    };
                    for &display in others {
                        let (id, placement) = on_display(display);
                        frames.push(WindowScene {
                            id,
                            style: style.clone(),
                            scene: panel.scene.clone(),
                            placement: Some(placement),
                            activate: false,
                        });
                    }
                    on_display(*first)
                }
                (2 | 5, _) => (
                    id,
                    Placement::Bottom {
                        size: panel.size,
                        inset: 22.,
                    },
                ),
                _ => (id, Placement::Centered(panel.size)),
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
// Display-specific identities keep the same capsule mounted when another display leaves.
const CAPSULE_DISPLAY_BASE: u64 = 1 << 32;
#[cfg(target_os = "macos")]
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
        2 | CAPSULE_DISPLAY_BASE.. => Surface::Capsule,
        3 => Surface::Preview,
        4 => Surface::Assistant,
        5 => Surface::Suggestions,
        _ => Surface::Tray,
    }
}

pub fn run(
    mut requests: mpsc::Receiver<UiRequest>,
    mut launched: tokio::task::JoinHandle<Result<Connected>>,
) -> Result<()> {
    let (tx, mut windows) = mpsc::unbounded();
    let failure = Rc::new(Cell::new(None));
    let reason = failure.clone();
    let mut native = Windows::default();
    let mut running = None;
    let mut day = os::DeviceClock.local_day();
    let mut first_frame = false;
    #[cfg(target_os = "macos")]
    let mut screens = None;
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
            let env = resources::environment(&host.directories);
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
            () = shell_ready() => {},
            () = desktop.next() => {},
            _ = tick.tick() => {
                #[cfg(target_os = "macos")]
                { screens = None; }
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
        #[cfg(target_os = "macos")]
        for id in os::tray_actions() {
            desktop.input(Surface::Tray, Intent::Activate(id))
        }
        #[cfg(target_os = "macos")]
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
        let rendered = desktop.render();
        #[cfg(target_os = "macos")]
        let displays = {
            native.sync_tray(&rendered.tray);
            // Sample placement once per timer tick, not on every audio meter event.
            if rendered.capsule.is_none() || host.isolated {
                screens = None;
            } else if !matches!(&screens, Some((target, _)) if *target == rendered.display_target) {
                let snapshot = os::Displays::current(rendered.display_target);
                let ids = if snapshot.needs_window_query() {
                    tokio::task::spawn_blocking(move || snapshot.resolve())
                        .await
                        .unwrap_or_default()
                } else {
                    snapshot.resolve()
                };
                screens = Some((rendered.display_target, ids));
            }
            screens
                .as_ref()
                .map(|(_, ids)| ids.as_slice())
                .unwrap_or_default()
        };
        #[cfg(not(target_os = "macos"))]
        let displays = &[];
        Some(native.frames(rendered, displays))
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

#[cfg(test)]
mod tests {
    use super::*;
    use openless_desktop_views::Overlay;

    fn presentation() -> Presentation {
        Presentation {
            main: kit::Scene::new(vec![]),
            capsule: None,
            display_target: Default::default(),
            preview: None,
            assistant: None,
            tray: vec![],
            suggestions: None,
            suggestion_position: Default::default(),
        }
    }

    #[test]
    fn capsule_mirrors_preserve_input_regions_without_activating_or_losing_the_source() {
        let mut windows = Windows::default();
        let pill = [30., 58., 150., 42.];
        let mut rendered = presentation();
        rendered.capsule = Some(Overlay {
            scene: kit::Scene::new(vec![]),
            size: [210., 100.],
            input_regions: vec![pill],
            focusable: false,
        });
        let frames = windows.frames(rendered, &[93, 47]);
        let mut displays = vec![];
        for frame in frames.iter().filter(|f| surface(f.id) == Surface::Capsule) {
            assert!(!frame.activate);
            assert!(
                matches!(&frame.style, WindowStyle::Overlay { input_regions } if input_regions == &[pill])
            );
            let Some(Placement::BottomOn { display, .. }) = frame.placement else {
                panic!()
            };
            displays.push(display);
        }
        displays.sort_unstable();
        assert_eq!(displays, [47, 93]);
    }

    #[test]
    fn preview_and_assistant_activate_only_on_their_own_open_transition() {
        let mut windows = Windows::default();
        let panel = || Overlay {
            scene: kit::Scene::new(vec![]),
            size: [300., 180.],
            input_regions: vec![],
            focusable: true,
        };
        let mut activations = |preview: bool, assistant: bool| {
            let mut rendered = presentation();
            rendered.preview = preview.then(panel);
            rendered.assistant = assistant.then(panel);
            windows
                .frames(rendered, &[])
                .into_iter()
                .filter(|frame| frame.activate)
                .map(|frame| surface(frame.id))
                .collect::<Vec<_>>()
        };
        assert_eq!(activations(true, false), [Surface::Preview]);
        assert!(activations(true, false).is_empty());
        assert_eq!(activations(true, true), [Surface::Assistant]);
        assert!(activations(false, true).is_empty());
        assert_eq!(activations(true, true), [Surface::Preview]);
    }
}

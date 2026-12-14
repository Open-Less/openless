//! Own the popup separately from GPUI's xdg-toplevel / managed X11 windows.
//! No main-window frame callback, activation token or keyboard grab is required.
mod paint;
mod wayland;
mod x11;

use crate::platform_capsule::{Action, Model, Rect, Scene, capsule_state, terminal};
use crate::{Message, locale::Catalog};
use anyhow::Result;
use async_channel::Sender;
use openless_core::{
    BackendEventKind as Event, DictationInsertStatus, DictationPhase as Phase, EventRecvError,
    OpenLessBackend, SessionId, TranscriptAccumulator, shared_types::CapsuleDisplayMode,
};
use std::{
    sync::{Arc, LazyLock},
    thread,
    time::{Duration, Instant},
};

const FRAME: Duration = Duration::from_millis(16);

// Desktop resolves the UI preference and observes system appearance changes.
static DARK: LazyLock<tokio::sync::watch::Sender<bool>> =
    LazyLock::new(|| tokio::sync::watch::channel(false).0);

pub(crate) fn set_capsule_dark(dark: bool) {
    DARK.send_if_modified(|previous| std::mem::replace(previous, dark) != dark);
}

#[derive(Default)]
struct Pointer {
    position: Option<(f32, f32)>,
    pressed: Option<(SessionId, Action)>,
    click: Option<Action>,
}

impl Pointer {
    fn button(&mut self, down: bool, session: SessionId, scene: &Scene) {
        let hit = self.position.and_then(|(x, y)| scene.hit(x, y));
        if down {
            self.pressed = hit.map(|action| (session, action));
        } else if let Some((owner, action)) = self.pressed.take()
            && session == owner
            && hit.as_ref() == Some(&action)
        {
            self.click = hit;
        }
    }
}

trait Surface {
    fn events(&mut self, pointer: &mut Pointer, session: SessionId, scene: &Scene) -> Result<()>;
    fn scale(&self) -> u32;
    fn present(&mut self, pixels: &[u8], hits: &[(Rect, Action)]) -> Result<()>;
}

fn connect(mode: CapsuleDisplayMode) -> Result<Box<dyn Surface>> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        match wayland::Overlay::open(mode) {
            Ok(surface) => return Ok(Box::new(surface)),
            Err(error) => eprintln!("OpenLess layer-shell: {error}"),
        }
    }
    Ok(Box::new(x11::Overlay::open(mode)?))
}

pub(super) fn start(
    backend: Arc<OpenLessBackend>,
    sender: Sender<Message>,
    executor: tokio::runtime::Handle,
) -> thread::JoinHandle<()> {
    let mut events = backend.subscribe();
    let mut theme = DARK.subscribe();
    thread::spawn(move || {
        let _entered = executor.enter();
        let mut prefs = backend.get_preferences();
        let mut model: Option<Model> = None;
        let mut surface: Option<Box<dyn Surface>> = None;
        let mut pointer = Pointer::default();
        let mut scene = Scene::default();
        let mut transcript = TranscriptAccumulator::default();
        let mut painter = None;
        let mut disabled = None;
        let mut initial = true;
        let mut dirty = false;
        let mut next_paint = Instant::now();
        let mut earliest_paint = next_paint;
        while !sender.is_closed() {
            let mut state = None;
            let mut reconcile = std::mem::take(&mut initial);
            if !reconcile {
                let showing = surface.is_some();
                let deadline = if dirty { earliest_paint } else { next_paint };
                let event = executor.block_on(async {
                    tokio::select! {
                        _ = sender.closed() => None,
                        event = events.recv() => Some(event),
                        _ = theme.changed() => {
                            if let Some(current) = &mut model {
                                current.dark = *theme.borrow_and_update();
                                dirty = true;
                            }
                            None
                        },
                        _ = tokio::time::sleep_until(deadline.into()), if showing => None,
                    }
                });
                match event {
                    Some(Err(EventRecvError::Closed)) => break,
                    Some(Err(EventRecvError::Lagged(_))) => {
                        transcript = Default::default();
                        reconcile = true;
                    }
                    Some(Ok(event)) => match event.kind {
                        Event::BackendStopping => break,
                        Event::PreferencesChanged(_) => reconcile = true,
                        Event::DictationStateChanged(next) => {
                            if matches!(next.phase, Phase::Starting | Phase::Recording)
                                || model
                                    .as_ref()
                                    .is_none_or(|m| Some(m.session) == next.session_id)
                            {
                                state = Some(next);
                            }
                        }
                        Event::DictationJobsChanged(jobs) => {
                            if let Some(current) = &model
                                && !matches!(
                                    current.state.phase,
                                    Phase::Starting | Phase::Recording
                                )
                            {
                                state = jobs
                                    .into_iter()
                                    .find(|j| j.session_id == Some(current.session));
                            }
                        }
                        Event::TranscriptDelta(delta) => {
                            if let Some(current) = model.as_mut()
                                && event.session_id == Some(current.session)
                                && !terminal(current.state.phase)
                                && transcript.apply(&delta).is_ok()
                            {
                                current.transcript = transcript.text().to_owned();
                                dirty = true;
                            }
                        }
                        Event::DictationCompleted(result) => {
                            if let Some(current) = model.as_mut()
                                && result.session_id == current.session
                            {
                                if matches!(
                                    result.inserted,
                                    DictationInsertStatus::Inserted
                                        | DictationInsertStatus::PasteSent
                                ) {
                                    let text = if result.polished_text.is_empty() {
                                        &result.raw_text
                                    } else {
                                        &result.polished_text
                                    };
                                    let receipt = current
                                        .catalog
                                        .text("capsule.inserted")
                                        .replace("{{count}}", &text.chars().count().to_string());
                                    if current.receipt.as_ref() != Some(&receipt) {
                                        current.receipt = Some(receipt);
                                        dirty = true;
                                    }
                                }
                                let mut done = current.state.clone();
                                done.phase = Phase::Completed;
                                state = Some(done);
                            }
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
            if reconcile {
                let updated = backend.get_preferences();
                if prefs
                    .capsule_display_mode_v2
                    .unwrap_or(prefs.capsule_display_mode)
                    != updated
                        .capsule_display_mode_v2
                        .unwrap_or(updated.capsule_display_mode)
                {
                    surface = None;
                    pointer = Default::default();
                }
                prefs = updated;
                state = Some(capsule_state(
                    backend.snapshot(),
                    model.as_ref().map(|m| m.session),
                ));
            }
            if let Some(next) = state {
                if let Some(id) = next.session_id.filter(|_| next.phase != Phase::Idle) {
                    if model.as_ref().is_none_or(|m| m.session != id) {
                        if terminal(next.phase) {
                            continue;
                        }
                        let locale = super::data_dir()
                            .ok()
                            .and_then(|dir| crate::preferences::load(&dir).ok())
                            .map(|prefs| prefs.locale)
                            .unwrap_or_else(|| "system".into());
                        model = Some(Model::new(id, Catalog::new(&locale)));
                        pointer = Default::default();
                        scene = Default::default();
                        transcript = Default::default();
                        disabled = None;
                    }
                    if let Some(current) = &mut model {
                        let dark = *theme.borrow_and_update();
                        dirty |= current.dark != dark || current.needs_repaint(&next, &prefs);
                        current.dark = dark;
                        current.update(next, &prefs, &backend);
                    }
                } else {
                    model = None;
                }
            }
            if model.as_ref().is_some_and(Model::expired) {
                model = None;
            }
            if !prefs.show_capsule || model.is_none() {
                surface = None;
                pointer = Default::default();
                dirty = false;
                continue;
            }
            let Some(current) = model.as_mut() else {
                continue;
            };
            if disabled == Some(current.session) {
                continue;
            }
            // Bursts can change the model many times per frame. A real change can
            // interrupt a static hold, but cannot bypass the frame-rate limit.
            let now = Instant::now();
            if surface.is_some() && (now < earliest_paint || (!dirty && now < next_paint)) {
                continue;
            }
            let result = (|| -> Result<()> {
                if surface.is_none() {
                    surface = Some(connect(
                        prefs
                            .capsule_display_mode_v2
                            .unwrap_or(prefs.capsule_display_mode),
                    )?);
                }
                let window = surface.as_mut().unwrap();
                window.events(&mut pointer, current.session, &scene)?;
                if let Some(action) = pointer.click.take() {
                    current.click(action, backend.clone(), sender.clone());
                }
                let started = Instant::now();
                let delay = current.next_frame_delay().unwrap_or_default();
                earliest_paint = started + FRAME;
                next_paint = earliest_paint.max(started + delay);
                dirty = false;
                scene = current.draw(pointer.position);
                let painter = painter.get_or_insert_with(paint::Painter::new);
                let pixels = painter.paint(&scene, window.scale());
                window.present(pixels, &scene.hits)
            })();
            if let Err(error) = result {
                surface = None;
                disabled = Some(current.session);
                let _ = sender.try_send(Message::Failure(format!("OpenLess capsule: {error}")));
            }
        }
    })
}

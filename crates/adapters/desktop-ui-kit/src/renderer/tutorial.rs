mod decoder;
extern crate futures;
use super::*;
use crate::{
    MediaState, TutorialClip,
    std::{
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc::{self, SyncSender},
        },
        thread,
        time::{Duration, Instant},
    },
};
use decoder::Frame;
use futures::{SinkExt, StreamExt, channel::mpsc as output};

#[derive(Clone, Copy)]
struct Presentation {
    id: Id,
    clip: TutorialClip,
    paused: bool,
    seek: Option<(u64, u64)>,
}
impl Presentation {
    fn find(nodes: &[Control]) -> Option<Self> {
        nodes.iter().find_map(|item| match &item.kind {
            Kind::Tutorial { clip, paused, seek } => Some(Self {
                id: item.id,
                clip: *clip,
                paused: *paused,
                seek: *seek,
            }),
            _ => Self::find(item.children()),
        })
    }
}

#[derive(Clone, Copy)]
struct Request {
    revision: u64,
    position: u64,
}
pub(super) struct Playback {
    presentation: Presentation,
    since: Instant,
    offset: u64,
    frame: Option<Frame>,
    reported: Option<u64>,
    busy: bool,
    revision: u64,
    commands: SyncSender<Request>,
    cancel: Arc<AtomicBool>,
    failed: bool,
}
impl Drop for Playback {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl Playback {
    fn open(presentation: Presentation, w: &Window, cx: &mut Context<Surface>) -> Self {
        let (commands, requests) = mpsc::sync_channel::<Request>(1);
        let (mut tx, mut frames) = output::channel(0);
        let cancel = Arc::new(AtomicBool::new(false));
        let stopped = cancel.clone();
        let clip = presentation.clip;
        let _ = thread::Builder::new()
            .name("guide-media".into())
            .spawn(move || {
                let Some(mut video) = decoder::Movie::open(clip) else {
                    return;
                };
                while let Ok(request) = requests.recv() {
                    let Some(frame) = video.seek(request.position, &stopped) else {
                        break;
                    };
                    if futures::executor::block_on(tx.send((request, frame))).is_err() {
                        break;
                    }
                }
            });
        let owner = cancel.clone();
        // Deliver frames by worker completion, independent of display-link
        // callbacks, which AppKit may suspend for obscured windows.
        cx.spawn_in(w, async move |view, cx| {
            loop {
                let received = frames.next().await;
                let closed = received.is_none();
                if owner.load(Ordering::Acquire) {
                    return;
                }
                let Ok(delay) = view.update_in(cx, |surface, w, cx| {
                    let player = surface
                        .movie
                        .as_mut()
                        .filter(|p| Arc::ptr_eq(&p.cancel, &owner))?;
                    let Some((request, frame)) = received else {
                        player.failed = true;
                        (surface.intent)(Intent::Media(player.presentation.id, MediaState::Failed));
                        cx.notify();
                        return None;
                    };
                    player.busy = false;
                    if player.revision != request.revision {
                        player.request();
                        return None;
                    }
                    if player.frame.is_none() {
                        player.since = Instant::now()
                    }
                    player.discard(w);
                    let duration_ms = frame.duration;
                    let until = frame.until;
                    let position_ms = request.position.min(duration_ms - 1).max(frame.at);
                    player.frame = Some(frame);
                    if player.reported.is_none_or(|prior| {
                        position_ms < prior || position_ms.saturating_sub(prior) >= 200
                    }) {
                        player.reported = Some(position_ms);
                        (surface.intent)(Intent::Media(
                            player.presentation.id,
                            MediaState::Progress {
                                position_ms,
                                duration_ms,
                            },
                        ));
                    }
                    cx.notify();
                    w.refresh();
                    (!player.presentation.paused).then(|| {
                        let remaining = until.saturating_sub(player.position());
                        (
                            player.revision,
                            Duration::from_millis(remaining.clamp(1, 200)),
                        )
                    })
                }) else {
                    return;
                };
                if let Some((revision, delay)) = delay {
                    cx.background_executor().timer(delay).await;
                    if view
                        .update(cx, |surface, _| {
                            if let Some(player) = surface
                                .movie
                                .as_mut()
                                .filter(|p| Arc::ptr_eq(&p.cancel, &owner))
                                && player.revision == revision
                                && !player.presentation.paused
                            {
                                player.request();
                            }
                        })
                        .is_err()
                    {
                        return;
                    }
                } else if closed {
                    return;
                }
            }
        })
        .detach();
        let mut player = Self {
            presentation,
            since: Instant::now(),
            offset: presentation.seek.map_or(0, |v| v.1),
            frame: None,
            reported: None,
            busy: false,
            revision: 0,
            commands,
            cancel,
            failed: false,
        };
        player.request();
        player
    }
    fn position(&self) -> u64 {
        let Some(frame) = &self.frame else {
            return self.offset;
        };
        let delta = if self.presentation.paused {
            0
        } else {
            self.since.elapsed().as_millis() as u64
        };
        self.offset.saturating_add(delta) % frame.duration
    }
    fn request(&mut self) {
        if !self.busy && !self.failed {
            self.busy = self
                .commands
                .try_send(Request {
                    revision: self.revision,
                    position: self.position(),
                })
                .is_ok();
        }
    }
    fn update(&mut self, next: Presentation) {
        if self.presentation.paused == next.paused && self.presentation.seek == next.seek {
            return;
        }
        self.offset =
            if let Some((_, at)) = next.seek.filter(|_| self.presentation.seek != next.seek) {
                self.frame
                    .as_ref()
                    .map_or(at, |frame| at.min(frame.duration - 1))
            } else {
                self.position()
            };
        self.presentation = next;
        self.revision += 1;
        self.since = Instant::now();
        self.reported = None;
        self.request()
    }
    fn discard(&mut self, w: &mut Window) {
        if let Some(old) = self.frame.take() {
            let _ = w.drop_image(old.pixels);
        }
    }
}
impl Surface {
    pub(super) fn prepare_movie(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let active = self
            .ui
            .scene
            .dialog
            .as_ref()
            .and_then(|d| Presentation::find(&d.body))
            .or_else(|| Presentation::find(&self.ui.scene.body));
        if let (Some(current), Some(next)) = (&mut self.movie, active)
            && current.presentation.clip == next.clip
            && current.presentation.id == next.id
            && (!current.failed || current.presentation.seek == next.seek)
        {
            current.update(next);
            return;
        }
        if let Some(mut old) = self.movie.take() {
            old.discard(w)
        }
        self.movie = active.map(|next| Playback::open(next, w, cx));
    }
    pub(super) fn movie_view(&self, id: Id) -> gpui::AnyElement {
        let image = self
            .movie
            .as_ref()
            .filter(|movie| id == movie.presentation.id)
            .and_then(|movie| movie.frame.as_ref());
        div()
            .size_full()
            .overflow_hidden()
            .when_some(image, |el, frame| {
                el.child(gpui::img(frame.pixels.clone()).size_full())
            })
            .into_any_element()
    }
}

use crate::{icons, View};
use base64::Engine;
use egui::{vec2, Color32, ColorImage, Context, Sense, TextureHandle, TextureOptions, Ui};
use openh264::decoder::{Decoder, DecoderConfig, Flush};
use openh264::formats::YUVSource;
use serde_json::json;
use std::fs::File;
use std::io::BufReader;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MEDIA: &str = "desktop_tutorial_video";
const ASPECT: f32 = 3420.0 / 2224.0;

#[derive(Default)]
pub(super) struct Player {
    worker: Option<Worker>,
    texture: Option<TextureHandle>,
    poster: Option<TextureHandle>,
    poster_loaded: bool,
    retry: bool,
    failed: bool,
    playing: Option<Instant>,
    position: f32,
    duration: f32,
    displayed: u32,
    timestamps: Arc<[f32]>,
    player_id: Option<String>,
    #[cfg(feature = "desktop-qa")]
    probe: Option<ProgressProbe>,
}

#[cfg(feature = "desktop-qa")]
struct ProgressProbe {
    started: Option<Instant>,
    since: Instant,
    frame: u32,
    time: f32,
    advanced: bool,
}

pub(super) fn preload(view: &mut View<'_>, id: &'static str) {
    view.query(id, MEDIA, json!({"id": id, "retry": false}));
}

impl Player {
    #[cfg(feature = "desktop-qa")]
    fn mark_progress(
        &mut self,
        ui: &Ui,
        id: &str,
        response: &egui::Response,
        time: f32,
        target: u32,
    ) {
        // Keep the original ready target. Only expose a state target after
        // observing the actual picture and playhead, including after a seek.
        let mut hit = response.clone();
        hit.rect = response.interact_rect.intersect(ui.clip_rect());
        hit.rect.max.y = hit.rect.max.y.min(response.rect.bottom() - 41.0);
        if !hit.rect.is_positive() {
            return;
        }
        crate::qa::button(ui.ctx(), id, &hit);
        let playing = self.playing.is_some();
        let probe = self.probe.get_or_insert(ProgressProbe {
            started: self.playing,
            since: Instant::now(),
            frame: self.displayed,
            time,
            advanced: false,
        });
        if probe.started != self.playing {
            probe.started = self.playing;
            probe.since = Instant::now();
            probe.frame = self.displayed;
            probe.time = time;
            probe.advanced = false;
        }
        if playing {
            probe.advanced |= self.displayed != probe.frame && time != probe.time;
            if probe.advanced {
                crate::qa::button(ui.ctx(), &format!("{id}:playing"), &hit);
            }
        } else {
            if self.displayed != target || self.worker.as_ref().is_some_and(|w| w.pending.is_some())
            {
                probe.since = Instant::now();
                return;
            }
            if probe.frame != self.displayed || probe.time != time {
                probe.since = Instant::now();
                probe.frame = self.displayed;
                probe.time = time;
            }
            let wait = Duration::from_millis(250).saturating_sub(probe.since.elapsed());
            if wait.is_zero() {
                crate::qa::button(ui.ctx(), &format!("{id}:paused"), &hit);
            } else {
                ui.ctx().request_repaint_after(wait);
            }
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, view: &mut View<'_>, id: &'static str) {
        let player = self
            .player_id
            .get_or_insert_with(|| uuid::Uuid::new_v4().to_string());
        view.query(
            id,
            MEDIA,
            json!({"id": id, "retry": self.retry, "player":player}),
        );
        if self.texture.is_none() && !self.poster_loaded && !self.failed {
            const POSTER: &str = "desktop_tutorial_poster";
            view.query(POSTER, POSTER, json!({"id":id,"player":player}));
            if view.settled(POSTER) && !view.loading(POSTER) {
                self.poster_loaded = true;
                self.poster = view
                    .data(POSTER)
                    .as_str()
                    .and_then(|encoded| {
                        base64::engine::general_purpose::STANDARD
                            .decode(encoded)
                            .ok()
                    })
                    .and_then(|png| eframe::icon_data::from_png_bytes(&png).ok())
                    .map(|image| {
                        ui.ctx().load_texture(
                            "guide-poster",
                            ColorImage::from_rgba_unmultiplied(
                                [image.width as usize, image.height as usize],
                                &image.rgba,
                            ),
                            TextureOptions::LINEAR,
                        )
                    });
            }
        }
        let width = ui.available_width().max(1.0);
        let (_, rect) = ui.allocate_space(vec2(width, width / ASPECT));
        let response = ui.interact(
            rect,
            ui.make_persistent_id(("guide-video", id)),
            Sense::click(),
        );
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 16, Color32::BLACK);
        if let Some(poster) = &self.poster {
            painter.image(
                poster.id(),
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        if self.worker.is_none() && !self.failed && view.settled(id) && !view.loading(id) {
            self.worker = view
                .data(id)
                .as_str()
                .and_then(|path| Worker::start(ui.ctx(), path));
            self.failed = self.worker.is_none();
        }
        if let Some(worker) = &mut self.worker {
            match worker.frames.try_recv() {
                Ok(result) => {
                    worker.pending = None;
                    if worker.cancel.load(Ordering::Acquire) {
                        // A seek may have cancelled a picture already in the result slot.
                        // Keep it until the next request in case the pointer returns to it.
                        worker.skipped = result;
                    } else if let Some(frame) = result {
                        self.poster = None;
                        self.duration = frame.duration;
                        self.timestamps = frame.timestamps;
                        self.displayed = frame.index;
                        if let Some(texture) = &mut self.texture {
                            texture.set(frame.image, TextureOptions::LINEAR);
                        } else {
                            self.texture = Some(ui.ctx().load_texture(
                                "guide-video",
                                frame.image,
                                TextureOptions::LINEAR,
                            ));
                            if ui.style().animation_time > 0.0 {
                                self.playing = Some(Instant::now());
                            }
                        }
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.failed = true,
            }
        }
        if self.failed {
            self.worker = None;
            self.texture = None;
            icons::paint(ui, "play", rect.center(), 28.0, Color32::WHITE);
            if response.on_hover_text(view.t("common.retry")).clicked() {
                *self = Self {
                    retry: true,
                    ..Self::default()
                };
                view.actions.invalidate.push(id);
                ui.ctx().request_repaint();
            }
            return;
        }
        let mut seeking = false;
        let now = Instant::now();
        let mut time = self.playing.map_or(self.position, |started| {
            (self.position + now.duration_since(started).as_secs_f32()) % self.duration
        });
        if let Some(texture) = &self.texture {
            painter.image(
                texture.id(),
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            let mut track = rect.shrink(12.0);
            track.min.y = track.max.y - 22.0;
            track.min.x += 26.0;
            let seek = ui.interact(track, response.id.with("seek"), Sense::click_and_drag());
            // A click can be released after hover has moved away. Handle it
            // independently of overlay visibility, before painting the icon.
            if seek.dragged() || seek.clicked() {
                if let Some(point) = seek.interact_pointer_pos() {
                    time = ((point.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0)
                        * self.duration;
                    seeking = true;
                    self.position = time;
                    self.playing = self.playing.map(|_| now);
                    ui.ctx().request_repaint();
                }
            } else if response.clicked() {
                self.position = time;
                self.playing = self.playing.is_none().then_some(now);
                response.request_focus();
                ui.ctx().request_repaint();
            }
            if response.hovered()
                || response.clicked()
                || seek.hovered()
                || seeking
                || self.playing.is_none()
                || response.has_focus()
            {
                let mut background = rect;
                background.min.y = track.top() - 7.0;
                painter.rect_filled(background, 0, Color32::from_black_alpha(155));
                let center = track.left_center() - vec2(18.0, 0.0);
                if self.playing.is_some() {
                    for x in [-3.0, 3.0] {
                        painter.rect_filled(
                            egui::Rect::from_center_size(center + vec2(x, 0.0), vec2(3.0, 12.0)),
                            1,
                            Color32::WHITE,
                        );
                    }
                } else {
                    icons::paint(ui, "play", center, 16.0, Color32::WHITE);
                }
                let end = track.left() + track.width() * (time / self.duration).clamp(0.0, 1.0);
                painter.hline(track.x_range(), track.center().y, (3.0, Color32::GRAY));
                painter.hline(track.left()..=end, track.center().y, (3.0, Color32::WHITE));
                painter.circle_filled(egui::pos2(end, track.center().y), 4.0, Color32::WHITE);
            }
        } else {
            ui.put(
                egui::Rect::from_center_size(rect.center(), vec2(26.0, 26.0)),
                egui::Spinner::new(),
            );
        }
        let target = self
            .timestamps
            .partition_point(|stamp| *stamp <= time)
            .max(1) as u32;
        #[cfg(feature = "desktop-qa")]
        if self.texture.is_some() {
            self.mark_progress(ui, id, &response, time, target);
        }
        if let Some(worker) = &mut self.worker {
            let pixels = ((width * ui.ctx().pixels_per_point()).round() as usize).clamp(2, 1600);
            // Textures are already scaled by the painter. A resize alone does not
            // require decoding the same sample again, even while paused.
            if let Some(pending) = worker.pending {
                if (seeking || self.playing.is_none()) && pending != target {
                    worker.cancel.store(true, Ordering::Release);
                }
            } else if target != self.displayed {
                worker.cancel.store(false, Ordering::Release);
                if let Some(frame) = worker.skipped.take().filter(|frame| frame.index == target) {
                    if let Some(texture) = &mut self.texture {
                        texture.set(frame.image, TextureOptions::LINEAR);
                        self.displayed = target;
                    }
                    ui.ctx().request_repaint();
                } else if worker.requests.try_send((target, pixels)).is_ok() {
                    worker.pending = Some(target);
                } else {
                    ui.ctx().request_repaint();
                }
            } else if self.playing.is_some() {
                let next = self
                    .timestamps
                    .get(target as usize)
                    .copied()
                    .unwrap_or(self.duration);
                ui.ctx().request_repaint_after(Duration::from_secs_f32(
                    (next - time).clamp(0.001, 1.0),
                ));
            }
        }
    }
}

struct Frame {
    image: ColorImage,
    duration: f32,
    timestamps: Arc<[f32]>,
    index: u32,
}

struct Worker {
    requests: SyncSender<(u32, usize)>,
    frames: Receiver<Option<Frame>>,
    cancel: Arc<AtomicBool>,
    pending: Option<u32>,
    skipped: Option<Frame>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        // The request sender drops immediately after this method, waking recv.
        // Joining on the paint thread would stall navigation during an H.264 call.
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = std::thread::Builder::new()
                .name("guide-video-cleanup".into())
                .spawn(move || {
                    let _ = thread.join();
                });
        }
    }
}

impl Worker {
    fn start(ctx: &Context, path: &str) -> Option<Self> {
        let (requests, requested) = mpsc::sync_channel(1);
        let (decoded, frames) = mpsc::sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let stopped = cancel.clone();
        let path = path.to_owned();
        let context = ctx.clone();
        let thread = std::thread::Builder::new()
            .name("guide-video".into())
            .spawn(move || {
                // The guide owns a single player. Give a departing decoder time
                // to release the previous full-resolution reference pictures.
                static DECODER: std::sync::Mutex<()> = std::sync::Mutex::new(());
                let _guard = loop {
                    if stopped.load(Ordering::Acquire) {
                        return;
                    }
                    match DECODER.try_lock() {
                        Ok(guard) => break guard,
                        Err(std::sync::TryLockError::Poisoned(error)) => break error.into_inner(),
                        Err(std::sync::TryLockError::WouldBlock) => {
                            std::thread::park_timeout(Duration::from_millis(10))
                        }
                    }
                };
                if !stopped.load(Ordering::Acquire) {
                    let _ = decode(&path, requested, decoded, &stopped, &context);
                    context.request_repaint();
                }
            })
            .ok()?;
        Some(Self {
            requests,
            frames,
            cancel,
            pending: None,
            skipped: None,
            thread: Some(thread),
        })
    }
}

fn decoder() -> Option<Decoder> {
    let config = DecoderConfig::new().flush_after_decode(Flush::NoFlush);
    Decoder::with_api_config(openh264::OpenH264API::from_source(), config).ok()
}

fn decode(
    path: &str,
    requests: Receiver<(u32, usize)>,
    frames: SyncSender<Option<Frame>>,
    stopped: &AtomicBool,
    ctx: &Context,
) -> Option<()> {
    let file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let mut movie = mp4::Mp4Reader::read_header(BufReader::new(file), size).ok()?;
    let track = movie
        .tracks()
        .values()
        .find(|track| matches!(track.media_type(), Ok(mp4::MediaType::H264)))?;
    let id = track.track_id();
    let duration = track.duration().as_secs_f32();
    let count = track.sample_count();
    if !duration.is_finite() || duration <= 0.0 || count == 0 || count > 36_000 {
        return None;
    }
    let table = &track.trak.mdia.minf.stbl;
    // Expand decoding times once, then apply composition offsets and sort into
    // the presentation order emitted by OpenH264 (including reordered B frames).
    let mut starts = Vec::with_capacity(count as usize);
    let mut ticks = 0_i64;
    for entry in &table.stts.entries {
        if stopped.load(Ordering::Acquire)
            || entry.sample_count as usize > count as usize - starts.len()
        {
            return None;
        }
        for _ in 0..entry.sample_count {
            starts.push(ticks);
            ticks += i64::from(entry.sample_delta);
        }
    }
    if starts.len() != count as usize || ticks == 0 {
        return None;
    }
    if let Some(offsets) = &table.ctts {
        let mut cursor = 0;
        for entry in &offsets.entries {
            let end = cursor + entry.sample_count as usize;
            for start in starts.get_mut(cursor..end)? {
                *start += i64::from(entry.sample_offset);
            }
            cursor = end;
        }
        starts.sort_unstable();
    }
    let origin = starts[0];
    let timestamps: Arc<[f32]> = starts
        .into_iter()
        .map(|stamp| ((stamp - origin) as f64 * f64::from(duration) / ticks as f64) as f32)
        .collect::<Vec<_>>()
        .into();
    let keyframes = table
        .stss
        .as_ref()
        .map(|entry| entry.entries.clone())
        .unwrap_or_default();
    let length_size = usize::from(table.stsd.avc1.as_ref()?.avcc.length_size_minus_one) + 1;
    let mut header = Vec::new();
    for parameter in [
        track.sequence_parameter_set().ok()?,
        track.picture_parameter_set().ok()?,
    ] {
        header.extend_from_slice(&[0, 0, 0, 1]);
        header.extend_from_slice(parameter);
    }
    let mut codec = decoder()?;
    let mut next = 1;
    let mut displayed = 0;
    let mut packet = Vec::new();
    let mut reset = false;
    let mut tail = std::collections::VecDeque::new();
    while let Ok((target, width)) = requests.recv() {
        let key = keyframes.partition_point(|frame| *frame <= target);
        let key = keyframes[..key].last().copied().unwrap_or(1);
        if key == 0 || target == 0 || target > count {
            return None;
        }
        if reset || target < displayed || key > next {
            codec = decoder()?;
            next = key;
            displayed = key - 1;
            tail.clear();
            reset = false;
        }
        let mut result = None;
        while displayed < target && !stopped.load(Ordering::Acquire) {
            if let Some(image) = tail.pop_front() {
                displayed += 1;
                if displayed == target {
                    result = Some(image);
                }
                continue;
            }
            if next > count {
                // A flush consumes all remaining pictures. Keep the small delayed
                // tail so the next forward request does not replay the last GOP.
                for frame in codec.flush_remaining().ok()? {
                    let Some(image) = scaled(&frame, width, stopped) else {
                        break;
                    };
                    tail.push_back(image);
                }
                if tail.is_empty() && !stopped.load(Ordering::Acquire) {
                    return None;
                }
                continue;
            }
            let sample = movie.read_sample(id, next).ok()??;
            packet.clear();
            if sample.is_sync || next == key {
                packet.extend_from_slice(&header);
            }
            let mut bytes = sample.bytes.as_ref();
            while !bytes.is_empty() && !stopped.load(Ordering::Acquire) {
                let size = bytes
                    .get(..length_size)?
                    .iter()
                    .fold(0usize, |value, &byte| (value << 8) | byte as usize);
                bytes = bytes.get(length_size..)?;
                packet.extend_from_slice(&[0, 0, 0, 1]);
                packet.extend_from_slice(bytes.get(..size)?);
                bytes = bytes.get(size..)?;
            }
            if stopped.load(Ordering::Acquire) {
                break;
            }
            next += 1;
            if let Some(frame) = codec.decode(&packet).ok()? {
                displayed += 1;
                if displayed == target {
                    result = scaled(&frame, width, stopped);
                }
            }
        }
        let reply = if stopped.load(Ordering::Acquire) {
            reset = true;
            None
        } else {
            Some(Frame {
                image: result?,
                duration,
                timestamps: timestamps.clone(),
                index: target,
            })
        };
        frames.try_send(reply).ok()?;
        ctx.request_repaint();
    }
    Some(())
}

// Convert only the pixels needed by the viewport. The original 3420 × 2224
// screencasts would require a 29 MiB RGBA allocation per unscaled frame.
fn scaled(frame: &impl YUVSource, width: usize, stopped: &AtomicBool) -> Option<ColorImage> {
    let (w, h) = frame.dimensions();
    if w == 0 || h == 0 || stopped.load(Ordering::Acquire) {
        return None;
    }
    let height = (width * h / w).max(1);
    let (sy, su, sv) = frame.strides();
    let (y, u, v) = (frame.y(), frame.u(), frame.v());
    let mut pixels = Vec::with_capacity(width * height);
    let component = |value: i32| ((value + 128) >> 8).clamp(0, 255) as u8;
    for row in 0..height {
        if stopped.load(Ordering::Acquire) {
            return None;
        }
        let source_y = (2 * row + 1) * h / (2 * height);
        for col in 0..width {
            let x = (2 * col + 1) * w / (2 * width);
            let luma = 298 * (i32::from(y[source_y * sy + x]) - 16);
            let cb = i32::from(u[source_y / 2 * su + x / 2]) - 128;
            let cr = i32::from(v[source_y / 2 * sv + x / 2]) - 128;
            pixels.push(Color32::from_rgb(
                component(luma + 409 * cr),
                component(luma - 100 * cb - 208 * cr),
                component(luma + 516 * cb),
            ));
        }
    }
    Some(ColorImage::new([width, height], pixels))
}

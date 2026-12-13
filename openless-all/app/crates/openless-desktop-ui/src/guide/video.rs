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
    last_request: Option<(u32, usize)>,
}

pub(super) fn preload(view: &mut View<'_>, id: &'static str) {
    view.query(id, MEDIA, json!({"id": id, "retry": false}));
}

impl Player {
    pub(super) fn show(&mut self, ui: &mut Ui, view: &mut View<'_>, id: &'static str) {
        view.query(id, MEDIA, json!({"id": id, "retry": self.retry}));
        if self.texture.is_none() && !self.poster_loaded && !self.failed {
            const POSTER: &str = "desktop_tutorial_poster";
            view.query(POSTER, POSTER, json!({"id":id}));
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
        let (rect, response) = ui.allocate_exact_size(vec2(width, width / ASPECT), Sense::click());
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
                Ok(frame) => {
                    self.poster = None;
                    worker.pending = false;
                    self.duration = frame.duration;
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
        let mut time = self.position;
        if let Some(started) = self.playing {
            time = (time + started.elapsed().as_secs_f32()) % self.duration.max(0.001);
        }
        if let Some(texture) = &self.texture {
            #[cfg(feature = "desktop-qa")]
            crate::qa::button(ui.ctx(), id, &response);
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
            if response.hovered()
                || seek.hovered()
                || seek.dragged()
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
                if seek.dragged() || seek.clicked() {
                    if let Some(point) = seek.interact_pointer_pos() {
                        time = ((point.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0)
                            * self.duration;
                        self.position = time;
                        self.playing = self.playing.map(|_| Instant::now());
                    }
                } else if response.clicked() {
                    self.position = time;
                    self.playing = self.playing.is_none().then(Instant::now);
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
        if let Some(worker) = &mut self.worker {
            let pixels = ((width * ui.ctx().pixels_per_point()).round() as usize).clamp(2, 1600);
            let request = ((time * 60.0) as u32, pixels);
            if !worker.pending && self.last_request != Some(request) {
                worker.pending = worker.requests.try_send(request).is_ok();
                self.last_request = Some(request);
            }
            if self.playing.is_some() && !worker.pending {
                ui.ctx()
                    .request_repaint_after(Duration::from_secs_f32(1.0 / 60.0));
            }
        }
    }
}

struct Frame {
    image: ColorImage,
    duration: f32,
}

struct Worker {
    requests: SyncSender<(u32, usize)>,
    frames: Receiver<Frame>,
    stopped: Arc<AtomicBool>,
    pending: bool,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
    }
}

impl Worker {
    fn start(ctx: &Context, path: &str) -> Option<Self> {
        let (requests, requested) = mpsc::sync_channel(1);
        let (decoded, frames) = mpsc::sync_channel(1);
        let stopped = Arc::new(AtomicBool::new(false));
        let cancel = stopped.clone();
        let path = path.to_owned();
        let context = ctx.clone();
        std::thread::Builder::new()
            .name("guide-video".into())
            .spawn(move || {
                let _ = decode(&path, requested, decoded, &cancel, &context);
                context.request_repaint();
            })
            .ok()?;
        Some(Self {
            requests,
            frames,
            stopped,
            pending: false,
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
    frames: SyncSender<Frame>,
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
    while let Ok((tick, width)) = requests.recv() {
        let target = ((tick as f32 * count as f32 / (60.0 * duration)) as u32 + 1).min(count);
        let key = keyframes
            .iter()
            .rev()
            .copied()
            .find(|frame| *frame <= target)
            .unwrap_or(1);
        if target <= displayed || key > next {
            codec = decoder()?;
            next = key;
            displayed = key - 1;
        }
        let mut result = None;
        while displayed < target && next <= count {
            if stopped.load(Ordering::Acquire) {
                return None;
            }
            let sample = movie.read_sample(id, next).ok()??;
            packet.clear();
            if sample.is_sync || next == key {
                packet.extend_from_slice(&header);
            }
            let mut bytes = sample.bytes.as_ref();
            while !bytes.is_empty() {
                let size = bytes
                    .get(..length_size)?
                    .iter()
                    .fold(0usize, |value, &byte| (value << 8) | byte as usize);
                bytes = bytes.get(length_size..)?;
                packet.extend_from_slice(&[0, 0, 0, 1]);
                packet.extend_from_slice(bytes.get(..size)?);
                bytes = bytes.get(size..)?;
            }
            next += 1;
            if let Some(frame) = codec.decode(&packet).ok()? {
                displayed += 1;
                if displayed == target {
                    result = Some(scaled(&frame, width));
                }
            }
        }
        if result.is_none() {
            for frame in codec.flush_remaining().ok()? {
                displayed += 1;
                if displayed == target || result.is_none() {
                    result = Some(scaled(&frame, width));
                }
            }
            next = count + 1;
            displayed = count;
        }
        frames
            .send(Frame {
                image: result?,
                duration,
            })
            .ok()?;
        ctx.request_repaint();
    }
    Some(())
}

// Convert only the pixels needed by the viewport. The original 3420 × 2224
// screencasts would require a 29 MiB RGBA allocation per unscaled frame.
fn scaled(frame: &impl YUVSource, width: usize) -> ColorImage {
    let (w, h) = frame.dimensions();
    let height = (width * h / w).max(1);
    let (sy, su, sv) = frame.strides();
    let (y, u, v) = (frame.y(), frame.u(), frame.v());
    let mut pixels = Vec::with_capacity(width * height);
    let component = |value: i32| ((value + 128) >> 8).clamp(0, 255) as u8;
    for row in 0..height {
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
    ColorImage::new([width, height], pixels)
}

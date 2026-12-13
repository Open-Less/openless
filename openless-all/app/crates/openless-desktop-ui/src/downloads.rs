use crate::{icons, ui as design, View};
use egui::{vec2, Align2, Area, Color32, Id, Order, Rect, Sense, Ui};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::time::{Duration, Instant};

const CANCEL: &str = "desktop_model_cancel";
const MODELS: &str = "experimental_asr_status";
const ENABLE: &str = "experimental_asr_set_enabled";
const EXPERIMENTAL: [(&str, &str, &str); 3] = [
    ("experimental-textstream-qwen3", "text-stream", "TextStream"),
    (
        "experimental-sensevoice-small",
        "sense-voice",
        "SenseVoice Small",
    ),
    (
        "experimental-embedding-gemma-en",
        "embedding-gemma",
        "Embedding Gemma",
    ),
];

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Source {
    Sherpa,
    Foundry,
    Generic,
    Experimental,
    Resource,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Downloading,
    Preparing,
    Ready,
    Failed,
}

impl Phase {
    fn active(self) -> bool {
        matches!(self, Self::Downloading | Self::Preparing)
    }
}

struct Job {
    source: Source,
    id: String,
    generation: u64,
    phase: Phase,
    percent: Option<f64>,
    cancel_before: Option<u64>,
    cancel_failed: bool,
    expires: Option<Instant>,
    hidden: bool,
    resource_bytes: u64,
}

#[derive(Default)]
pub(crate) struct Downloads {
    jobs: Vec<Job>,
    // Model progress can arrive after the terminal event. Only Started reopens it.
    closed: HashSet<(Source, String)>,
    generation: u64,
    foundry_preparing: Option<String>,
    model_revision: u64,
    poll_at: Option<Instant>,
}

fn outcome(phase: &str) -> Option<Phase> {
    match phase {
        "finished" => Some(Phase::Ready),
        "failed" => Some(Phase::Failed),
        _ => None,
    }
}

fn percent(bytes: u64, total: u64) -> Option<f64> {
    (total > 0).then(|| bytes.min(total) as f64 / total as f64 * 100.0)
}

impl Downloads {
    fn track(
        &mut self,
        source: Source,
        id: &str,
        phase: Phase,
        value: Option<f64>,
        restart: bool,
    ) -> &mut Job {
        let existing = self
            .jobs
            .iter()
            .position(|job| job.source == source && job.id == id);
        if let Some(index) = existing {
            if !restart && self.jobs[index].phase.active() {
                let job = &mut self.jobs[index];
                job.phase = phase;
                job.percent = value;
                return job;
            }
            self.jobs.remove(index);
        }
        self.generation += 1;
        self.jobs.push(Job {
            source,
            id: id.to_owned(),
            generation: self.generation,
            phase,
            percent: value,
            cancel_before: None,
            cancel_failed: false,
            expires: None,
            hidden: false,
            resource_bytes: 0,
        });
        self.jobs.last_mut().expect("just inserted a download")
    }

    fn finish(&mut self, source: Source, id: &str, outcome: Option<Phase>) {
        let Some(index) = self
            .jobs
            .iter()
            .position(|job| job.source == source && job.id == id && job.phase.active())
        else {
            return;
        };
        let job = &mut self.jobs[index];
        let Some(phase) = outcome.filter(|_| job.cancel_before.is_none() && !job.hidden) else {
            self.jobs.remove(index);
            return;
        };
        job.phase = phase;
        job.percent = None;
        job.cancel_failed = false;
        let duration = if phase == Phase::Ready { 3500 } else { 8000 };
        job.expires = Some(Instant::now() + Duration::from_millis(duration));
        if phase == Phase::Ready {
            // The notification center replaces an earlier transient success.
            let keep = job.generation;
            self.jobs
                .retain(|entry| entry.phase != Phase::Ready || entry.generation == keep);
        }
    }

    pub(crate) fn local(&mut self, payload: Value) {
        let source = match payload["runtime"].as_str() {
            Some("sherpa_onnx") => Source::Sherpa,
            Some("foundry") => Source::Foundry,
            Some("generic") => Source::Generic,
            _ => return,
        };
        let Some(phase) = payload["phase"].as_str() else {
            return;
        };
        if source == Source::Foundry && payload["modelAlias"].is_string() {
            self.foundry(&payload, phase);
            return;
        }
        let Some(id) = payload["modelId"]
            .as_str()
            .filter(|id| !id.trim().is_empty())
        else {
            return;
        };
        if EXPERIMENTAL.iter().any(|&(download, _, _)| download == id) {
            // A complete file transfer can still be followed by a failed installation.
            if phase != "progress" || self.poll_at.is_none() {
                self.poll_at = Some(Instant::now());
            }
            return;
        }
        if source == Source::Foundry && self.foundry_preparing.as_deref() == Some(id) {
            // The last byte precedes runtime load. Wait for the preparation result.
            return;
        }
        let key = (source, id.to_owned());
        match phase {
            "finished" | "failed" | "cancelled" => {
                self.closed.insert(key);
                self.finish(source, id, outcome(phase));
            }
            "started" | "progress" => {
                let restart = phase == "started";
                if restart {
                    self.closed.remove(&key);
                } else if self.closed.contains(&key) {
                    return;
                }
                let value = percent(
                    payload["bytesDownloaded"].as_u64().unwrap_or_default(),
                    payload["bytesTotal"].as_u64().unwrap_or_default(),
                );
                self.track(source, id, Phase::Downloading, value, restart);
            }
            _ => {}
        }
    }

    fn foundry(&mut self, payload: &Value, phase: &str) {
        let Some(alias) = payload["modelAlias"]
            .as_str()
            .filter(|id| !id.trim().is_empty())
        else {
            return;
        };
        let source = Source::Foundry;
        match phase {
            "runtime" | "model" | "load" => {
                if self.foundry_preparing.as_deref() != Some(alias) {
                    if let Some(previous) = self.foundry_preparing.replace(alias.to_owned()) {
                        self.finish(source, &previous, None);
                        self.closed.insert((source, previous));
                    }
                }
                let state = if phase == "model" {
                    Phase::Downloading
                } else {
                    Phase::Preparing
                };
                let value = payload["percent"].as_f64().map(|n| n.clamp(0.0, 100.0));
                self.track(source, alias, state, value, false);
            }
            "finished" | "failed" | "cancelled"
                if self.foundry_preparing.as_deref() == Some(alias) =>
            {
                self.foundry_preparing = None;
                self.closed.insert((source, alias.to_owned()));
                self.finish(source, alias, outcome(phase));
            }
            _ => {}
        }
    }

    pub(crate) fn general(&mut self, payload: Value) {
        let Some(id) = payload["resourceId"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
        else {
            return;
        };
        let Some(bytes) = payload["completedBytes"].as_u64() else {
            return;
        };
        let total = payload["totalBytes"].as_u64().unwrap_or_default();
        let done = total > 0 && bytes >= total;
        let previous = self
            .jobs
            .iter()
            .find(|job| job.source == Source::Resource && job.id == id);
        if done && previous.is_none_or(|job| !job.phase.active()) {
            return;
        }
        let restarted = previous.is_some_and(|job| bytes < job.resource_bytes);
        let job = self.track(
            Source::Resource,
            id,
            Phase::Downloading,
            percent(bytes, total),
            restarted,
        );
        job.resource_bytes = bytes;
        // This event has no failure/cancellation phase. Retire stale notices silently.
        job.expires = Some(Instant::now() + Duration::from_secs(30));
        if done {
            self.finish(Source::Resource, id, Some(Phase::Ready));
        }
    }

    fn experimental(&mut self, ui: &Ui, view: &mut View<'_>, now: Instant) {
        if !cfg!(target_os = "macos") {
            return;
        }
        view.read(MODELS);
        let revision = view.revision(MODELS);
        if self.model_revision != revision {
            self.model_revision = revision;
            if let Some(models) = view.data(MODELS).as_array() {
                for (_, id, _) in EXPERIMENTAL {
                    let source = Source::Experimental;
                    let Some(model) = models
                        .iter()
                        .find(|row| row["model"] == id && row["enabled"] == true)
                    else {
                        self.finish(source, id, None);
                        continue;
                    };
                    match model["phase"].as_str() {
                        Some("preparing") => {
                            self.track(source, id, Phase::Preparing, None, false);
                        }
                        Some("downloading") => {
                            let value = percent(
                                model["downloadedBytes"].as_u64().unwrap_or_default(),
                                model["totalBytes"].as_u64().unwrap_or_default(),
                            );
                            self.track(source, id, Phase::Downloading, value, false);
                        }
                        Some("ready")
                            if model["channelId"].as_str().is_some_and(|id| !id.is_empty()) =>
                        {
                            self.finish(source, id, Some(Phase::Ready))
                        }
                        Some("failed") => self.finish(source, id, Some(Phase::Failed)),
                        _ => self.finish(source, id, None),
                    }
                }
            }
        }
        let active = self
            .jobs
            .iter()
            .any(|job| job.source == Source::Experimental && job.phase.active());
        if active && self.poll_at.is_none() {
            self.poll_at = Some(now + Duration::from_secs(1));
        }
        if let Some(next) = self.poll_at {
            if now < next {
                ui.ctx().request_repaint_after(next - now);
            } else if !view.loading(MODELS) {
                self.poll_at = None;
                view.actions.invalidate.push(MODELS);
                ui.ctx().request_repaint();
            }
        }
    }

    pub(crate) fn show(&mut self, ui: &Ui, view: &mut View<'_>) {
        let now = Instant::now();
        self.experimental(ui, view, now);
        self.jobs
            .retain(|job| job.expires.is_none_or(|until| until > now));
        if let Some(next) = self.jobs.iter().filter_map(|job| job.expires).min() {
            ui.ctx().request_repaint_after(next - now);
        }
        if self.jobs.iter().all(|job| job.hidden) {
            return;
        }
        let bounds = ui.ctx().content_rect();
        let width = (bounds.width() - 28.0).min(356.0);
        if width < 72.0 || bounds.height() < 48.0 {
            return;
        }
        let allow_actions = ui.memory(|memory| memory.allows_interaction(ui.layer_id()))
            && view.actions.confirm.is_none();
        let mut dismiss = None;
        Area::new(Id::unique("global-download-progress"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_TOP, [0.0, 8.0])
            .movable(false)
            .show(ui.ctx(), |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 10.0;
                egui::ScrollArea::vertical()
                    .id_salt("download-notices")
                    .max_height((bounds.height() - 24.0).min((bounds.height() * 0.48).max(90.0)))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for job in self.jobs.iter_mut().rev() {
                            if job.hidden {
                                continue;
                            }
                            ui.push_id(job.generation, |ui| {
                                if job.card(ui, view, allow_actions) {
                                    dismiss = Some(job.generation);
                                }
                            });
                        }
                    });
            });
        if let Some(generation) = dismiss {
            self.jobs.retain_mut(|job| {
                if job.generation != generation {
                    return true;
                }
                if !job.phase.active() {
                    return false;
                }
                if job.source == Source::Generic {
                    self.closed.insert((job.source, job.id.clone()));
                    return false;
                }
                job.hidden = true;
                true
            });
            ui.ctx().request_repaint();
        }
    }
}

impl Job {
    fn name(&self) -> &str {
        if self.source == Source::Experimental {
            if let Some((_, _, name)) = EXPERIMENTAL.iter().find(|(_, id, _)| *id == self.id) {
                return name;
            }
        }
        &self.id
    }

    fn cancel_command(&self) -> Option<&'static str> {
        match self.source {
            Source::Sherpa => Some(CANCEL),
            Source::Foundry if cfg!(windows) => Some(CANCEL),
            Source::Experimental => Some(ENABLE),
            _ => None,
        }
    }

    fn cancel(&mut self, view: &mut View<'_>, command: &'static str) {
        self.cancel_before = Some(view.success(command));
        self.cancel_failed = false;
        if self.source == Source::Experimental {
            view.run(
                ENABLE,
                json!({"model":self.id,"enabled":false}),
                &[MODELS, "list_channels", "get_credentials"],
            );
        } else {
            let runtime = if self.source == Source::Foundry {
                "foundry"
            } else {
                "sherpa_onnx"
            };
            view.run(
                CANCEL,
                json!({"runtime":runtime,"modelAlias":self.id}),
                &["models.sherpa", "models.foundry"],
            );
        }
    }

    fn card(&mut self, ui: &mut Ui, view: &mut View<'_>, allow_actions: bool) -> bool {
        let active = self.phase.active();
        let command = self.cancel_command().filter(|_| active);
        if let (Some(command), Some(before)) = (command, self.cancel_before) {
            if !view.busy(command) && view.success(command) == before {
                self.cancel_before = None;
                self.cancel_failed = true;
            }
        }
        let cancelling = self.cancel_before.is_some();
        let name = self.name();
        let message = if cancelling {
            view.t("localAsr.cancellingDownload").to_owned()
        } else {
            match self.phase {
                Phase::Downloading => view
                    .t("modelDownloads.downloading")
                    .replace("{{name}}", name),
                Phase::Preparing => view.t("modelDownloads.preparing").replace("{{name}}", name),
                Phase::Ready if self.source == Source::Resource => {
                    format!("{} · {name}", view.t("localAsr.downloadedBadge"))
                }
                Phase::Ready => view.t("modelDownloads.ready").replace("{{name}}", name),
                Phase::Failed => view.t("localAsr.downloadFailed").to_owned(),
            }
        };
        let description = if self.phase == Phase::Failed {
            Some(name)
        } else if self.cancel_failed {
            Some(view.t("common.operationFailed"))
        } else {
            None
        };
        let width = ui.available_width();
        let height = 60.0
            + if active && description.is_some() {
                18.0
            } else {
                0.0
            };
        let (_, rect) = ui.allocate_space(vec2(width, height));
        let painter = ui.painter();
        painter.rect_filled(rect, 24, ui.visuals().window_fill());
        painter.rect_stroke(
            rect,
            24,
            ui.visuals().window_stroke,
            egui::StrokeKind::Inside,
        );
        let mut body = rect.shrink(12.0);
        if width >= 235.0 {
            let tile =
                Rect::from_center_size(body.left_center() + vec2(18.0, 0.0), vec2(36.0, 36.0));
            let (icon, fill, ink) = match self.phase {
                Phase::Ready => ("check", Color32::from_rgb(40, 175, 85), Color32::WHITE),
                Phase::Failed => ("alert", ui.visuals().warn_fg_color, Color32::BLACK),
                _ => (
                    "download",
                    ui.visuals().widgets.inactive.weak_bg_fill,
                    design::secondary(ui),
                ),
            };
            painter.rect_filled(tile, 12, fill);
            icons::paint(ui, icon, tile.center(), 19.0, ink);
            body.min.x += 42.0;
        }
        let button =
            Rect::from_center_size(body.right_center() - vec2(16.0, 0.0), vec2(32.0, 32.0));
        body.max.x = button.left() - 6.0;
        let mut title = Rect::from_min_size(body.min, vec2(body.width(), 18.0));
        if !active && description.is_none() {
            title.set_center(body.center());
        }
        let font = design::medium(12.0);
        let ink = ui.visuals().text_color();
        let mut tooltip = message.clone();
        if let Some(value) = self.percent.filter(|_| !cancelling) {
            let digits = if value > 0.0 && value < 1.0 {
                "<1".to_owned()
            } else {
                value.floor().to_string()
            };
            let space = if matches!(view.locale, "de" | "es" | "fr") {
                "\u{a0}"
            } else {
                ""
            };
            let label = format!(" · {digits}{space}%");
            tooltip.push_str(&label);
        }
        let full_width = painter
            .layout_no_wrap(tooltip.clone(), font.clone(), ink)
            .size()
            .x;
        if full_width <= title.width() {
            painter.text(title.center(), Align2::CENTER_CENTER, &tooltip, font, ink);
        } else {
            // Preserve the numeric portion when the localized model name is elided.
            let suffix = &tooltip[message.len()..];
            if !suffix.is_empty() && title.width() > 70.0 {
                let percent = painter.text(
                    title.right_center(),
                    Align2::RIGHT_CENTER,
                    suffix,
                    font.clone(),
                    ink,
                );
                title.max.x = percent.left() - 2.0;
            }
            design::line(ui, title, &message, font, ink);
        }
        if let Some(text) = description {
            let subtitle = Rect::from_min_size(title.left_bottom(), vec2(body.width(), 18.0));
            design::line(
                ui,
                subtitle,
                text,
                design::medium(12.0),
                ui.visuals().weak_text_color(),
            );
            tooltip.push('\n');
            tooltip.push_str(text);
        }
        if active {
            let track = Rect::from_center_size(
                body.center_bottom() - vec2(0.0, 5.0),
                vec2(body.width().clamp(1.0, 184.0), 4.0),
            );
            painter.rect_filled(track, 2, design::dim(ui).gamma_multiply(0.3));
            let mut fill = track;
            if let Some(percent) = self.percent {
                fill.set_width(track.width() * (percent / 100.0) as f32);
            } else {
                fill.set_width(track.width() * 0.36);
                let offset = if ui.style().animation_time > 0.0 {
                    ui.ctx().request_repaint_after_secs(1.0 / 30.0);
                    (ui.ctx().time() * 3.0).sin() as f32 * 0.5 + 0.5
                } else {
                    0.5
                };
                fill = fill.translate(vec2((track.width() - fill.width()) * offset, 0.0));
            }
            painter.rect_filled(fill, 2, ui.visuals().hyperlink_color);
        }
        let status = ui.interact(body, ui.scope_id().with("message"), Sense::hover());
        status.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, tooltip.as_str()));
        status.on_hover_text(tooltip);
        let label = if command.is_some() {
            view.t("localAsr.cancelDownloadTitle")
                .replace("{{name}}", name)
        } else {
            view.t("common.close").to_owned()
        };
        let enabled = allow_actions
            && !cancelling
            && !command.is_some_and(|key| view.busy(key))
            && !(self.source == Source::Experimental
                && active
                && view.busy("experimental_asr_delete"));
        let mut action = design::child(ui, button, "download-action");
        if design::icon_button(&mut action, "close", &label, 32.0, enabled).clicked() && enabled {
            if let Some(command) = command {
                self.cancel(view, command);
            } else {
                return true;
            }
        }
        false
    }
}

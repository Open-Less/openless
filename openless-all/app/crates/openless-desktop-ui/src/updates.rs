//! One update presentation for the native main window, including checks from Settings.
use crate::{ui as design, View};
use egui::{Align2, Area, Id, Order, ProgressBar, Ui};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const CHECK: &str = "desktop_check_update";
const STATUS: &str = "desktop_update_status";
const ACTION: &str = "desktop_update_action";
const CAPS: &str = "get_platform_capabilities";
const STARTUP: Duration = Duration::from_secs(4);
const INTERVAL: Duration = Duration::from_secs(3600);
const POLL: Duration = Duration::from_millis(200);

fn supported(view: &View<'_>) -> bool {
    cfg!(any(target_os = "macos", windows))
        && view.data(CAPS)["supportsAutoUpdate"] == true
        && view.data(CAPS)["linuxHost"] != true
}

fn dialog_status(status: &str) -> bool {
    matches!(
        status,
        "available" | "downloading" | "installing" | "downloaded" | "installError"
    )
}

pub(crate) fn busy(view: &View<'_>) -> bool {
    let status = view.data(STATUS)["status"].as_str().unwrap_or_default();
    view.busy(CHECK)
        || view.loading(CHECK)
        || view.busy(ACTION)
        || status == "checking"
        || dialog_status(status)
}

/// The About button checks stable explicitly. A beta action can request beta
/// independently of the stored channel, including just after a channel switch.
pub(crate) fn check(view: &mut View<'_>, channel: &str) {
    if supported(view) && matches!(channel, "stable" | "beta") && !busy(view) {
        view.run(CHECK, json!({"channel":channel}), &[STATUS]);
    }
}

pub(crate) fn check_button(ui: &mut Ui, view: &mut View<'_>, channel: &str) {
    if !supported(view) {
        return;
    }
    let status = view.data(STATUS);
    let checking = view.busy(CHECK) || view.loading(CHECK) || status["status"] == "checking";
    let label = if checking {
        "settings.about.checkingUpdate"
    } else if channel == "beta" {
        "settings.about.checkBetaUpdateBtn"
    } else {
        "settings.about.checkStableUpdateBtn"
    };
    let fg = design::secondary(ui);
    let icon = egui::Atom::paint(egui::Vec2::splat(13.0), move |ui, args| {
        crate::icons::paint(ui, "refresh", args.rect.center(), 13.0, fg);
    });
    let text = egui::RichText::new(view.t(label))
        .font(design::medium(13.0))
        .color(fg);
    let response = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding = egui::vec2(14.0, 6.0);
            ui.add_enabled(
                !busy(view),
                egui::Button::new((icon, text))
                    .gap(6.0)
                    .fill(ui.visuals().faint_bg_color.gamma_multiply(0.65))
                    .stroke(egui::Stroke::new(0.7, ui.visuals().window_stroke.color))
                    .corner_radius(17)
                    .min_size(egui::vec2(0.0, 32.0))
                    .wrap(),
            )
        })
        .inner;
    if response.clicked() {
        check(view, channel);
    }
    if checking {
        ui.spinner();
    }
}

#[derive(Default)]
pub(crate) struct Updates {
    next_auto: Option<Instant>,
    next_poll: Option<Instant>,
    channel_writes: u64,
    checking: bool,
    visible: bool,
    last_notice: String,
    notice_until: Option<Instant>,
}

impl Updates {
    pub(crate) fn visible(&self) -> bool {
        self.visible
    }

    /// Call once after the workspace and login UI, before submitting View actions.
    pub(crate) fn show(&mut self, ui: &Ui, view: &mut View<'_>, blocked: bool) {
        if !cfg!(any(target_os = "macos", windows)) {
            return;
        }
        view.read(CAPS);
        if !supported(view) {
            self.next_auto = None;
            self.visible = false;
            return;
        }
        view.read(STATUS);
        let now = Instant::now();
        let snapshot = view.data(STATUS);
        let status = snapshot["status"].as_str().unwrap_or("idle");
        // The existing settings mutation invalidates get_update_channel. Wait for
        // the committed value, including when the user has already left Settings.
        let writes = view.success("set_update_channel");
        let switched = self.channel_writes != writes;
        if switched && !view.busy("set_update_channel") {
            view.read("get_update_channel");
            if view.settled("get_update_channel") && !view.loading("get_update_channel") {
                if let Some(channel) = view.data("get_update_channel").as_str() {
                    check(view, channel);
                }
                self.channel_writes = writes;
            }
        }
        let checking = view.busy(CHECK) || view.loading(CHECK);
        if self.checking && !checking {
            self.invalidate(ui, view);
        }
        self.checking = checking;
        if view.prefs()["autoUpdateCheck"] == true {
            let due = self.next_auto.get_or_insert(now + STARTUP);
            if checking {
                *due = now + INTERVAL;
            }
            if now >= *due {
                if !busy(view)
                    && !switched
                    && !view.loading(STATUS)
                    && !view.busy("set_update_channel")
                    && !view.busy("update_setting_fields")
                    && view.settled("get_settings_snapshot")
                {
                    view.run(CHECK, json!({"automatic":true}), &[STATUS]);
                    *due = now + INTERVAL;
                } else if checking || dialog_status(status) || status == "checking" {
                    *due = now + INTERVAL;
                } else {
                    *due = now + Duration::from_secs(1);
                }
            }
            ui.ctx()
                .request_repaint_after(due.saturating_duration_since(now));
        } else {
            self.next_auto = None;
        }

        // Long-running requests are owned by the app. A newly opened helper can
        // resume from the snapshot even when its own Store has no pending write.
        if view.busy(ACTION) || matches!(status, "checking" | "downloading" | "installing") {
            let due = self.next_poll.unwrap_or(now);
            if now >= due && !view.loading(STATUS) {
                self.invalidate(ui, view);
                self.next_poll = Some(now + POLL);
            } else if due > now {
                ui.ctx().request_repaint_after(due - now);
            }
        } else {
            self.next_poll = None;
        }

        if !dialog_status(status) {
            self.visible = false;
            if matches!(status, "none" | "error")
                && snapshot["automatic"] != true
                && !checking
                && !view.loading(STATUS)
            {
                self.notice(ui, view, snapshot, now);
            }
            return;
        }
        if !self.visible
            && (blocked
                || view.actions.confirm.is_some()
                || view.store.error.is_some()
                || egui::Popup::is_any_open(ui.ctx())
                || !ui.memory(|memory| memory.allows_interaction(ui.layer_id())))
        {
            ui.ctx().request_repaint_after(POLL);
            return;
        }
        if matches!(status, "downloading" | "installing")
            && ui.input(|input| input.viewport().close_requested())
        {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        self.visible = true;
        if let Some(action) = dialog(ui, view, status, snapshot) {
            if !view.busy(ACTION) {
                let invalidate: &'static [&'static str] = if action == "install" {
                    &[STATUS, "get_update_channel", "get_settings_snapshot"]
                } else {
                    &[STATUS]
                };
                view.run(
                    ACTION,
                    json!({"operationId":snapshot["operationId"],"action":action}),
                    invalidate,
                );
                self.next_poll = Some(now + POLL);
                ui.ctx().request_repaint();
            }
        }
    }

    fn invalidate(&self, ui: &Ui, view: &mut View<'_>) {
        if !view.loading(STATUS) {
            view.actions.invalidate.push(STATUS);
            ui.ctx().request_repaint();
        }
    }

    fn notice(&mut self, ui: &Ui, view: &View<'_>, snapshot: &Value, now: Instant) {
        let Some(id) = snapshot["operationId"].as_str() else {
            return;
        };
        let failed = snapshot["status"] == "error";
        if self.last_notice != id {
            self.last_notice = id.to_owned();
            self.notice_until = Some(now + Duration::from_millis(if failed { 5000 } else { 2500 }));
        }
        let Some(until) = self.notice_until.filter(|until| *until > now) else {
            return;
        };
        ui.ctx().request_repaint_after(until - now);
        Area::new(Id::unique("update-check-result"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, [0.0, -24.0])
            .interactable(false)
            .show(ui.ctx(), |ui| {
                design::panel(ui).show(ui, |ui| {
                    ui.set_max_width((ui.ctx().content_rect().width() - 72.0).clamp(160.0, 400.0));
                    if failed {
                        ui.colored_label(
                            ui.visuals().error_fg_color,
                            snapshot["errorMessage"]
                                .as_str()
                                .unwrap_or(view.t("settings.about.updateError")),
                        );
                    } else {
                        ui.label(view.t("settings.about.upToDate"));
                    }
                });
            });
    }
}

fn dialog(ui: &Ui, view: &View<'_>, status: &str, snapshot: &Value) -> Option<&'static str> {
    let current = snapshot["currentVersion"].as_str().unwrap_or_default();
    let version = snapshot["version"].as_str().unwrap_or_default();
    let (title, description) = match status {
        "available" if current.contains('-') && !version.contains('-') => (
            "settings.about.updateDialog.stableChannelSwitch.title",
            "settings.about.updateDialog.stableChannelSwitch.desc",
        ),
        "available" => (
            "settings.about.updateDialog.available.title",
            "settings.about.updateDialog.available.desc",
        ),
        "downloading" => (
            "settings.about.updateDialog.downloading.title",
            "settings.about.updateDialog.downloading.desc",
        ),
        "installing" => (
            "settings.about.updateDialog.installing.title",
            "settings.about.updateDialog.installing.desc",
        ),
        "downloaded" => (
            "settings.about.updateDialog.downloaded.title",
            "settings.about.updateDialog.downloaded.desc",
        ),
        "installError" => (
            "settings.about.updateDialog.installError.title",
            "settings.about.updateDialog.installError.desc",
        ),
        _ => return None,
    };
    let detail = view
        .t(description)
        .replace("{{currentVersion}}", current)
        .replace("{{version}}", version)
        .replace(
            "{{error}}",
            snapshot["errorMessage"]
                .as_str()
                .unwrap_or(view.t("settings.about.updateError")),
        );
    let working = matches!(status, "downloading" | "installing");
    let locked = working || view.busy(ACTION) || view.loading(STATUS);
    let mut action = None;
    let closed = design::dialog(ui, "desktop-update", view.t(title), 360.0, |ui| {
        ui.label(detail);
        if let Some(error) = snapshot["actionError"].as_str() {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if working || status == "downloaded" {
            progress(ui, view, status, snapshot);
        }
        ui.add_space(8.0);
        if working {
            let label = if status == "installing" {
                "settings.about.updateDialog.installingLabel"
            } else {
                "settings.about.updateDialog.downloadingLabel"
            };
            ui.add_enabled(false, egui::Button::new(view.t(label)));
            return false;
        }
        let (secondary, primary, next) = match status {
            "available" => (
                "common.cancel",
                "settings.about.updateDialog.install",
                "install",
            ),
            "downloaded" => (
                "settings.about.updateDialog.later",
                "settings.about.updateDialog.restartNow",
                "restart",
            ),
            _ => (
                "common.cancel",
                "settings.about.updateDialog.manualDownload",
                "manual",
            ),
        };
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!locked, egui::Button::new(view.t(secondary)).wrap())
                .clicked()
            {
                action = Some("dismiss");
            }
            let button = egui::Button::new(view.t(primary))
                .wrap()
                .fill(ui.visuals().selection.bg_fill);
            if ui.add_enabled(!locked, button).clicked() {
                action = Some(next);
            }
        });
        false
    });
    if !locked && closed {
        return Some("dismiss");
    }
    action
}

fn progress(ui: &mut Ui, view: &View<'_>, status: &str, snapshot: &Value) {
    let downloaded = snapshot["downloaded"].as_u64().unwrap_or_default();
    let total = snapshot["contentLength"].as_u64().filter(|size| *size > 0);
    let done = status != "downloading";
    let fraction = if done {
        Some(1.0)
    } else {
        total.map(|size| (downloaded as f32 / size as f32).min(1.0))
    };
    if let Some(value) = fraction {
        ui.add(ProgressBar::new(value));
    } else {
        ui.spinner();
    }
    let label = if status == "installing" {
        view.t("settings.about.updateDialog.installingLabel")
            .to_owned()
    } else if let Some(total) = total {
        let percent = (fraction.unwrap_or_default() * 100.0).round() as u32;
        view.t("settings.about.updateDialog.progress")
            .replace("{{progress}}", &percent.to_string())
            .replace("{{downloaded}}", &bytes(downloaded))
            .replace("{{total}}", &bytes(total))
    } else {
        view.t("settings.about.updateDialog.progressUnknown")
            .replace("{{downloaded}}", &bytes(downloaded))
    };
    ui.small(label);
}

fn bytes(size: u64) -> String {
    match size {
        0..=1023 => format!("{size} B"),
        1024..=1_048_575 => format!("{:.1} KB", size as f64 / 1024.0),
        _ => format!("{:.1} MB", size as f64 / 1_048_576.0),
    }
}

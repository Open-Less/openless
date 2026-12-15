//! A saved shortcut does not imply a working macOS event tap.
use crate::{icons, ui as design, View};
use egui::{Frame, Panel, RichText, Ui};
use serde_json::json;

const AX: &str = "check_accessibility_permission";
const TAP: &str = "get_hotkey_status";
const MIC: &str = "check_microphone_permission";

#[derive(Debug, PartialEq, Eq)]
enum Health {
    Checking,
    Accessibility,
    Listener,
    Microphone,
    Ready,
}

fn health(ax: Option<&str>, tap: Option<&str>, mic: Option<&str>) -> Health {
    match (ax, tap, mic) {
        (Some("denied" | "restricted"), _, _) => Health::Accessibility,
        (_, Some("failed"), _) => Health::Listener,
        (_, _, Some("denied" | "restricted" | "notDetermined")) => Health::Microphone,
        (Some("granted" | "notApplicable"), Some("installed"), _) => Health::Ready,
        _ => Health::Checking,
    }
}

#[derive(Default)]
pub(crate) struct Monitor {
    focused: bool,
    next_check: f64,
}

impl Monitor {
    pub(crate) fn show(&mut self, ui: &mut Ui, view: &mut View<'_>) {
        let focused = ui.input(|i| i.focused);
        let now = ui.ctx().time();
        for key in [AX, TAP, MIC] {
            view.read(key);
        }
        let mic = view.data(MIC).as_str();
        let state = health(
            view.data(AX).as_str(),
            view.data(TAP)["state"].as_str(),
            mic,
        );
        // The helper and the process owning the tap have separate focus lifecycles.
        // Read through the host on return, and while its install loop is retrying.
        let retry = focused && state != Health::Ready;
        if (focused && !self.focused) || (retry && now >= self.next_check) {
            for key in [AX, TAP, MIC] {
                if !view.loading(key) {
                    view.actions.invalidate.push(key);
                }
            }
            self.next_check = now + 2.0;
            ui.ctx().request_repaint();
        }
        self.focused = focused;
        if retry {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(
                    (self.next_check - now).clamp(0.05, 2.0),
                ));
        }
        let (title, hint, pane) = match state {
            Health::Checking | Health::Ready => return,
            Health::Accessibility => (
                "settings.permissions.accLabel",
                "settings.shortcuts.descAcc",
                "accessibility",
            ),
            Health::Listener => (
                "settings.permissions.hotkeyFailed",
                "settings.shortcuts.descNoAcc",
                "",
            ),
            Health::Microphone => (
                "settings.permissions.micLabel",
                "settings.permissions.micDesc",
                "microphone",
            ),
        };
        // Reserve space below macOS traffic lights. Keep the warning visible even
        // after onboarding was skipped or an ad-hoc build replaced an older one.
        Panel::bottom("input-health")
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(ui.visuals().panel_fill).inner_margin(10))
            .show(ui, |ui| {
                let color = ui.visuals().warn_fg_color;
                Frame::new()
                    .fill(color.gamma_multiply(0.08))
                    .corner_radius(11)
                    .inner_margin(10)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            icons::icon(ui, "alert", 16.0, color);
                            ui.label(
                                RichText::new(view.t(title))
                                    .font(design::semibold(13.0))
                                    .color(color),
                            );
                            ui.label(RichText::new(view.t(hint)).size(12.5));
                            if pane.is_empty() {
                                if ui.button(view.t("desktopGuide.recheck")).clicked() {
                                    self.next_check = now;
                                    ui.ctx().request_repaint();
                                }
                            } else if pane == "microphone" && mic == Some("notDetermined") {
                                if ui
                                    .add_enabled(
                                        !view.busy("request_microphone_permission"),
                                        egui::Button::new(view.t("settings.permissions.grant")),
                                    )
                                    .clicked()
                                {
                                    view.run("request_microphone_permission", json!({}), &[MIC]);
                                }
                            } else if ui
                                .button(view.t("settings.permissions.openSystem"))
                                .clicked()
                            {
                                view.run("open_system_settings", json!({"pane":pane}), &[]);
                            }
                        });
                    });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_tap_cannot_mask_revoked_access() {
        assert_eq!(
            health(Some("denied"), Some("installed"), Some("granted")),
            Health::Accessibility
        );
        assert_eq!(
            health(Some("granted"), Some("failed"), Some("granted")),
            Health::Listener
        );
        assert_eq!(
            health(Some("granted"), Some("starting"), Some("granted")),
            Health::Checking
        );
        assert_eq!(
            health(Some("granted"), Some("installed"), Some("granted")),
            Health::Ready
        );
    }
    #[test]
    fn microphone_needs_its_own_authorization() {
        assert_eq!(
            health(Some("granted"), Some("installed"), Some("notDetermined")),
            Health::Microphone
        );
    }
}

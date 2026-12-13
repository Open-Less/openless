use crate::View;
use egui::{Button, Ui};
use std::time::{Duration, Instant};

const ACCESS: &str = "get_linux_text_access_status";
const OPEN: &str = "voice_edit_window_open";

struct Request {
    before: u64,
    revision: u64,
    deadline: Instant,
}

#[derive(Default)]
pub(super) struct VoiceEdit {
    next_refresh: Option<Instant>,
    request: Option<Request>,
}

impl VoiceEdit {
    pub(super) fn leave(&mut self) {
        self.next_refresh = None;
    }

    pub(super) fn action(&mut self, ui: &mut Ui, view: &mut View<'_>, enabled: bool) {
        let now = Instant::now();
        if self.next_refresh.is_none_or(|deadline| now >= deadline) {
            if view.settled(ACCESS) && !view.data(ACCESS).is_null() {
                view.actions.invalidate.push(ACCESS);
                ui.ctx().request_repaint();
            }
            let interval = if self.request.is_some() { 1 } else { 5 };
            self.next_refresh = Some(now + Duration::from_secs(interval));
        }
        view.read(ACCESS);
        if let Some(deadline) = self.next_refresh {
            ui.ctx()
                .request_repaint_after(deadline.saturating_duration_since(now));
        }
        let access = view.data(ACCESS);
        let full_field = access["enabled"] == true;
        let configured = view.prefs()["selectionPolishHotkey"]["primary"]
            .as_str()
            .is_some_and(|key| !key.is_empty());
        let busy = view.busy(OPEN);
        let label = if busy || access.is_null() {
            view.t("common.loading")
        } else if full_field {
            view.t("voiceEdit.openPanel")
        } else {
            view.t("voiceEditLinuxArm")
        };
        let can_open = enabled
            && view.prefs()["voiceEditEnabled"] == true
            && !busy
            && access.is_object()
            && (full_field || configured);
        let open = ui.add_enabled(can_open, Button::new(label).wrap());
        #[cfg(feature = "desktop-qa")]
        crate::qa::button(ui.ctx(), label, &open);
        if open.clicked() {
            self.request = Some(Request {
                before: view.success(OPEN),
                revision: access["voiceEditRevision"].as_u64().unwrap_or_default(),
                deadline: now + Duration::from_secs(30),
            });
            self.next_refresh = Some(now + Duration::from_secs(1));
            view.run(OPEN, serde_json::json!({}), &[ACCESS]);
        }
        if access.is_null() && !view.loading(ACCESS) && ui.button(view.t("common.retry")).clicked()
        {
            view.actions.invalidate.push(ACCESS);
        }
        if !enabled || (!full_field && !configured) {
            self.request = None;
        }
    }

    pub(super) fn notice(&mut self, ui: &mut Ui, view: &View<'_>) {
        let access = view.data(ACCESS);
        if access["enabled"] == true || view.prefs()["voiceEditEnabled"] != true {
            self.request = None;
            return;
        }
        let binding = super::keycap(&view.prefs()["selectionPolishHotkey"], view);
        if binding.is_empty() && access.is_object() {
            let hint = if view.locale.starts_with("zh") {
                "请先设置选区润色快捷键，或在权限与数据中启用辅助功能文本目标。"
            } else {
                "Set a selection polish shortcut or enable accessibility text targets in Permissions & Data."
            };
            ui.weak(hint);
            return;
        }
        let Some(request) = &self.request else {
            return;
        };
        if view.busy(OPEN) {
            return;
        }
        let now = Instant::now();
        if view.success(OPEN) <= request.before || now >= request.deadline {
            self.request = None;
            return;
        }
        ui.ctx()
            .request_repaint_after(request.deadline.saturating_duration_since(now));
        if access["voiceEditRevision"].as_u64().unwrap_or_default() != request.revision {
            if let Some(error) = access["voiceEditError"].as_str() {
                ui.colored_label(ui.visuals().error_fg_color, error);
            } else {
                self.request = None;
            }
            return;
        }
        ui.label(view.t("voiceEditLinuxHint"));
        ui.monospace(binding);
    }
}

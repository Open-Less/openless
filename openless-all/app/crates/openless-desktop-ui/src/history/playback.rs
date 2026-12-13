use super::{History, PLAYBACK};
use serde_json::json;

impl History {
    pub(super) fn playback(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>, id: &str) {
        let state = view.data(PLAYBACK);
        let active = state["sessionId"] == id && state["finished"] == false;
        let playing = active && state["playing"] == true;
        let (action, label) = if playing {
            ("pause", "history.pauseRecording")
        } else if active {
            ("resume", "history.resumeRecording")
        } else {
            ("play", "history.playRecording")
        };
        let now = ui.input(|input| input.time);
        if active {
            view.actions.playback_visible = true;
        } else {
            self.seek_position = None;
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!view.busy(PLAYBACK), egui::Button::new(view.t(label)))
                .clicked()
            {
                view.run(PLAYBACK, json!({"sessionId":id,"action":action}), &[]);
                self.next_playback_update = now + 0.25;
            }
            if !active {
                if view.busy(PLAYBACK) {
                    ui.spinner();
                } else if state.is_null() {
                    ui.weak(view.t("history.audioUnavailableHint"));
                }
                return;
            }
            let duration = state["durationMs"].as_u64().unwrap_or_default();
            let mut position = self
                .seek_position
                .or_else(|| state["positionMs"].as_u64())
                .unwrap_or_default();
            let slider = ui.add(
                egui::Slider::new(&mut position, 0..=duration)
                    .show_value(false)
                    .trailing_fill(true),
            );
            if slider.changed() {
                self.seek_position = Some(position);
            }
            if !slider.dragged() && !view.busy(PLAYBACK) {
                if let Some(target) = self.seek_position.take() {
                    view.run(
                        PLAYBACK,
                        json!({"sessionId":id,"action":"seek","positionMs":target}),
                        &[],
                    );
                }
            }
            let clock = |ms: u64| format!("{}:{:02}", ms / 60_000, ms / 1000 % 60);
            ui.weak(format!("{} / {}", clock(position), clock(duration)));
        });
        if playing {
            if now >= self.next_playback_update && !view.busy(PLAYBACK) {
                view.run(PLAYBACK, json!({"sessionId":id,"action":"status"}), &[]);
                self.next_playback_update = now + 0.25;
            }
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
}

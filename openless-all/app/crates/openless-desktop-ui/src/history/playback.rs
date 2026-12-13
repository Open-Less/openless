use super::{History, PLAYBACK};
use serde_json::json;

impl History {
    pub(super) fn playback(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>, id: &str) {
        let state = view.data(PLAYBACK);
        let current = state["sessionId"] == id;
        let active = current && state["finished"] == false;
        let playing = active && state["playing"] == true;
        let now = ui.ctx().time();
        let duration = state["durationMs"].as_u64().unwrap_or_default();
        let busy = view.busy(PLAYBACK);
        if !current {
            self.seek_position = None;
        }
        ui.push_id(("history-player", id), |ui| {
            ui.horizontal_wrapped(|ui| {
                let (action, label) = if playing {
                    ("pause", "history.pauseRecording")
                } else if active {
                    ("resume", "history.resumeRecording")
                } else if !current && !busy {
                    ("play", "emptyStates.tryAgain")
                } else {
                    ("play", "history.playRecording")
                };
                if ui
                    .add_enabled(!busy, egui::Button::new(view.t(label)))
                    .clicked()
                {
                    let mut args = json!({"sessionId":id,"action":action});
                    if let Some(position) = self.seek_position.take().filter(|_| !active) {
                        args["positionMs"] = json!(position);
                    }
                    view.run(PLAYBACK, args, &[]);
                    self.next_playback_update = now + 0.25;
                }
                if ui.small_button(view.t("common.close")).clicked() {
                    self.player_open = false;
                    self.seek_position = None;
                    if current && !busy {
                        view.run(PLAYBACK, json!({"sessionId":id,"action":"stop"}), &[]);
                    }
                    ui.ctx().request_repaint();
                    return;
                }
                if !current || duration == 0 {
                    if view.busy(PLAYBACK) {
                        ui.spinner();
                        ui.weak(view.t("history.audioLoading"));
                    } else {
                        ui.weak(view.t("emptyStates.failed.audioTitle"));
                    }
                    return;
                }
                let mut position = self
                    .seek_position
                    .or_else(|| state["positionMs"].as_u64())
                    .unwrap_or(0)
                    .min(duration);
                let slider = ui.add(
                    egui::Slider::new(&mut position, 0..=duration)
                        .show_value(false)
                        .trailing_fill(true),
                );
                if slider.changed() {
                    self.seek_position = Some(position);
                }
                // After completion, scrubbing chooses a replay offset without starting audio.
                if active && !slider.dragged() && !view.busy(PLAYBACK) {
                    if let Some(target) = self.seek_position.take() {
                        view.run(
                            PLAYBACK,
                            json!({"sessionId":id,"action":"seek","positionMs":target}),
                            &[],
                        );
                        self.next_playback_update = now + 0.25;
                    }
                }
                let clock = |ms: u64| format!("{}:{:02}", ms / 60_000, ms / 1000 % 60);
                ui.weak(format!("{} / {}", clock(position), clock(duration)));
            });
        });
        // Store issues stop when the matching player is closed or no longer visible.
        if !self.player_open {
            return;
        }
        view.actions.playback_visible = active;
        if playing && self.seek_position.is_none() {
            if now >= self.next_playback_update && !view.busy(PLAYBACK) {
                view.run(PLAYBACK, json!({"sessionId":id,"action":"status"}), &[]);
                self.next_playback_update = now + 0.25;
            }
            ui.ctx().request_repaint_after_secs(0.25);
        }
    }
}

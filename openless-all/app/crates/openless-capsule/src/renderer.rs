use super::{layout, siri_gl, theme};
use crate::{CapsuleLabels, CapsulePopupState};
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CapsuleAction {
    None,
    Cancel,
    CancelProcessing,
    Confirm,
}

const PILL_WIDTH: f32 = 176.0;
const PILL_HEIGHT: f32 = 42.0;
const CAPSULE_BOTTOM_INSET: f32 = 16.0;
const CAPSULE_BADGE_GAP: f32 = 8.0;

fn context_badge(ui: &mut egui::Ui, pill: egui::Rect, label: &str) -> egui::Rect {
    let label = layout::text_galley(ui, label, theme::BLUE, 10.5, (ui.max_rect().width() - 50.0).max(80.0), 1);
    let text_width = label.size().x;
    let width = text_width + 5.0 + 5.0 + 20.0;
    let height = 19.0;
    let rect = egui::Rect::from_center_size(
        egui::pos2(
            pill.center().x,
            pill.top() - CAPSULE_BADGE_GAP - height / 2.0,
        ),
        egui::vec2(width, height),
    );
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        egui::CornerRadius::same((height / 2.0) as u8),
        theme::CAPSULE_BADGE_BG,
    );
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same((height / 2.0) as u8),
        egui::Stroke::new(0.5, theme::CAPSULE_BADGE_BORDER),
        egui::StrokeKind::Inside,
    );
    let dot = egui::pos2(rect.left() + 10.0, rect.center().y);
    painter.circle_filled(dot, 2.5, theme::BLUE);
    painter.galley(
        egui::pos2(dot.x + 5.0 + 2.5, rect.center().y - label.size().y / 2.0),
        label,
        theme::BLUE,
    );
    rect
}

pub fn dictation_capsule(
    root_ui: &mut egui::Ui,
    state: &CapsulePopupState,
    labels: &CapsuleLabels,
) -> CapsuleAction {
    let reduced = root_ui.style().animation_time == 0.0;
    paint_siri(root_ui, state, labels, reduced, &mut Vec::new())
}

pub fn paint_siri(
    root_ui: &mut egui::Ui,
    state: &CapsulePopupState,
    labels: &CapsuleLabels,
    reduced: bool,
    surfaces: &mut Vec<(egui::Rect, f32)>,
) -> CapsuleAction {
    let phase = state.phase.to_ascii_lowercase();
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE)
        .show(root_ui, |ui| {
            let available = ui.available_rect_before_wrap();
            let rect = egui::Rect::from_min_size(
                egui::pos2(
                    available.center().x - PILL_WIDTH / 2.0,
                    available.bottom() - CAPSULE_BOTTOM_INSET - PILL_HEIGHT,
                ),
                egui::vec2(PILL_WIDTH, PILL_HEIGHT),
            );
            let _ = ui.allocate_rect(rect, egui::Sense::hover());
            surfaces.push((rect, PILL_HEIGHT / 2.0));
            #[cfg(target_os = "windows")]
            ui.painter().rect_filled(rect, 21, egui::Color32::from_rgb(25, 27, 35));
            let materials = labels.reference_label(state.reference_count, crate::reference_notice_for_paint(ui.ctx(), state));
            if state.translation_active || state.qa || !materials.is_empty() {
                let context = if state.qa { labels.asking.as_str() } else if state.translation_active { labels.translating.as_str() } else { "" };
                let label = if materials.is_empty() { context.into() } else if context.is_empty() { materials } else { format!("{materials} · {context}") };
                let badge = context_badge(ui, rect, &label);
                surfaces.push((badge, badge.height() / 2.0));
            }
            let center = rect.shrink(3.0);
            let processing = matches!(
                phase.as_str(),
                "starting" | "transcribing" | "polishing" | "inserting"
            );
            if phase == "recording" {
                let drive = siri_gl::SiriDrive {
                    level: state.audio_level.unwrap_or_default(),
                    resolved: 1.0,
                    speed: 1.0,
                    warming: state.audio_level.is_none(),
                };
                let wave = if reduced {
                    siri_gl::SiriGlow::wave(0.0, siri_gl::visual_voice(drive.level))
                } else {
                    let dt = ui.input(|input| input.stable_dt);
                    let clock = siri_gl::tick(ui.ctx(), "capsule-siri-wave", drive, dt);
                    siri_gl::SiriGlow::wave(clock.time, clock.level)
                };
                let _ = siri_gl::paint(ui, center, wave);
            } else if processing {
                let drive = siri_gl::SiriDrive {
                    level: 0.0,
                    resolved: 0.0,
                    speed: 1.3,
                    warming: false,
                };
                let glow = if reduced {
                    siri_gl::SiriGlow::orb(0.0, 0.0)
                } else {
                    let dt = ui.input(|input| input.stable_dt);
                    let clock = siri_gl::tick(ui.ctx(), "capsule-siri-orb", drive, dt);
                    let gather = 1.0 - (clock.time / 0.9).clamp(0.0, 1.0);
                    siri_gl::SiriGlow::orb(clock.time, gather)
                };
                if !siri_gl::paint(ui, center, glow) {
                    ui.painter().text(
                        center.center(),
                        egui::Align2::CENTER_CENTER,
                        labels.thinking.as_str(),
                        egui::FontId::proportional(17.0),
                        theme::INK,
                    );
                }
            } else if state.text.is_empty() {
                let label = if phase == "cancelled" {
                    labels.cancelled.as_str()
                } else if phase == "failed" {
                    labels.error.as_str()
                } else {
                    labels.thinking.as_str()
                };
                ui.painter().text(
                    center.center(),
                    egui::Align2::CENTER_CENTER,
                    label,
                    egui::FontId::proportional(11.0),
                    if phase == "failed" {
                        theme::ERR
                    } else {
                        egui::Color32::WHITE
                    },
                );
            } else {
                let galley =
                    layout::text_galley(ui, &state.text, egui::Color32::WHITE, 11.0, center.width(), 1);
                ui.painter().galley(
                    egui::pos2(
                        center.center().x - galley.rect.width() / 2.0,
                        center.center().y - galley.rect.height() / 2.0,
                    ),
                    galley,
                    egui::Color32::WHITE,
                );
            }
            if !reduced && (processing || phase == "recording") {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
            }
        });
    CapsuleAction::None
}

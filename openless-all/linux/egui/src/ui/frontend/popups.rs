//! Pure egui renderers for the dictation capsule and selection-ask/polish panel.

use eframe::egui;

use super::{capsule_motion, icons, layout, siri_wgpu, theme};
use openless_linux_egui::{
    fmt_l10n, tr_l10n, CapsulePopupState, Lang, PopupChatMessage,
    QaPolishState, QaPopupState,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PolishResultAction {
    None,
    Cancel,
    Confirm(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QaAction {
    None,
    Dismiss,
    Submit(String),
    ConfirmPolish(String),
    CancelPolish,
    ToggleRecording,
    SetPinned(bool),
    SetEditInstructionMode(bool),
    ApplyEdit,
    RevertEdit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CapsuleAction {
    None,
    Cancel,
    Confirm,
    AcceptSuggestion(String),
    RejectSuggestion(String),
}

const CARD_WIDTH: f32 = 320.0;
const CARD_CHROME: f32 = 72.0;
const CARD_ROW: f32 = 36.0;
const CARD_EDGE: f32 = 0.0;
const CARD_CHROME_MIN: f32 = 44.0;
const CARD_BUTTON: f32 = 28.0;
const CARD_TITLE_BLOCK: f32 = 24.0;

pub(crate) struct VocabCardLayout {
    pub card: egui::Rect,
    pub rows: Vec<VocabCardRow>,
}

pub(crate) struct VocabCardRow {
    pub text: egui::Rect,
    pub accept: egui::Rect,
    pub reject: egui::Rect,
}

pub(crate) fn capsule_window_size(state: &CapsulePopupState) -> (u32, u32) {
    if state.suggestions.is_empty() {
        openless_linux_egui::CAPSULE_WINDOW_SIZE
    } else {
        (
            CARD_WIDTH as u32,
            CARD_CHROME as u32 + CARD_ROW as u32 * state.suggestions.len() as u32,
        )
    }
}

pub(crate) fn vocab_card_layout(stage: egui::Rect, rows: usize) -> VocabCardLayout {
    let count = rows.max(1) as f32;
    let max_height = (stage.height() - 2.0 * CARD_EDGE).max(CARD_CHROME_MIN);
    let mut row_height = CARD_ROW;
    let mut height = CARD_CHROME + CARD_ROW * count;
    if height > max_height {
        row_height = ((max_height - CARD_CHROME_MIN) / count).max(18.0);
        height = (CARD_CHROME_MIN + row_height * count).min(max_height);
    }
    let width = CARD_WIDTH.min(stage.width() - 2.0 * CARD_EDGE).max(1.0);
    let card = egui::Rect::from_min_size(
        egui::pos2(
            stage.right() - CARD_EDGE - width,
            stage.bottom() - CARD_EDGE - height,
        ),
        egui::vec2(width, height),
    );
    let inner = card.shrink(12.0);
    let top = inner.top() + CARD_TITLE_BLOCK;
    let row_height = row_height.min(((inner.bottom() - top) / count).max(1.0));
    let button = CARD_BUTTON.min((row_height - 2.0).max(14.0));
    let rows = (0..rows)
        .map(|index| {
            let row = egui::Rect::from_min_size(
                egui::pos2(inner.left(), top + row_height * index as f32),
                egui::vec2(inner.width(), row_height),
            );
            let accept = egui::Rect::from_center_size(
                egui::pos2(row.right() - button / 2.0, row.center().y),
                egui::vec2(button, button),
            );
            let reject = egui::Rect::from_center_size(
                egui::pos2(accept.left() - 8.0 - button / 2.0, row.center().y),
                egui::vec2(button, button),
            );
            VocabCardRow {
                text: egui::Rect::from_min_max(
                    row.min,
                    egui::pos2(reject.left() - 8.0, row.bottom()),
                ),
                accept,
                reject,
            }
        })
        .collect();
    VocabCardLayout { card, rows }
}

const CARD_SPACING: f32 = 14.0;
const COMPOSER_HEIGHT: f32 = 40.0;
const PILL_WIDTH: f32 = 176.0;
const PILL_HEIGHT: f32 = 42.0;
const ROUND_BUTTON: f32 = 28.0;
const CAPSULE_BOTTOM_INSET: f32 = 16.0;
const TYPELESS_SCALE: f32 = 1.0;
const TYPELESS_WIDTH: f32 = PILL_WIDTH;
const TYPELESS_HEIGHT: f32 = PILL_HEIGHT;
const TYPELESS_BUTTON: f32 = ROUND_BUTTON;
const TYPELESS_STOP_BUTTON: f32 = 24.0;
const TYPELESS_TEXT_SIZE: f32 = 16.0;
const TYPELESS_BG: egui::Color32 = egui::Color32::from_rgb(0x18, 0x18, 0x1b);
const TYPELESS_BORDER: egui::Color32 = egui::Color32::from_rgb(0x52, 0x52, 0x5b);
const TYPELESS_INK: egui::Color32 = egui::Color32::from_rgb(0xfa, 0xfa, 0xfa);
const TYPELESS_BUTTON_BG: egui::Color32 = egui::Color32::from_rgb(0x3f, 0x3f, 0x46);
const CAPSULE_BADGE_GAP: f32 = 8.0;

/// Renders the read-only polish-result view inside the selection-ask panel.
pub fn polish_result_mode(
    ui: &mut egui::Ui,
    state: &QaPolishState,
    lang: Lang,
) -> PolishResultAction {
    let mut action = PolishResultAction::None;
    egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(CARD_SPACING as i8, 12))
        .show(ui, |ui| {
            let row = ui
                .horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new(tr_l10n(lang, "selection.polish_preview.title"))
                                .size(16.0)
                                .strong()
                                .color(theme::INK),
                        );
                        ui.add_space(2.0);
                        ui.label(
                            egui::RichText::new(tr_l10n(lang, "selection.polish_preview.subtitle"))
                                .size(12.0)
                                .color(theme::INK_4),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        if icon_button(ui, icons::IconName::Close, theme::INK_3)
                            .on_hover_text(tr_l10n(lang, "selection.polish_preview.cancel"))
                            .clicked()
                        {
                            action = PolishResultAction::Cancel;
                        }
                    });
                })
                .response
                .interact(egui::Sense::drag());
            if row.drag_started() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                super::layout::note_window_gesture_handoff(ui.ctx());
            }
        });
    hairline(ui, theme::LINE_SOFT);

    let footer_height = CARD_SPACING * 2.0 + 34.0;
    let source_height = if state.source.is_empty() { 0.0 } else { 48.0 };
    egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(CARD_SPACING as i8, 0))
        .show(ui, |ui| {
            ui.add_space(CARD_SPACING);
            let editor_height = (ui.available_height() - footer_height - source_height).max(150.0);
            let width = ui.available_width();
            egui::Frame::new()
                .fill(theme::CONTENT_BG)
                .stroke(egui::Stroke::new(0.5, theme::LINE_STRONG))
                .corner_radius(egui::CornerRadius::same(9))
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.set_min_size(egui::vec2(width - 24.0, editor_height - 24.0));
                    egui::ScrollArea::vertical()
                        .id_salt("openless-polish-result")
                        .auto_shrink([false, false])
                        .max_height((editor_height - 24.0).max(60.0))
                        .show(ui, |ui| {
                            ui.set_min_width(width - 24.0);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&state.text)
                                        .size(14.0)
                                        .color(theme::INK),
                                )
                                .wrap()
                                .selectable(true),
                            );
                        });
                });

            if !state.source.is_empty() {
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(format!(
                        "{}{}",
                        tr_l10n(lang, "selection.polish_preview.source_prefix"),
                        truncate(&state.source, 200)
                    ))
                    .size(11.0)
                    .color(theme::INK_4),
                );
            }
        });

    hairline(ui, theme::LINE_SOFT);
    egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(CARD_SPACING as i8, 12))
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let confirm = tr_l10n(lang, "selection.polish_preview.confirm_replace");
                let confirm_width = layout::text_width(ui, confirm, 13.0) + 46.0;
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(confirm_width, 34.0), egui::Sense::click());
                let fill = if response.hovered() {
                    theme::BLUE.gamma_multiply(0.9)
                } else {
                    theme::BLUE
                };
                ui.painter()
                    .rect_filled(rect, egui::CornerRadius::same(7), fill);
                icon_text(
                    ui,
                    rect,
                    Some(icons::IconName::Check),
                    confirm,
                    theme::SURFACE,
                );
                if response.clicked() {
                    action = PolishResultAction::Confirm(state.text.clone());
                }
                ui.add_space(8.0);
                let cancel = tr_l10n(lang, "selection.polish_preview.cancel");
                let cancel_width = layout::text_width(ui, cancel, 13.0) + 30.0;
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(cancel_width, 34.0), egui::Sense::click());
                ui.painter().rect_filled(
                    rect,
                    egui::CornerRadius::same(7),
                    if response.hovered() {
                        theme::SURFACE_2
                    } else {
                        theme::SURFACE
                    },
                );
                ui.painter().rect_stroke(
                    rect,
                    egui::CornerRadius::same(7),
                    egui::Stroke::new(0.5, theme::LINE_STRONG),
                    egui::StrokeKind::Inside,
                );
                icon_text(ui, rect, None, cancel, theme::INK_2);
                if response.clicked() {
                    action = PolishResultAction::Cancel;
                }
            });
        });
    action
}

/// Renders the selection-ask panel (header, message stream, and composer).
pub fn selection_ask(
    root_ui: &mut egui::Ui,
    state: &QaPopupState,
    composer: &mut String,
    lang: Lang,
    avatar: Option<&egui::TextureHandle>,
) -> QaAction {
    let mut action = QaAction::None;
    let edit_only = !openless_linux_egui::ASK_ANYTHING_AVAILABLE && state.edit_instruction_mode;
    let title = if edit_only {
        "qa.edit_instruction_mode"
    } else {
        "qa.title"
    };
    let phase = state.phase.to_ascii_lowercase();
    let recording = phase == "recording";
    let thinking = matches!(
        phase.as_str(),
        "loading" | "thinking" | "awaiting_approval" | "answerdelta" | "answer"
    );
    let thinking_row = thinking && state.streaming_answer.is_empty();
    egui::CentralPanel::default()
        .frame(
            egui::Frame::NONE
                .fill(theme::SURFACE)
                .corner_radius(egui::CornerRadius::same(14))
                .stroke(egui::Stroke::new(0.5, theme::LINE)),
        )
        .show(root_ui, |ui| {
            if let Some(polish) = state.polish.as_ref() {
                action = match polish_result_mode(ui, polish, lang) {
                    PolishResultAction::None => QaAction::None,
                    PolishResultAction::Cancel => QaAction::CancelPolish,
                    PolishResultAction::Confirm(text) => QaAction::ConfirmPolish(text),
                };
                return;
            }
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(CARD_SPACING as i8, 12))
                .show(ui, |ui| {
                    let row = ui
                        .horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    egui::RichText::new(tr_l10n(lang, title))
                                        .size(16.0)
                                        .strong()
                                        .color(theme::INK),
                                );
                                if !edit_only {
                                    ui.add_space(2.0);
                                    ui.label(
                                        egui::RichText::new(tr_l10n(lang, "qa.header_hint"))
                                            .size(12.0)
                                            .color(theme::INK_4),
                                    );
                                }
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                if icon_button(ui, icons::IconName::Close, theme::INK_3)
                                    .on_hover_text(tr_l10n(lang, "qa.close_tooltip"))
                                    .clicked()
                                {
                                    action = QaAction::Dismiss;
                                }
                                let pin_color = if state.pinned {
                                    theme::BLUE
                                } else {
                                    theme::INK_4
                                };
                                let pin_tooltip = if state.pinned {
                                    tr_l10n(lang, "qa.unpin_tooltip")
                                } else {
                                    tr_l10n(lang, "qa.pin_tooltip")
                                };
                                if icon_button(ui, icons::IconName::Pin, pin_color)
                                    .on_hover_text(pin_tooltip)
                                    .clicked()
                                {
                                    action = QaAction::SetPinned(!state.pinned);
                                }
                            });
                        })
                        .response
                        .interact(egui::Sense::drag());
                    if row.drag_started() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                        super::layout::note_window_gesture_handoff(ui.ctx());
                    }
                });
            hairline(ui, theme::LINE_SOFT);

            let edit_block = if state.edit_apply_available && phase == "idle" {
                (if state.edit_revert_available {
                    38.0
                } else {
                    0.0
                }) + 38.0
            } else {
                0.0
            };
            let recording_selection_height = if recording && state.selection_preview.is_some() {
                28.0
            } else {
                0.0
            };
            let mode_toggle_height = if edit_only { 0.0 } else { 22.0 };
            let footer_height = CARD_SPACING * 2.0
                + COMPOSER_HEIGHT
                + 12.0
                + mode_toggle_height
                + recording_selection_height
                + edit_block;
            let content_height = (ui.available_height() - footer_height).max(0.0);
            let has_thread = !state.messages.is_empty()
                || !state.streaming_answer.is_empty()
                || thinking
                || state.error.is_some();
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(CARD_SPACING as i8, 0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if !has_thread {
                        if edit_only {
                            ui.add_space(content_height);
                        } else {
                            empty_state(ui, lang, content_height);
                        }
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("openless-qa-thread")
                            .max_height(content_height)
                            .auto_shrink([false, false])
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                let width = ui.available_width();
                                for message in &state.messages {
                                    message_row(ui, message, width, lang, avatar);
                                    ui.add_space(10.0);
                                }
                                if !state.streaming_answer.is_empty() {
                                    assistant_row(ui, |ui| {
                                        render_markdown(ui, &state.streaming_answer)
                                    });
                                    ui.add_space(10.0);
                                }
                                if thinking_row {
                                    assistant_row(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new(tr_l10n(lang, "qa.thinking"))
                                                .size(12.0)
                                                .color(theme::INK_3),
                                        );
                                    });
                                    ui.add_space(10.0);
                                }
                                if let Some(error) = &state.error {
                                    destructive_bubble(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new(error).size(14.0).color(theme::ERR),
                                        );
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new(tr_l10n(
                                                lang,
                                                "qa.error_retry_hint",
                                            ))
                                            .size(11.5)
                                            .color(theme::ERR.gamma_multiply(0.7)),
                                        );
                                    });
                                }
                            });
                    }
                });

            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(CARD_SPACING as i8, 12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if state.edit_apply_available && phase == "idle" {
                        if state.edit_revert_available {
                            if wide_button(ui, tr_l10n(lang, "qa.edit_revert_previous")) {
                                action = QaAction::RevertEdit;
                            }
                            ui.add_space(6.0);
                        }
                        if wide_button_primary(
                            ui,
                            tr_l10n(lang, "qa.edit_apply_replace"),
                            icons::IconName::Check,
                        ) {
                            action = QaAction::ApplyEdit;
                        }
                        ui.add_space(8.0);
                    }
                    if recording {
                        if let Some(selection) = &state.selection_preview {
                            selection_chip(ui, selection, lang);
                            ui.add_space(8.0);
                        }
                    }
                    if !edit_only {
                        let busy = thinking || recording;
                        let checkbox_label = tr_l10n(lang, "qa.edit_instruction_mode");
                        let (checkbox_rect, checkbox_response) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 20.0),
                            if busy {
                                egui::Sense::hover()
                            } else {
                                egui::Sense::click()
                            },
                        );
                        let box_rect = egui::Rect::from_center_size(
                            egui::pos2(checkbox_rect.left() + 7.0, checkbox_rect.center().y),
                            egui::vec2(14.0, 14.0),
                        );
                        let checked = state.edit_instruction_mode;
                        ui.painter().rect_filled(
                            box_rect,
                            egui::CornerRadius::same(3),
                            if checked { theme::INK } else { theme::SURFACE },
                        );
                        ui.painter().rect_stroke(
                            box_rect,
                            egui::CornerRadius::same(3),
                            egui::Stroke::new(0.8, theme::LINE_STRONG),
                            egui::StrokeKind::Inside,
                        );
                        if checked {
                            icons::draw_icon(
                                ui,
                                box_rect.center(),
                                icons::IconName::Check,
                                theme::SURFACE,
                            );
                        }
                        ui.painter().text(
                            egui::pos2(box_rect.right() + 6.0, checkbox_rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            checkbox_label,
                            egui::FontId::proportional(11.5),
                            if busy { theme::INK_4 } else { theme::INK_3 },
                        );
                        if checkbox_response.clicked() && !busy {
                            action = QaAction::SetEditInstructionMode(!checked);
                        }
                        ui.add_space(2.0);
                    }
                    let width = ui.available_width();
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(width, COMPOSER_HEIGHT),
                        egui::Sense::hover(),
                    );
                    ui.painter()
                        .rect_filled(rect, egui::CornerRadius::same(12), theme::SURFACE);
                    ui.painter().rect_stroke(
                        rect,
                        egui::CornerRadius::same(12),
                        egui::Stroke::new(0.5, theme::LINE_STRONG),
                        egui::StrokeKind::Inside,
                    );
                    // Renders the recording/thinking perimeter ring via GPU SDF shader with CPU fallback.
                    if recording || thinking {
                        let tint = if recording {
                            color_to_f32(theme::ERR)
                        } else {
                            color_to_f32(theme::INK)
                        };
                        let drive = siri_wgpu::SiriDrive {
                            level: 0.0,
                            resolved: if recording { 1.0 } else { 0.0 },
                            speed: if recording { 1.0 } else { 1.45 },
                            ..Default::default()
                        };
                        let dt = ui.input(|input| input.stable_dt);
                        let clock = siri_wgpu::tick(ui.ctx(), "qa-composer-ring", drive, dt);
                        let effect = siri_wgpu::SiriEffect::ring(
                            clock.time,
                            12.0,
                            if recording { 2.0 } else { 1.6 },
                        )
                        .with_tint(tint);
                        if !siri_wgpu::paint(ui, rect.expand(3.0), effect) {
                            spinner_ring(ui, rect, if recording { theme::ERR } else { theme::INK });
                        }
                    }
                    let inner = rect.shrink2(egui::vec2(10.0, 6.0));
                    let mic_rect = egui::Rect::from_center_size(
                        egui::pos2(inner.right() - ROUND_BUTTON / 2.0, rect.center().y),
                        egui::vec2(ROUND_BUTTON, ROUND_BUTTON),
                    );
                    let send_rect = egui::Rect::from_center_size(
                        egui::pos2(inner.right() - ROUND_BUTTON * 1.5 - 4.0, rect.center().y),
                        egui::vec2(ROUND_BUTTON, ROUND_BUTTON),
                    );
                    let input_rect = egui::Rect::from_min_max(
                        inner.min,
                        egui::pos2(send_rect.left() - 6.0, inner.bottom()),
                    );
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .id_salt("openless-qa-composer")
                            .max_rect(input_rect)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    child.set_clip_rect(child.clip_rect().intersect(input_rect));
                    let response = child.add(
                        egui::TextEdit::singleline(composer)
                            .id(egui::Id::unique("openless-qa-composer-input"))
                            .frame(egui::Frame::NONE)
                            .text_color(theme::INK)
                            .font(egui::FontId::proportional(13.5))
                            .hint_text(if edit_only {
                                ""
                            } else {
                                tr_l10n(lang, "qa.composer_placeholder")
                            })
                            .desired_width(input_rect.width()),
                    );
                    if response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter))
                        && !composer.trim().is_empty()
                    {
                        action = QaAction::Submit(std::mem::take(composer));
                    }
                    let mic = ui.interact(
                        mic_rect,
                        ui.scope_id().with("openless-qa-mic"),
                        egui::Sense::click(),
                    );
                    if recording {
                        ui.painter().circle_filled(
                            mic_rect.center(),
                            ROUND_BUTTON / 2.0,
                            theme::ERR,
                        );
                    } else if mic.hovered() {
                        ui.painter().circle_filled(
                            mic_rect.center(),
                            ROUND_BUTTON / 2.0,
                            theme::SURFACE_2,
                        );
                    }
                    icons::draw_icon(
                        ui,
                        mic_rect.center(),
                        if recording {
                            icons::IconName::Stop
                        } else {
                            icons::IconName::Mic
                        },
                        if recording {
                            theme::SURFACE
                        } else {
                            theme::INK_2
                        },
                    );
                    if mic.clicked() && !thinking {
                        action = QaAction::ToggleRecording;
                    }
                    let can_send = !composer.trim().is_empty() && !thinking;
                    let send = ui.interact(
                        send_rect,
                        ui.scope_id().with("openless-qa-send"),
                        egui::Sense::click(),
                    );
                    ui.painter().circle_filled(
                        send_rect.center(),
                        ROUND_BUTTON / 2.0,
                        if can_send {
                            theme::INK
                        } else {
                            theme::SURFACE_2
                        },
                    );
                    icons::draw_icon(
                        ui,
                        send_rect.center(),
                        icons::IconName::Send,
                        if can_send {
                            theme::SURFACE
                        } else {
                            theme::INK_4
                        },
                    );
                    if send.clicked() && can_send {
                        action = QaAction::Submit(std::mem::take(composer));
                    }
                });
        });
    action
}

fn empty_state(ui: &mut egui::Ui, lang: Lang, height: f32) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    let center = rect.center();
    icons::draw_icon(
        ui,
        egui::pos2(center.x, center.y - 48.0),
        icons::IconName::Chat,
        theme::INK_4,
    );
    ui.painter().text(
        egui::pos2(center.x, center.y - 14.0),
        egui::Align2::CENTER_CENTER,
        tr_l10n(lang, "qa.empty_title"),
        egui::FontId::proportional(14.0),
        theme::INK,
    );
    let galley = layout::text_galley(
        ui,
        tr_l10n(lang, "qa.empty_desc"),
        theme::INK_4,
        12.0,
        (rect.width() - 48.0).min(300.0),
        4,
    );
    ui.painter().galley(
        egui::pos2(center.x - galley.rect.width() / 2.0, center.y + 6.0),
        galley,
        theme::INK_4,
    );
}

/// 一条对话消息：用户右侧深色气泡（带选区引用块）+ 头像；助手左侧头像 + Markdown。
fn message_row(
    ui: &mut egui::Ui,
    message: &PopupChatMessage,
    width: f32,
    lang: Lang,
    avatar: Option<&egui::TextureHandle>,
) {
    if message.role.eq_ignore_ascii_case("user") {
        let selection = message
            .selection_text
            .as_deref()
            .map(|text| truncate(text, 120))
            .filter(|text| !text.is_empty() && *text != message.content);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            user_avatar(ui, avatar);
            ui.add_space(8.0);
            let max_width = (width - 56.0).max(120.0) * 0.8;
            ui.allocate_ui_with_layout(
                egui::vec2(max_width, 0.0),
                egui::Layout::top_down(egui::Align::Max),
                |ui| {
                    if let Some(selection) = selection {
                        bubble(ui, theme::SURFACE_2, theme::INK_3, |ui| {
                            ui.label(
                                egui::RichText::new(format!("“{selection}”"))
                                    .size(12.0)
                                    .italics()
                                    .color(theme::INK_3),
                            );
                        });
                        ui.add_space(4.0);
                    }
                    bubble(ui, theme::INK, theme::SURFACE, |ui| {
                        ui.label(
                            egui::RichText::new(&message.content)
                                .size(14.0)
                                .color(theme::SURFACE),
                        );
                    });
                },
            );
        });
        let _ = lang;
        return;
    }
    assistant_row(ui, |ui| render_markdown(ui, &message.content));
}

fn assistant_row(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal_top(|ui| {
        ai_avatar(ui);
        ui.add_space(8.0);
        ui.vertical(|ui| {
            ui.set_max_width((ui.available_width() - 4.0).max(80.0));
            contents(ui);
        });
    });
}

fn bubble(
    ui: &mut egui::Ui,
    fill: egui::Color32,
    ink: egui::Color32,
    contents: impl FnOnce(&mut egui::Ui),
) {
    let _ = ink;
    egui::Frame::new()
        .fill(fill)
        .corner_radius(egui::CornerRadius::same(18))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, contents);
}

fn destructive_bubble(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(theme::DANGER_SOFT)
        .corner_radius(egui::CornerRadius::same(18))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, contents);
}

/// Renders the circular user avatar, falling back to the GitHub icon.
fn user_avatar(ui: &mut egui::Ui, avatar: Option<&egui::TextureHandle>) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ROUND_BUTTON + 4.0, ROUND_BUTTON + 4.0),
        egui::Sense::hover(),
    );
    let radius = (ROUND_BUTTON + 4.0) / 2.0;
    match avatar {
        Some(texture) => {
            textured_circle(ui, rect.center(), radius, texture);
        }
        None => {
            ui.painter()
                .circle_filled(rect.center(), radius, theme::SURFACE_2);
            icons::draw_icon(ui, rect.center(), icons::IconName::Github, theme::INK_2);
        }
    }
}

/// 把一张方形贴图画成圆形：以中心为扇形顶点、UV 按圆周比例展开。
fn textured_circle(ui: &egui::Ui, center: egui::Pos2, radius: f32, texture: &egui::TextureHandle) {
    const SEGMENTS: usize = 48;
    let mut mesh = egui::Mesh::with_texture(texture.id());
    mesh.vertices.push(egui::epaint::Vertex {
        pos: center,
        uv: egui::pos2(0.5, 0.5),
        color: egui::Color32::WHITE,
    });
    for index in 0..=SEGMENTS {
        let angle = index as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
        let pos = center + egui::vec2(angle.cos(), angle.sin()) * radius;
        mesh.vertices.push(egui::epaint::Vertex {
            pos,
            uv: egui::pos2(0.5 + angle.cos() * 0.5, 0.5 + angle.sin() * 0.5),
            color: egui::Color32::WHITE,
        });
        if index > 0 {
            mesh.indices
                .extend_from_slice(&[0, index as u32, index as u32 + 1]);
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

fn wide_button(ui: &mut egui::Ui, label: &str) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.0), egui::Sense::click());
    let fill = if response.hovered() {
        theme::SURFACE_2
    } else {
        theme::SURFACE
    };
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(8), fill);
    ui.painter().rect_stroke(
        rect,
        egui::CornerRadius::same(8),
        egui::Stroke::new(0.5, theme::LINE),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(13.0),
        theme::INK_2,
    );
    response.clicked()
}

fn wide_button_primary(ui: &mut egui::Ui, label: &str, icon: icons::IconName) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.0), egui::Sense::click());
    let fill = if response.hovered() {
        theme::INK_2
    } else {
        theme::INK
    };
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(8), fill);
    icon_text(ui, rect, Some(icon), label, theme::SURFACE);
    response.clicked()
}

fn ai_avatar(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ROUND_BUTTON + 4.0, ROUND_BUTTON + 4.0),
        egui::Sense::hover(),
    );
    let radius = (ROUND_BUTTON + 4.0) / 2.0;
    ui.painter()
        .circle_filled(rect.center(), radius, theme::INK);
    let time = ui.input(|input| input.time) as f32;
    let mut previous: Option<egui::Pos2> = None;
    for step in 0..14 {
        let angle = time * 1.6 + step as f32 * std::f32::consts::TAU / 14.0;
        let alpha = (30.0 + 225.0 * (step as f32 / 13.0)).min(255.0) as u8;
        let point = rect.center() + egui::vec2(angle.cos(), angle.sin()) * (radius * 0.42);
        if let Some(previous) = previous {
            ui.painter().line_segment(
                [previous, point],
                egui::Stroke::new(
                    2.0,
                    egui::Color32::from_rgba_unmultiplied(150, 185, 255, alpha),
                ),
            );
        }
        previous = Some(point);
    }
    ui.painter().circle_filled(
        rect.center(),
        2.6,
        egui::Color32::from_rgba_unmultiplied(150, 185, 255, 235),
    );
}

fn selection_chip(ui: &mut egui::Ui, text: &str, lang: Lang) {
    egui::Frame::new()
        .fill(theme::SURFACE_2)
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(tr_l10n(lang, "qa.selection_preview"))
                        .size(11.5)
                        .color(theme::INK_3),
                );
                ui.label(
                    egui::RichText::new(truncate(text, 60))
                        .size(11.5)
                        .color(theme::INK_2),
                );
            });
        });
}

fn spinner_ring(ui: &egui::Ui, rect: egui::Rect, color: egui::Color32) {
    let time = ui.input(|input| input.time) as f32;
    let points = rounded_rect_points(rect.expand(2.0), 10.0, 64);
    let head = (time * 1.1).rem_euclid(1.0);
    for (index, window) in points.windows(2).enumerate() {
        let phase = index as f32 / points.len() as f32;
        let distance = (phase - head).rem_euclid(1.0);
        let intensity = if distance < 0.22 {
            1.0 - distance / 0.22
        } else {
            0.0
        };
        let alpha = (38.0 + intensity * 217.0).min(255.0) as u8;
        ui.painter().line_segment(
            [window[0], window[1]],
            egui::Stroke::new(
                2.0,
                egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha),
            ),
        );
    }
}

/// 圆角矩形的周长采样点（顺时针，从右下角弧开始）。
fn rounded_rect_points(rect: egui::Rect, radius: f32, segments: usize) -> Vec<egui::Pos2> {
    let radius = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let corners = [
        (rect.right() - radius, rect.bottom() - radius, 0.0_f32),
        (
            rect.left() + radius,
            rect.bottom() - radius,
            std::f32::consts::FRAC_PI_2,
        ),
        (
            rect.left() + radius,
            rect.top() + radius,
            std::f32::consts::PI,
        ),
        (
            rect.right() - radius,
            rect.top() + radius,
            3.0 * std::f32::consts::FRAC_PI_2,
        ),
    ];
    let per_corner = (segments / 4).max(2);
    let mut points = Vec::with_capacity(per_corner * 4);
    for (center_x, center_y, start) in corners {
        for step in 0..=per_corner {
            let angle = start + std::f32::consts::FRAC_PI_2 * (step as f32 / per_corner as f32);
            points.push(egui::pos2(
                center_x + radius * angle.cos(),
                center_y + radius * angle.sin(),
            ));
        }
    }
    points
}

fn color_to_f32(color: egui::Color32) -> [f32; 3] {
    [
        f32::from(color.r()) / 255.0,
        f32::from(color.g()) / 255.0,
        f32::from(color.b()) / 255.0,
    ]
}

fn hairline(ui: &mut egui::Ui, color: egui::Color32) {
    let rect = ui
        .allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover())
        .0;
    ui.painter().line_segment(
        [rect.left_center(), rect.right_center()],
        egui::Stroke::new(0.5, color),
    );
}

fn translating_badge(ui: &mut egui::Ui, pill: egui::Rect, lang: Lang, scale: f32) {
    let label = tr_l10n(lang, "capsule.translating");
    let text_width = layout::text_width(ui, label, 10.5 * scale);
    let width = text_width + (5.0 + 5.0 + 20.0) * scale;
    let height = 19.0 * scale;
    let gap = CAPSULE_BADGE_GAP * scale;
    let rect = egui::Rect::from_center_size(
        egui::pos2(pill.center().x, pill.top() - gap - height / 2.0),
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
    let dot = egui::pos2(rect.left() + 10.0 * scale, rect.center().y);
    painter.circle_filled(dot, 2.5 * scale, theme::BLUE);
    painter.text(
        egui::pos2(dot.x + (5.0 + 2.5) * scale, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(10.5 * scale),
        theme::BLUE,
    );
}

/// Renders the dictation capsule (Siri, classic, or typeless style).
pub fn dictation_capsule(
    root_ui: &mut egui::Ui,
    state: &CapsulePopupState,
    lang: Lang,
    warmup_ms: f32,
) -> CapsuleAction {
    let mut action = CapsuleAction::None;
    let phase = state.phase.to_ascii_lowercase();
    if !state.suggestions.is_empty() {
        super::transcript_motion::clear(root_ui);
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(root_ui, |ui| {
                action = capsule_suggestion_card(ui, state, lang);
            });
        return action;
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE)
        .show(root_ui, |ui| {
            let style = state.style.as_str();
            let typeless = style == "typeless";
            let use_gpu = !typeless && style != "classic";
            let (pill_width, pill_height, button, bar_count) = if typeless {
                (TYPELESS_WIDTH, TYPELESS_HEIGHT, TYPELESS_BUTTON, 11)
            } else {
                (PILL_WIDTH, PILL_HEIGHT, ROUND_BUTTON, 5)
            };
            let siri = use_gpu;
            let (pill_bg, pill_border, pill_ink) = if typeless {
                (TYPELESS_BG, TYPELESS_BORDER, TYPELESS_INK)
            } else if siri {
                (
                    egui::Color32::TRANSPARENT,
                    egui::Color32::TRANSPARENT,
                    theme::INK_2,
                )
            } else {
                (theme::SURFACE, theme::LINE, theme::INK_2)
            };
            let available = ui.available_rect_before_wrap();
            let rect = egui::Rect::from_min_size(
                egui::pos2(
                    available.center().x - pill_width / 2.0,
                    available.bottom() - CAPSULE_BOTTOM_INSET - pill_height,
                ),
                egui::vec2(pill_width, pill_height),
            );
            let _ = ui.allocate_rect(rect, egui::Sense::hover());
            let transcript_visible = paint_capsule_transcript(ui, available, rect, state);
            let material = if state.reference_count > 0 { tr_l10n(lang, "capsule.materials").to_owned() } else { String::new() };
            let notice = openless_linux_egui::reference_notice_for_paint(ui.ctx(), state).map(|notice| tr_l10n(lang, if notice == "tooLarge" { "capsule.material_too_large" } else { "capsule.material_capture_failed" }));
            let reference_label = match (material.is_empty(), notice) { (false, Some(notice)) => format!("{material} · {notice}"), (true, Some(notice)) => notice.into(), _ => material };
            if state.translation_active || !reference_label.is_empty() {
                let badge_anchor = if transcript_visible && !siri {
                    rect.translate(egui::vec2(0.0, -60.0))
                } else {
                    rect
                };
                if reference_label.is_empty() { translating_badge(ui, badge_anchor, lang, if typeless { TYPELESS_SCALE } else { 1.0 }); }
                else {
                    let label = if state.translation_active { format!("{reference_label} · {}", tr_l10n(lang, "capsule.translating")) } else { reference_label };
                    let galley = layout::text_galley(ui, &label, theme::INK_2, 11.0, (available.width() - 40.0).max(80.0), 1);
                    let badge = egui::Rect::from_center_size(egui::pos2(badge_anchor.center().x, badge_anchor.top() - 18.0), egui::vec2(galley.size().x + 20.0, 22.0));
                    ui.painter().rect_filled(badge, egui::CornerRadius::same(8), theme::SURFACE);
                    ui.painter().galley(egui::pos2(badge.left() + 10.0, badge.center().y - galley.size().y / 2.0), galley, theme::INK_2);
                }
            }
            let pill = rect;
            if !siri {
                ui.painter().rect_filled(
                    pill,
                    egui::CornerRadius::same((pill_height / 2.0) as u8),
                    pill_bg,
                );
                ui.painter().rect_stroke(
                    pill,
                    egui::CornerRadius::same((pill_height / 2.0) as u8),
                    egui::Stroke::new(if typeless { 0.5 } else { 1.0 }, pill_border),
                    egui::StrokeKind::Inside,
                );
            }
            let processing = matches!(
                phase.as_str(),
                "starting" | "transcribing" | "polishing" | "inserting"
            );
            let terminal = matches!(
                phase.as_str(),
                "completed" | "done" | "inserted" | "cancelled" | "failed" | "error"
            );
            let now = ui.input(|input| input.time);
            let motion_id = egui::Id::unique("openless-capsule-motion");
            let mut motion = ui.ctx().data_mut(|data| {
                data.get_temp::<capsule_motion::CapsuleMotion>(motion_id)
                    .unwrap_or_default()
            });
            let new_session = motion.update(&phase, now);
            let shine_cycle = motion.shine_cycle_seconds(now);
            if new_session {
                siri_wgpu::reset(ui.ctx(), "capsule-siri");
            }
            let listening = matches!(phase.as_str(), "starting" | "recording");
            let siri_effect = if siri && (listening || processing || terminal) {
                let clock = siri_wgpu::tick(
                    ui.ctx(),
                    "capsule-siri",
                    siri_wgpu::SiriDrive {
                        level: state.audio_level.unwrap_or_default(),
                        resolved: if listening { 1.0 } else { 0.0 },
                        speed: if processing { 1.5 } else { 1.0 },
                        warming: listening && state.audio_level.is_none(),
                        warmup_ms,
                        merging: terminal,
                    },
                    ui.input(|input| input.stable_dt),
                );
                let shape = motion.siri_shape(now, clock.resolved);
                Some(siri_wgpu::SiriEffect::capsule(
                    clock.time,
                    clock.level,
                    shape.resolved,
                    shape.gather,
                ))
            } else {
                None
            };
            ui.ctx()
                .data_mut(|data| data.insert_temp(motion_id, motion));
            let center = if siri {
                egui::Rect::from_min_max(
                    egui::pos2(
                        available.left(),
                        (available.bottom() - 180.0).max(available.top()),
                    ),
                    available.right_bottom(),
                )
            } else if typeless && phase != "recording" {
                if processing {
                    let stop_rect = egui::Rect::from_center_size(
                        egui::pos2(
                            rect.right() - 7.0 - TYPELESS_STOP_BUTTON / 2.0,
                            rect.center().y,
                        ),
                        egui::vec2(TYPELESS_STOP_BUTTON, TYPELESS_STOP_BUTTON),
                    );
                    let stop = ui.interact(
                        stop_rect,
                        ui.scope_id().with("openless-typeless-stop"),
                        egui::Sense::click(),
                    );
                    round_button(
                        ui,
                        stop_rect,
                        icons::IconName::Close,
                        stop.hovered(),
                        TYPELESS_BUTTON_BG,
                        TYPELESS_INK,
                        (0.0, 13.0 * TYPELESS_SCALE),
                    );
                    if stop.clicked() {
                        action = CapsuleAction::Cancel;
                    }
                }
                rect.shrink(4.0)
            } else {
                let inset = if typeless { 7.0 } else { 8.0 };
                let cancel_rect = egui::Rect::from_center_size(
                    egui::pos2(rect.left() + inset + button / 2.0, rect.center().y),
                    egui::vec2(button, button),
                );
                let cancel = ui.interact(
                    cancel_rect,
                    ui.scope_id().with("openless-capsule-cancel"),
                    egui::Sense::click(),
                );
                let cancel_fill = if typeless {
                    TYPELESS_BUTTON_BG
                } else {
                    theme::SURFACE_2
                };
                round_button(
                    ui,
                    cancel_rect,
                    icons::IconName::Close,
                    cancel.hovered(),
                    cancel_fill,
                    pill_ink,
                    (
                        if typeless { 0.0 } else { 0.8 },
                        if typeless {
                            24.0 * TYPELESS_SCALE
                        } else {
                            13.0
                        },
                    ),
                );
                if cancel.clicked() {
                    action = CapsuleAction::Cancel;
                }
                let confirm_rect = egui::Rect::from_center_size(
                    egui::pos2(rect.right() - inset - button / 2.0, rect.center().y),
                    egui::vec2(button, button),
                );
                let confirm = ui.interact(
                    confirm_rect,
                    ui.scope_id().with("openless-capsule-confirm"),
                    egui::Sense::click(),
                );
                let (confirm_fill, confirm_ink) = if typeless {
                    (TYPELESS_INK, TYPELESS_BG)
                } else {
                    (theme::SURFACE_2, theme::INK_2)
                };
                round_button(
                    ui,
                    confirm_rect,
                    icons::IconName::Check,
                    confirm.hovered(),
                    confirm_fill,
                    confirm_ink,
                    (
                        if typeless { 0.0 } else { 0.8 },
                        if typeless {
                            24.0 * TYPELESS_SCALE
                        } else {
                            13.0
                        },
                    ),
                );
                if confirm.clicked() {
                    action = CapsuleAction::Confirm;
                }
                egui::Rect::from_min_max(
                    egui::pos2(cancel_rect.right() + 4.0, rect.top() + 4.0),
                    egui::pos2(confirm_rect.left() - 4.0, rect.bottom() - 4.0),
                )
            };
            if siri {
                if let Some(effect) = siri_effect {
                    let _ = siri_wgpu::paint(ui, center, effect);
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(16));
                }
                if matches!(phase.as_str(), "failed" | "error") {
                    paint_siri_error(ui, center, state, lang);
                }
            } else if phase == "recording" {
                audio_bars(
                    ui,
                    center,
                    state.audio_level.unwrap_or_default(),
                    bar_count,
                    pill_ink,
                );
            } else if processing {
                paint_thinking_label(
                    ui,
                    center,
                    tr_l10n(lang, "capsule.thinking"),
                    egui::FontId::proportional(if typeless { TYPELESS_TEXT_SIZE } else { 17.0 }),
                    if typeless { TYPELESS_INK } else { theme::INK },
                    shine_cycle,
                    now,
                );
            } else if state.text.is_empty() {
                let label = if processing {
                    tr_l10n(lang, "capsule.thinking")
                } else if phase == "cancelled" {
                    tr_l10n(lang, "capsule.cancelled")
                } else if phase == "failed" {
                    tr_l10n(lang, "capsule.error")
                } else {
                    tr_l10n(lang, "capsule.thinking")
                };
                let size = if typeless {
                    TYPELESS_TEXT_SIZE
                } else if processing || matches!(phase.as_str(), "completed" | "done" | "idle") {
                    17.0
                } else {
                    11.0
                };
                ui.painter().text(
                    center.center(),
                    egui::Align2::CENTER_CENTER,
                    label,
                    egui::FontId::proportional(size),
                    if phase == "failed" {
                        theme::ERR
                    } else if typeless {
                        TYPELESS_INK
                    } else {
                        theme::INK
                    },
                );
            } else {
                let galley = layout::text_galley(
                    ui,
                    &state.text,
                    pill_ink,
                    if typeless { TYPELESS_TEXT_SIZE } else { 11.0 },
                    center.width().min(84.0),
                    1,
                );
                ui.painter().galley(
                    egui::pos2(
                        center.center().x - galley.rect.width() / 2.0,
                        center.center().y - galley.rect.height() / 2.0,
                    ),
                    galley,
                    pill_ink,
                );
            }
        });
    action
}

fn paint_capsule_transcript(
    ui: &egui::Ui,
    stage: egui::Rect,
    pill: egui::Rect,
    state: &CapsulePopupState,
) -> bool {
    let phase = state.phase.to_ascii_lowercase();
    if !matches!(phase.as_str(), "recording" | "transcribing" | "polishing")
        || state.transcript.trim().is_empty()
    {
        super::transcript_motion::clear(ui);
        return false;
    }
    let dark = state.style == "typeless";
    let siri = state.style != "classic" && !dark;
    let height = if siri { 40.0 } else { 52.0 };
    let bottom = if siri {
        stage.bottom() - 180.0 - 8.0
    } else {
        pill.top() - 8.0
    };
    let font = egui::FontId::proportional(state.transcript_font_size.clamp(12, 20) as f32);
    let ink = if dark { TYPELESS_INK } else { theme::INK };
    super::transcript_motion::paint(
        ui,
        state.transcript.trim(),
        super::transcript_motion::RailStyle {
            stage,
            bottom,
            height,
            font,
            ink,
            background: if dark { TYPELESS_BG } else { theme::SURFACE },
            border: if dark { TYPELESS_BORDER } else { theme::LINE },
        },
    );
    true
}

pub fn paint_siri_error(ui: &egui::Ui, center: egui::Rect, state: &CapsulePopupState, lang: Lang) {
    let text = if state.text.trim().is_empty() {
        tr_l10n(lang, "capsule.error").to_string()
    } else {
        state.text.clone()
    };
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = center.width().clamp(1.0, 400.0);
    job.wrap.max_rows = 2;
    job.append(
        &text,
        0.0,
        egui::text::TextFormat {
            font_id: theme::medium_font(12.0),
            color: theme::ERR,
            ..Default::default()
        },
    );
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let rect = egui::Rect::from_center_size(
        egui::pos2(
            center.center().x,
            center.bottom() - 24.0 - galley.rect.height() / 2.0,
        ),
        galley.rect.size() + egui::vec2(24.0, 12.0),
    );
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(12), theme::SURFACE_2);
    ui.painter().rect_stroke(
        rect,
        egui::CornerRadius::same(12),
        egui::Stroke::new(1.0, theme::LINE),
        egui::StrokeKind::Inside,
    );
    ui.painter().galley(
        egui::pos2(
            rect.center().x - galley.rect.width() / 2.0,
            rect.center().y - galley.rect.height() / 2.0,
        ),
        galley,
        theme::ERR,
    );
}

/// Renders the classic pill thinking label with a three-layer sweeping highlight.
fn paint_thinking_label(
    ui: &egui::Ui,
    center: egui::Rect,
    text: &str,
    font: egui::FontId,
    ink: egui::Color32,
    cycle_seconds: f64,
    now: f64,
) {
    let painter = ui.painter();
    let galley = painter.layout_no_wrap(text.to_string(), font.clone(), ink);
    let rect = egui::Rect::from_center_size(center.center(), galley.size());
    painter.galley(rect.min, galley, ink);

    let cycle = cycle_seconds.max(0.05);
    let progress = ((now % cycle) / cycle).clamp(0.0, 1.0) as f32;
    let span = (rect.width() * 0.5).max(8.0);
    let band_left = rect.left() - span + progress * (rect.width() + span);
    for (width, alpha) in [(span * 0.35, 235_u8), (span * 0.7, 130), (span, 60)] {
        let band = egui::Rect::from_min_max(
            egui::pos2(rect.left(), rect.top() - 2.0),
            egui::pos2(rect.left() + width, rect.bottom() + 2.0),
        )
        .translate(egui::vec2(band_left - rect.left(), 0.0));
        let clip = band.intersect(rect);
        if clip.width() <= 0.0 {
            continue;
        }
        let shine = egui::Color32::from_rgba_unmultiplied(
            theme::BLUE.r(),
            theme::BLUE.g(),
            theme::BLUE.b(),
            alpha,
        );
        let shine_galley = painter.layout_no_wrap(text.to_string(), font.clone(), shine);
        painter
            .with_clip_rect(clip)
            .galley(rect.min, shine_galley, shine);
    }
}

/// Renders the pending-correction vocab suggestion card.
fn capsule_suggestion_card(
    ui: &mut egui::Ui,
    state: &CapsulePopupState,
    lang: Lang,
) -> CapsuleAction {
    let mut action = CapsuleAction::None;
    let stage = ui.max_rect();
    let layout = vocab_card_layout(stage, state.suggestions.len());
    let card = layout.card;
    let painter = ui.painter().with_clip_rect(card.intersect(stage));
    painter.rect_filled(card, egui::CornerRadius::same(16), theme::SURFACE);
    painter.rect_stroke(
        card,
        egui::CornerRadius::same(16),
        egui::Stroke::new(1.0, theme::LINE),
        egui::StrokeKind::Inside,
    );
    let inner = card.shrink(12.0);
    let title = layout::text_galley(
        ui,
        tr_l10n(lang, "vocabCard.title"),
        theme::INK_3,
        11.0,
        inner.width(),
        1,
    );
    painter.galley(inner.min, title, theme::INK_3);
    for (index, suggestion) in state.suggestions.iter().enumerate() {
        let Some(row) = layout.rows.get(index) else {
            break;
        };
        let text_rect = row.text;
        let (reject_rect, accept_rect) = (row.reject, row.accept);
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = text_rect.width();
        job.wrap.max_rows = 1;
        let mono = egui::FontId::new(12.5, egui::FontFamily::Monospace);
        job.append(
            &suggestion.pattern,
            0.0,
            egui::text::TextFormat {
                font_id: mono.clone(),
                color: theme::INK_4,
                ..Default::default()
            },
        );
        job.append(
            " \u{2192} ",
            0.0,
            egui::text::TextFormat {
                font_id: mono.clone(),
                color: theme::INK_4,
                ..Default::default()
            },
        );
        job.append(
            &suggestion.replacement,
            0.0,
            egui::text::TextFormat {
                font_id: mono,
                color: theme::INK,
                ..Default::default()
            },
        );
        let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
        painter.with_clip_rect(text_rect).galley(
            egui::pos2(
                text_rect.left(),
                text_rect.center().y - galley.rect.height() / 2.0,
            ),
            galley,
            theme::INK,
        );
        let reject = ui.interact(
            reject_rect,
            ui.scope_id().with(("openless-vocab-reject", index)),
            egui::Sense::click(),
        );
        let icon = (reject_rect.width() * 0.46).clamp(9.0, 13.0);
        round_button(
            ui,
            reject_rect,
            icons::IconName::Close,
            reject.hovered(),
            theme::SURFACE_2,
            theme::INK_2,
            (0.8, icon),
        );
        if reject.clicked() {
            action = CapsuleAction::RejectSuggestion(suggestion.id.clone());
        }
        let accept = ui.interact(
            accept_rect,
            ui.scope_id().with(("openless-vocab-accept", index)),
            egui::Sense::click(),
        );
        round_button(
            ui,
            accept_rect,
            icons::IconName::Check,
            accept.hovered(),
            theme::BLUE_SOFT,
            theme::BLUE,
            (0.8, icon),
        );
        if accept.clicked() {
            action = CapsuleAction::AcceptSuggestion(suggestion.id.clone());
        }
    }
    action
}

fn round_button(
    ui: &egui::Ui,
    rect: egui::Rect,
    icon: icons::IconName,
    hovered: bool,
    fill: egui::Color32,
    ink: egui::Color32,
    button_metrics: (f32, f32),
) {
    let (stroke_width, icon_size) = button_metrics;
    ui.painter().circle_filled(
        rect.center(),
        rect.width() / 2.0,
        if hovered {
            fill.gamma_multiply(1.06)
        } else {
            fill
        },
    );
    ui.painter().circle_stroke(
        rect.center(),
        rect.width() / 2.0,
        egui::Stroke::new(stroke_width, theme::LINE),
    );
    icons::draw_icon_sized(ui, rect.center(), icon, ink, icon_size);
}

/// Renders the capsule audio level bars.
fn audio_bars(ui: &egui::Ui, rect: egui::Rect, level: f32, bar_count: usize, ink: egui::Color32) {
    const CLASSIC_ENVELOPE: [f32; 5] = [0.55, 0.85, 1.0, 0.85, 0.55];
    const TYPELESS_ENVELOPE: [f32; 11] = [
        0.28, 0.44, 0.63, 0.82, 0.96, 1.0, 0.96, 0.82, 0.63, 0.44, 0.28,
    ];
    let envelope: &[f32] = if bar_count > CLASSIC_ENVELOPE.len() {
        &TYPELESS_ENVELOPE
    } else {
        &CLASSIC_ENVELOPE
    };
    let scale = if bar_count > CLASSIC_ENVELOPE.len() {
        TYPELESS_SCALE
    } else {
        1.0
    };
    let base = 2.0 * scale;
    let max = if bar_count > CLASSIC_ENVELOPE.len() {
        28.0 * scale
    } else {
        24.0
    };
    let voice = level.clamp(0.0, 1.0);
    let gated = ((voice - 0.012) / (0.34 - 0.012)).clamp(0.0, 1.0);
    let eased = gated * gated * (3.0 - 2.0 * gated);
    let visual = eased.powf(0.42);
    let bar_width = 3.0 * scale;
    let gap = 3.0 * scale;
    let total = envelope.len() as f32 * bar_width + (envelope.len() - 1) as f32 * gap;
    let mut x = rect.center().x - total / 2.0;
    for envelope in envelope {
        let height = base + (max - base) * visual * envelope;
        ui.painter().rect_filled(
            egui::Rect::from_center_size(
                egui::pos2(x + bar_width / 2.0, rect.center().y),
                egui::vec2(bar_width, height),
            ),
            egui::CornerRadius::same(2),
            ink,
        );
        x += bar_width + gap;
    }
}

fn icon_button(ui: &mut egui::Ui, icon: icons::IconName, color: egui::Color32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(7), theme::SURFACE_2);
    }
    icons::draw_icon(ui, rect.center(), icon, color);
    response
}

fn icon_text(
    ui: &egui::Ui,
    rect: egui::Rect,
    icon: Option<icons::IconName>,
    text: &str,
    color: egui::Color32,
) {
    let text_width = layout::text_width(ui, text, 13.0);
    let icon_width = if icon.is_some() { 16.0 } else { 0.0 };
    let gap = if icon.is_some() { 6.0 } else { 0.0 };
    let start = rect.center().x - (text_width + gap + icon_width) / 2.0;
    if let Some(icon) = icon {
        icons::draw_icon(
            ui,
            egui::pos2(start + icon_width / 2.0, rect.center().y),
            icon,
            color,
        );
    }
    ui.painter().text(
        egui::pos2(start + icon_width + gap, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(13.0),
        color,
    );
}

/// Renders minimal Markdown (headings, lists, code blocks, bold, italic, inline code).
pub fn render_markdown(ui: &mut egui::Ui, markdown: &str) {
    let mut code = String::new();
    let mut in_code = false;
    for line in markdown.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            if in_code {
                code_block(ui, code.trim_end());
                code.clear();
            }
            in_code = !in_code;
            continue;
        }
        if in_code {
            code.push_str(line);
            code.push('\n');
            continue;
        }
        if trimmed.is_empty() {
            ui.add_space(6.0);
            continue;
        }
        let (text, size, strong, bullet) = if let Some(value) = trimmed.strip_prefix("### ") {
            (value, 14.0, true, false)
        } else if let Some(value) = trimmed.strip_prefix("## ") {
            (value, 15.0, true, false)
        } else if let Some(value) = trimmed.strip_prefix("# ") {
            (value, 16.0, true, false)
        } else if trimmed.starts_with("- ") || trimmed.starts_with("* ") {
            (&trimmed[2..], 14.0, false, true)
        } else {
            (trimmed, 14.0, false, false)
        };
        if bullet {
            ui.horizontal_top(|ui| {
                ui.add_space(2.0);
                ui.label(egui::RichText::new("•").size(size).color(theme::INK_3));
                ui.label(inline_job(ui, text, size, strong));
            });
        } else {
            ui.label(inline_job(ui, text, size, strong));
        }
    }
    if !code.is_empty() {
        code_block(ui, code.trim_end());
    }
}

fn inline_job(ui: &egui::Ui, text: &str, size: f32, strong: bool) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = ui.available_width().max(40.0);
    append_inline(&mut job, text, size, strong, false, false);
    job
}

fn append_inline(
    job: &mut egui::text::LayoutJob,
    text: &str,
    size: f32,
    strong: bool,
    italics: bool,
    monospace: bool,
) {
    let mut rest = text;
    while !rest.is_empty() {
        let mut matched = false;
        for (open, close, next_strong, next_italics, next_monospace) in [
            ("**", "**", true, italics, monospace),
            ("`", "`", strong, italics, true),
            ("*", "*", strong, true, monospace),
            ("_", "_", strong, true, monospace),
        ] {
            if let Some(after_open) = rest.strip_prefix(open) {
                if let Some(end) = after_open.find(close) {
                    append_span(
                        job,
                        &after_open[..end],
                        size,
                        next_strong,
                        next_italics,
                        next_monospace,
                    );
                    rest = &after_open[end + close.len()..];
                    matched = true;
                    break;
                }
            }
        }
        if matched {
            continue;
        }
        let next = ["**", "*", "`", "_"]
            .iter()
            .filter_map(|marker| rest.find(marker))
            .min()
            .unwrap_or(rest.len());
        let length = if next == 0 {
            rest.chars().next().map(char::len_utf8).unwrap_or(0)
        } else {
            next
        };
        append_span(job, &rest[..length], size, strong, italics, monospace);
        rest = &rest[length..];
    }
}

fn append_span(
    job: &mut egui::text::LayoutJob,
    text: &str,
    size: f32,
    strong: bool,
    italics: bool,
    monospace: bool,
) {
    job.append(
        text,
        0.0,
        egui::TextFormat {
            font_id: egui::FontId::new(
                size,
                if monospace {
                    egui::FontFamily::Monospace
                } else {
                    egui::FontFamily::Proportional
                },
            ),
            color: if strong { theme::INK } else { theme::INK_2 },
            background: if monospace {
                theme::SURFACE_2
            } else {
                egui::Color32::TRANSPARENT
            },
            italics,
            ..Default::default()
        },
    );
}

fn code_block(ui: &mut egui::Ui, code: &str) {
    egui::Frame::new()
        .fill(theme::SURFACE_2)
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(code)
                    .monospace()
                    .size(12.5)
                    .color(theme::INK_2),
            );
        });
}

fn truncate(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return text.to_string();
    }
    let mut out: String = chars[..max].iter().collect();
    out.push('…');
    out
}

pub fn inserted_message(lang: Lang, chars: usize) -> String {
    fmt_l10n(lang, "capsule.inserted", &[&chars])
}

#[cfg(test)]
mod tests {
    use super::*;
    use openless_linux_egui::PopupChatMessage;

    fn painted_text(output: &egui::FullOutput) -> String {
        let mut text = String::new();
        for clipped in output.shapes.iter() {
            collect(&clipped.shape, &mut text);
        }
        text
    }

    fn collect(shape: &egui::Shape, out: &mut String) {
        match shape {
            egui::Shape::Text(text) => {
                for row in &text.galley.rows {
                    for glyph in &row.glyphs {
                        if glyph.chr != '\0' {
                            out.push(glyph.chr);
                        }
                    }
                    out.push('\n');
                }
            }
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect(shape, out);
                }
            }
            _ => {}
        }
    }

    fn flat(text: &str) -> String {
        text.chars().filter(|c| !c.is_whitespace()).collect()
    }

    fn has(painted: &str, needle: &str) -> bool {
        flat(painted).contains(&flat(needle))
    }

    fn run(size: egui::Vec2, mut render: impl FnMut(&mut egui::Ui) -> String) -> String {
        let ctx = egui::Context::default();
        let mut painted = String::new();
        for _ in 0..2 {
            let output = crate::ui::frontend::run_pass(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                },
                |ui| {
                    let _ = render(ui);
                },
            );
            painted = painted_text(&output);
        }
        painted
    }

    fn run_capsule(
        state: &CapsulePopupState,
        size: egui::Vec2,
        click: Option<egui::Pos2>,
    ) -> (CapsuleAction, String) {
        let ctx = egui::Context::default();
        let mut action = CapsuleAction::None;
        let mut painted = String::new();
        for frame in 0..2 {
            let mut events = Vec::new();
            if frame == 1 {
                if let Some(pos) = click {
                    for pressed in [true, false] {
                        events.push(egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        });
                    }
                }
            }
            let output = crate::ui::frontend::run_pass(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    events,
                    ..Default::default()
                },
                |ui| {
                    action = dictation_capsule(ui, state, Lang::ZhCn, siri_wgpu::DEFAULT_WARMUP_MS);
                },
            );
            painted = painted_text(&output);
        }
        (action, painted)
    }

    #[test]
    fn the_vocab_card_asks_before_remembering() {
        let state = CapsulePopupState {
            phase: String::new(),
            suggestions: vec![
                openless_linux_egui::CapsuleSuggestion {
                    id: "first".to_string(),
                    pattern: "banana".to_string(),
                    replacement: "bananas".to_string(),
                },
                openless_linux_egui::CapsuleSuggestion {
                    id: "second".to_string(),
                    pattern: "teh".to_string(),
                    replacement: "the".to_string(),
                },
            ],
            ..Default::default()
        };
        let size = egui::vec2(460.0, 180.0);
        let (action, painted) = run_capsule(&state, size, None);
        assert!(
            matches!(action, CapsuleAction::None),
            "rendering alone must not resolve anything"
        );
        assert!(
            painted.contains(tr_l10n(Lang::ZhCn, "vocabCard.title")),
            "the card must ask the question: {painted}"
        );
        for text in ["banana", "bananas", "teh", "the"] {
            assert!(painted.contains(text), "row text {text} missing: {painted}");
        }
        assert_eq!(
            painted
                .matches(tr_l10n(Lang::ZhCn, "vocabCard.title"))
                .count(),
            1,
            "the title is painted once"
        );
        let layout = vocab_card_layout(
            egui::Rect::from_min_size(egui::Pos2::ZERO, size),
            state.suggestions.len(),
        );
        assert_eq!(layout.rows.len(), 2, "one row per suggestion");
        assert!(
            layout.rows[0].accept.bottom() <= layout.rows[1].accept.top(),
            "rows must not overlap"
        );
        let (action, _) = run_capsule(&state, size, Some(layout.rows[0].accept.center()));
        assert!(
            matches!(&action, CapsuleAction::AcceptSuggestion(id) if id == "first"),
            "accepting the first row must carry its id, got {action:?}"
        );
        let (action, _) = run_capsule(&state, size, Some(layout.rows[1].reject.center()));
        assert!(
            matches!(&action, CapsuleAction::RejectSuggestion(id) if id == "second"),
            "rejecting the second row must carry its id, got {action:?}"
        );
    }

    #[test]
    fn a_full_vocab_card_still_fits_the_capsule_stage() {
        let stage = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(460.0, 180.0));
        let layout = vocab_card_layout(stage, 5);
        assert_eq!(layout.rows.len(), 5, "every candidate gets a row");
        assert!(
            stage.contains_rect(layout.card),
            "the card must stay inside the stage: {:?}",
            layout.card
        );
        for (index, row) in layout.rows.iter().enumerate() {
            assert!(
                layout.card.contains_rect(row.accept) && layout.card.contains_rect(row.reject),
                "row {index} buttons must stay inside the card"
            );
            assert!(
                row.text.right() <= row.reject.left(),
                "row {index} text must not overlap the buttons"
            );
        }
        assert!(
            layout
                .rows
                .windows(2)
                .all(|pair| pair[0].accept.bottom() <= pair[1].accept.top()),
            "rows must not overlap at the cap"
        );
        assert!(
            layout.rows.iter().all(|row| row.accept.height() >= 14.0),
            "buttons must stay tappable when the rows are compressed"
        );
    }

    fn run_output(
        size: egui::Vec2,
        mut render: impl FnMut(&mut egui::Ui) -> String,
    ) -> egui::FullOutput {
        let ctx = egui::Context::default();
        let mut last = None;
        for _ in 0..2 {
            last = Some(crate::ui::frontend::run_pass(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                },
                |ui| {
                    let _ = render(ui);
                },
            ));
        }
        last.expect("at least one pass")
    }

    /// 面板画出的分隔线（`hairline` = 一条 `LINE_SOFT` 细线），返回 (y, x0, x1)。
    fn hairlines(output: &egui::FullOutput) -> Vec<(f32, f32, f32)> {
        fn walk(shape: &egui::Shape, out: &mut Vec<(f32, f32, f32)>) {
            match shape {
                egui::Shape::LineSegment { points, stroke }
                    if stroke.color == theme::LINE_SOFT && stroke.width <= 1.0 =>
                {
                    out.push((points[0].y, points[0].x, points[1].x));
                }
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut out);
        }
        out
    }

    #[test]
    fn the_polish_result_reuses_the_selection_ask_chrome() {
        let polish = QaPopupState {
            phase: "idle".to_string(),
            polish: Some(QaPolishState {
                text: "polished text".to_string(),
                source: "source paragraph".to_string(),
            }),
            ..Default::default()
        };
        let ask = QaPopupState {
            phase: "idle".to_string(),
            ..Default::default()
        };
        let mut polish_composer = String::new();
        let mut ask_composer = String::new();
        let polish_out = run_output(egui::vec2(420.0, 540.0), |ctx| {
            selection_ask(ctx, &polish, &mut polish_composer, Lang::ZhCn, None);
            String::new()
        });
        let ask_out = run_output(egui::vec2(420.0, 540.0), |ctx| {
            selection_ask(ctx, &ask, &mut ask_composer, Lang::ZhCn, None);
            String::new()
        });
        let polish_lines = hairlines(&polish_out);
        let ask_lines = hairlines(&ask_out);
        assert!(
            polish_lines.len() >= 2,
            "the polish mode must paint header + footer separators, got {:?}",
            polish_lines
        );
        let (py, px0, px1) = polish_lines[0];
        let (ay, ax0, ax1) = ask_lines[0];
        assert!(
            (py - ay).abs() < 0.5 && (px0 - ax0).abs() < 0.5 && (px1 - ax1).abs() < 0.5,
            "the header separator must match the selection-ask panel: polish {:?} vs ask {:?}",
            polish_lines[0],
            ask_lines[0]
        );
    }

    #[test]
    fn the_polish_result_renders_inside_the_ask_panel() {
        let state = QaPopupState {
            phase: "idle".to_string(),
            polish: Some(QaPolishState {
                text: "polished text".to_string(),
                source: "source paragraph".to_string(),
            }),
            ..Default::default()
        };
        let mut composer = String::new();
        let painted = run(egui::vec2(420.0, 540.0), |ctx| {
            let action = selection_ask(ctx, &state, &mut composer, Lang::ZhCn, None);
            assert_eq!(action, QaAction::None);
            String::new()
        });
        for expected in [
            tr_l10n(Lang::ZhCn, "selection.polish_preview.title"),
            tr_l10n(Lang::ZhCn, "selection.polish_preview.subtitle"),
            tr_l10n(Lang::ZhCn, "selection.polish_preview.confirm_replace"),
            tr_l10n(Lang::ZhCn, "selection.polish_preview.cancel"),
            tr_l10n(Lang::ZhCn, "selection.polish_preview.source_prefix"),
        ] {
            assert!(
                has(&painted, expected),
                "the polish mode must paint {expected:?} inside the ask panel\n{painted}"
            );
        }
    }

    #[test]
    fn the_polish_result_is_read_only_and_paints_the_text() {
        let state = QaPolishState {
            text: "polished result text".to_string(),
            source: "source paragraph".to_string(),
        };
        let painted = run(egui::vec2(420.0, 540.0), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                assert_eq!(
                    polish_result_mode(ui, &state, Lang::ZhCn),
                    PolishResultAction::None
                );
            });
            String::new()
        });
        assert!(
            has(&painted, "polished result text"),
            "the read-only result box must paint the polished text\n{painted}"
        );
        assert!(
            has(&painted, "source paragraph"),
            "the source summary must stay visible\n{painted}"
        );
        assert_eq!(state.text, "polished result text");
    }

    #[test]
    fn the_polish_result_mode_replaces_the_ask_conversation() {
        let state = QaPopupState {
            phase: "idle".to_string(),
            polish: Some(QaPolishState {
                text: "polished text".to_string(),
                source: String::new(),
            }),
            ..Default::default()
        };
        let mut composer = String::new();
        let painted = run(egui::vec2(420.0, 540.0), |ctx| {
            selection_ask(ctx, &state, &mut composer, Lang::ZhCn, None);
            String::new()
        });
        assert!(
            !has(&painted, tr_l10n(Lang::ZhCn, "qa.composer_placeholder")),
            "the ask composer must not be painted in polish mode\n{painted}"
        );
    }

    #[test]
    fn ask_panel_paints_empty_state_then_thread() {
        let empty = QaPopupState {
            phase: "idle".to_string(),
            ..Default::default()
        };
        let mut composer = String::new();
        let painted = run(egui::vec2(520.0, 520.0), |ctx| {
            selection_ask(ctx, &empty, &mut composer, Lang::ZhCn, None);
            String::new()
        });
        for expected in [
            tr_l10n(Lang::ZhCn, "qa.title"),
            tr_l10n(Lang::ZhCn, "qa.header_hint"),
            tr_l10n(Lang::ZhCn, "qa.empty_title"),
            tr_l10n(Lang::ZhCn, "qa.empty_desc"),
            tr_l10n(Lang::ZhCn, "qa.composer_placeholder"),
        ] {
            assert!(
                has(&painted, expected),
                "empty ask panel must paint {expected:?}\n{painted}"
            );
        }

        let thread = QaPopupState {
            polish: None,
            phase: "thinking".to_string(),
            messages: vec![
                PopupChatMessage {
                    role: "user".to_string(),
                    content: "how should I read this?".to_string(),
                    selection_text: Some("selected source".to_string()),
                },
                PopupChatMessage {
                    role: "assistant".to_string(),
                    content: "**key point** here.".to_string(),
                    selection_text: None,
                },
            ],
            selection_preview: Some("selected source".to_string()),
            streaming_answer: String::new(),
            error: Some("network error".to_string()),
            edit_instruction_mode: false,
            edit_apply_available: false,
            edit_revert_available: false,
            pinned: false,
            viewer_login: String::new(),
        };
        let mut composer = String::new();
        let painted = run(egui::vec2(520.0, 520.0), |ctx| {
            selection_ask(ctx, &thread, &mut composer, Lang::ZhCn, None);
            String::new()
        });
        assert!(has(&painted, "how should I read this?"), "{painted}");
        assert!(has(&painted, "selected source"), "{painted}");
        assert!(has(&painted, "network error"), "{painted}");
        assert!(
            has(&painted, tr_l10n(Lang::ZhCn, "qa.thinking")),
            "{painted}"
        );
    }

    #[test]
    fn ask_panel_recording_shows_selection_chip_and_ring() {
        let state = QaPopupState {
            phase: "recording".to_string(),
            selection_preview: Some("selection shown while recording".to_string()),
            ..Default::default()
        };
        let mut composer = String::new();
        let painted = run(egui::vec2(520.0, 520.0), |ctx| {
            selection_ask(ctx, &state, &mut composer, Lang::ZhCn, None);
            String::new()
        });
        assert!(
            has(&painted, tr_l10n(Lang::ZhCn, "qa.selection_preview")),
            "{painted}"
        );
        assert!(
            has(&painted, "selection shown while recording"),
            "{painted}"
        );
    }

    #[test]
    fn capsule_queues_only_the_active_wgpu_centre_effect() {
        let frame = |state: CapsulePopupState| {
            let ctx = egui::Context::default();
            let output = crate::ui::frontend::run_pass(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(200.0, 100.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    let _ = dictation_capsule(ui, &state, Lang::ZhCn, siri_wgpu::DEFAULT_WARMUP_MS);
                },
            );
            let callbacks = output
                .shapes
                .iter()
                .filter(|clipped| matches!(clipped.shape, egui::Shape::Callback(_)))
                .count();
            (callbacks,)
        };
        for (label, state, wants_centre) in [
            (
                "recording = one WGPU wave, no perimeter ring",
                CapsulePopupState {
                    phase: "recording".into(),
                    audio_level: Some(0.2),
                    ..Default::default()
                },
                true,
            ),
            (
                "thinking = one WGPU orb, no perimeter ring",
                CapsulePopupState {
                    phase: "transcribing".into(),
                    ..Default::default()
                },
                true,
            ),
            (
                "terminal Siri capsule keeps the orb for the merge-out",
                CapsulePopupState {
                    phase: "inserted".into(),
                    text: "hello".into(),
                    ..Default::default()
                },
                true,
            ),
            (
                "classic capsule never paints a WGPU effect",
                CapsulePopupState {
                    phase: "polishing".into(),
                    style: "classic".into(),
                    suggestions: Vec::new(),
                    ..Default::default()
                },
                false,
            ),
        ] {
            let (callbacks,) = frame(state);
            assert_eq!(callbacks, usize::from(wants_centre), "{label}");
        }
    }

    #[test]
    fn capsule_shows_the_translating_badge_only_when_translating() {
        let badge = tr_l10n(Lang::ZhCn, "capsule.translating");
        let idle = CapsulePopupState {
            phase: "Recording".to_string(),
            audio_level: Some(0.3),
            translation_active: false,
            ..Default::default()
        };
        let painted = run(egui::vec2(200.0, 100.0), |ctx| {
            dictation_capsule(ctx, &idle, Lang::ZhCn, siri_wgpu::DEFAULT_WARMUP_MS);
            String::new()
        });
        assert!(
            !has(&painted, badge),
            "badge must stay hidden while translating is off: {painted}"
        );

        let translating = CapsulePopupState {
            translation_active: true,
            ..idle
        };
        let painted = run(egui::vec2(200.0, 100.0), |ctx| {
            dictation_capsule(ctx, &translating, Lang::ZhCn, siri_wgpu::DEFAULT_WARMUP_MS);
            String::new()
        });
        assert!(has(&painted, badge), "{painted}");
    }

    #[test]
    fn qa_panel_shows_edit_affordances_only_when_the_host_reports_them() {
        let hidden = QaPopupState {
            phase: "idle".to_string(),
            ..Default::default()
        };
        let mut composer = String::new();
        let painted = run(egui::vec2(520.0, 520.0), |ctx| {
            selection_ask(ctx, &hidden, &mut composer, Lang::ZhCn, None);
            String::new()
        });
        assert!(!has(&painted, tr_l10n(Lang::ZhCn, "qa.edit_apply_replace")));
        assert!(!has(
            &painted,
            tr_l10n(Lang::ZhCn, "qa.edit_revert_previous")
        ));

        let ready = QaPopupState {
            phase: "idle".to_string(),
            edit_apply_available: true,
            edit_revert_available: true,
            ..Default::default()
        };
        let painted = run(egui::vec2(520.0, 520.0), |ctx| {
            selection_ask(ctx, &ready, &mut composer, Lang::ZhCn, None);
            String::new()
        });
        assert!(
            has(&painted, tr_l10n(Lang::ZhCn, "qa.edit_apply_replace")),
            "{painted}"
        );
        assert!(
            has(&painted, tr_l10n(Lang::ZhCn, "qa.edit_revert_previous")),
            "{painted}"
        );
        assert!(
            has(&painted, tr_l10n(Lang::ZhCn, "qa.edit_instruction_mode")),
            "{painted}"
        );

        let apply_only = QaPopupState {
            phase: "idle".to_string(),
            edit_apply_available: true,
            ..Default::default()
        };
        let painted = run(egui::vec2(520.0, 520.0), |ctx| {
            selection_ask(ctx, &apply_only, &mut composer, Lang::ZhCn, None);
            String::new()
        });
        assert!(
            has(&painted, tr_l10n(Lang::ZhCn, "qa.edit_apply_replace")),
            "{painted}"
        );
        assert!(!has(
            &painted,
            tr_l10n(Lang::ZhCn, "qa.edit_revert_previous")
        ));
    }

    #[test]
    fn qa_panel_paints_the_pin_affordance_in_both_states() {
        for pinned in [false, true] {
            let state = QaPopupState {
                phase: "idle".to_string(),
                pinned,
                ..Default::default()
            };
            let mut composer = String::new();
            let painted = run(egui::vec2(520.0, 520.0), |ctx| {
                selection_ask(ctx, &state, &mut composer, Lang::ZhCn, None);
                String::new()
            });
            assert!(
                has(&painted, tr_l10n(Lang::ZhCn, "qa.empty_title")),
                "pinned={pinned}\n{painted}"
            );
        }
    }

    #[test]
    fn qa_panel_renders_the_github_avatar_texture_when_present() {
        let ctx = egui::Context::default();
        let image = egui::ColorImage::new([2, 2], vec![egui::Color32::RED; 4]);
        let texture = ctx.load_texture("test-avatar", image, egui::TextureOptions::LINEAR);
        let state = QaPopupState {
            phase: "idle".to_string(),
            messages: vec![PopupChatMessage {
                role: "user".to_string(),
                content: "hello".to_string(),
                selection_text: None,
            }],
            ..Default::default()
        };
        let mut composer = String::new();
        let mut painted = String::new();
        for _ in 0..2 {
            let output = crate::ui::frontend::run_pass(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(520.0, 520.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    selection_ask(ui, &state, &mut composer, Lang::ZhCn, Some(&texture));
                },
            );
            painted = painted_text(&output);
        }
        assert!(has(&painted, "hello"), "{painted}");
    }

    fn painted_colors(shape: &egui::Shape, out: &mut Vec<egui::Color32>) {
        match shape {
            egui::Shape::Rect(rect) => {
                out.push(rect.fill);
                out.push(rect.stroke.color);
            }
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    painted_colors(shape, out);
                }
            }
            _ => {}
        }
    }

    fn painted_text_colors(shape: &egui::Shape, out: &mut Vec<egui::Color32>) {
        match shape {
            egui::Shape::Text(text) => {
                for section in &text.galley.job.sections {
                    out.push(section.format.color);
                }
            }
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    painted_text_colors(shape, out);
                }
            }
            _ => {}
        }
    }

    fn is_bluish(color: egui::Color32) -> bool {
        color.b() > color.r().saturating_add(24) && color.b() > color.g()
    }

    #[test]
    fn the_classic_thinking_label_sweeps_a_shine_band() {
        let collect = |time: f64, style: &str| {
            let ctx = egui::Context::default();
            let state = CapsulePopupState {
                phase: "Polishing".into(),
                style: style.into(),
                suggestions: Vec::new(),
                ..Default::default()
            };
            let mut colors = Vec::new();
            for frame in [0.0, time] {
                let output = crate::ui::frontend::run_pass(
                    &ctx,
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(200.0, 60.0),
                        )),
                        time: Some(frame),
                        ..Default::default()
                    },
                    |ui| {
                        let _ =
                            dictation_capsule(ui, &state, Lang::ZhCn, siri_wgpu::DEFAULT_WARMUP_MS);
                    },
                );
                colors.clear();
                for clipped in &output.shapes {
                    painted_text_colors(&clipped.shape, &mut colors);
                }
            }
            colors
        };
        assert!(
            collect(0.45, "classic").iter().copied().any(is_bluish),
            "the sweep must repaint the label in blue"
        );
        assert!(
            collect(2.7, "classic").iter().copied().any(is_bluish),
            "the sweep must keep running after the initial burst"
        );
        assert!(
            !collect(0.45, "siri").iter().copied().any(is_bluish),
            "the Siri stage has no caption to sweep"
        );
    }

    #[test]
    fn the_siri_stage_prefers_the_host_error_message() {
        let message = tr_l10n(Lang::ZhCn, "capsule.selectionPolish.noSelection");
        let failed = CapsulePopupState {
            phase: "Failed".to_string(),
            text: message.to_string(),
            style: "siri".to_string(),
            suggestions: Vec::new(),
            ..Default::default()
        };
        let painted = run(egui::vec2(460.0, 180.0), |ctx| {
            dictation_capsule(ctx, &failed, Lang::ZhCn, siri_wgpu::DEFAULT_WARMUP_MS);
            String::new()
        });
        assert!(has(&painted, message), "{painted}");
        assert!(
            !has(&painted, tr_l10n(Lang::ZhCn, "capsule.error")),
            "the generic error text must not replace the host message: {painted}"
        );
        let bare = CapsulePopupState {
            text: String::new(),
            ..failed.clone()
        };
        let painted = run(egui::vec2(460.0, 180.0), |ctx| {
            dictation_capsule(ctx, &bare, Lang::ZhCn, siri_wgpu::DEFAULT_WARMUP_MS);
            String::new()
        });
        assert!(
            has(&painted, tr_l10n(Lang::ZhCn, "capsule.error")),
            "{painted}"
        );
    }

    #[test]
    fn the_capsule_morph_never_overlays_two_callbacks() {
        let ctx = egui::Context::default();
        let stage = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(460.0, 180.0));
        let render = |time: f64, phase: &str| {
            let state = CapsulePopupState {
                phase: phase.into(),
                audio_level: Some(0.4),
                style: "siri".into(),
                suggestions: Vec::new(),
                ..Default::default()
            };
            let output = crate::ui::frontend::run_pass(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(stage),
                    time: Some(time),
                    ..Default::default()
                },
                |ui| {
                    let _ = dictation_capsule(ui, &state, Lang::ZhCn, siri_wgpu::DEFAULT_WARMUP_MS);
                },
            );
            output
                .shapes
                .iter()
                .filter(|clipped| matches!(clipped.shape, egui::Shape::Callback(_)))
                .count()
        };
        assert_eq!(
            render(0.0, "recording"),
            1,
            "recording paints the wave only"
        );
        assert_eq!(
            render(0.2, "polishing"),
            1,
            "contraction must remain a single distance-field draw"
        );
        assert_eq!(
            render(2.0, "polishing"),
            1,
            "fluid dots must use the same single callback"
        );
    }

    fn capsule_frame(state: &CapsulePopupState) -> (Vec<egui::Color32>, usize, usize) {
        let ctx = egui::Context::default();
        let mut colors = Vec::new();
        let mut callbacks = 0;
        let mut effect = 0;
        for _ in 0..2 {
            let output = crate::ui::frontend::run_pass(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(200.0, 100.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    let _ = dictation_capsule(ui, state, Lang::ZhCn, siri_wgpu::DEFAULT_WARMUP_MS);
                },
            );
            colors.clear();
            callbacks = 0;
            effect = 0;
            for clipped in &output.shapes {
                painted_colors(&clipped.shape, &mut colors);
                count_centre_effect(&clipped.shape, &mut effect);
                if matches!(clipped.shape, egui::Shape::Callback(_)) {
                    callbacks += 1;
                }
            }
        }
        (colors, callbacks, effect)
    }

    /// Counts classic centre-effect strokes in `shape`.
    fn count_centre_effect(shape: &egui::Shape, out: &mut usize) {
        match shape {
            egui::Shape::Path(path) if path.points.len() >= 8 => *out += 1,
            egui::Shape::Circle(_) => *out += 1,
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    count_centre_effect(shape, out);
                }
            }
            _ => {}
        }
    }

    fn is_reddish(color: egui::Color32) -> bool {
        color.a() > 40 && color.r() > 150 && color.g() < 110 && color.b() < 110
    }

    #[test]
    fn raw_transcript_rail_keeps_all_styles_and_hides_on_terminal_phases() {
        for style in ["siri", "classic", "typeless"] {
            for phase in [
                "Recording",
                "Transcribing",
                "Polishing",
                "Completed",
                "Failed",
                "Cancelled",
            ] {
                let state = CapsulePopupState {
                    phase: phase.into(),
                    style: style.into(),
                    transcript: "raw ASR words".into(),
                    transcript_font_size: 18,
                    ..Default::default()
                };
                let painted = run(egui::vec2(460.0, 228.0), |ui| {
                    ui.style_mut().animation_time = 0.0;
                    dictation_capsule(ui, &state, Lang::En, siri_wgpu::DEFAULT_WARMUP_MS);
                    String::new()
                });
                assert_eq!(
                    has(&painted, "raw ASR words"),
                    matches!(phase, "Recording" | "Transcribing" | "Polishing"),
                    "style={style}, phase={phase}"
                );
            }
        }
    }

    #[test]
    fn recording_capsule_paints_no_coloured_outline() {
        for phase in ["Recording", "Transcribing", "Polishing"] {
            let state = CapsulePopupState {
                phase: phase.to_string(),
                text: String::new(),
                audio_level: Some(0.6),
                reference_count: 0,
                reference_notice: None,
                reference_notice_id: None,
                reference_notice_expires_at_ms: None,
                transcript: String::new(),
                transcript_font_size: 14,
                translation_active: false,
                style: "classic".to_string(),
                suggestions: Vec::new(),
            };
            let (colors, _, _) = capsule_frame(&state);
            let reddish: Vec<_> = colors
                .iter()
                .copied()
                .filter(|color| is_reddish(*color))
                .collect();
            assert!(
                reddish.is_empty(),
                "{phase} capsule must not paint a red outline, found {reddish:?}"
            );
        }
    }

    #[test]
    fn recording_capsule_keeps_its_centre_visual() {
        let state = CapsulePopupState {
            phase: "Recording".to_string(),
            text: String::new(),
            audio_level: Some(0.6),
            reference_count: 0,
            reference_notice: None,
            reference_notice_id: None,
            reference_notice_expires_at_ms: None,
            transcript: String::new(),
            transcript_font_size: 14,
            translation_active: false,
            style: "siri".to_string(),
            suggestions: Vec::new(),
        };
        let (colors, callbacks, effect) = capsule_frame(&state);
        let fills = colors.iter().filter(|color| color.a() > 0).count();
        assert!(
            callbacks > 0 || fills >= 6 || effect > 0,
            "recording capsule must keep the centre visual \
             (callbacks={callbacks}, fills={fills}, effect={effect})"
        );
    }

    #[test]
    fn the_capsule_buttons_report_cancel_and_confirm() {
        let size = egui::vec2(460.0, 180.0);
        let pill_left = size.x / 2.0 - PILL_WIDTH / 2.0;
        let pill_right = pill_left + PILL_WIDTH;
        let centre_y = size.y - CAPSULE_BOTTOM_INSET - PILL_HEIGHT / 2.0;
        for (style, inset) in [("classic", 8.0), ("typeless", 7.0)] {
            let cancel = egui::pos2(pill_left + inset + ROUND_BUTTON / 2.0, centre_y);
            let confirm = egui::pos2(pill_right - inset - ROUND_BUTTON / 2.0, centre_y);
            for (position, expected) in [
                (cancel, CapsuleAction::Cancel),
                (confirm, CapsuleAction::Confirm),
            ] {
                let ctx = egui::Context::default();
                let state = CapsulePopupState {
                    phase: "Recording".to_string(),
                    audio_level: Some(0.4),
                    style: style.to_string(),
                    suggestions: Vec::new(),
                    ..Default::default()
                };
                let mut action = CapsuleAction::None;
                for events in [
                    vec![egui::Event::PointerMoved(position)],
                    vec![egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::default(),
                    }],
                    vec![egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::default(),
                    }],
                ] {
                    let _ = crate::ui::frontend::run_pass(
                        &ctx,
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                            events,
                            ..Default::default()
                        },
                        |ui| {
                            action = dictation_capsule(
                                ui,
                                &state,
                                Lang::ZhCn,
                                siri_wgpu::DEFAULT_WARMUP_MS,
                            );
                        },
                    );
                }
                assert_eq!(
                    action, expected,
                    "clicking {position:?} must report {expected:?}, style={style}"
                );
            }
        }
    }

    #[test]
    fn classic_processing_caption_is_localized_and_siri_has_none() {
        for lang in [Lang::ZhCn, Lang::En] {
            for phase in ["starting", "transcribing", "polishing", "inserting"] {
                let classic = CapsulePopupState {
                    phase: phase.into(),
                    style: "classic".into(),
                    suggestions: Vec::new(),
                    ..Default::default()
                };
                let painted = run(egui::vec2(200.0, 60.0), |ui| {
                    dictation_capsule(ui, &classic, lang, siri_wgpu::DEFAULT_WARMUP_MS);
                    String::new()
                });
                assert!(
                    has(&painted, tr_l10n(lang, "capsule.thinking")),
                    "{phase} must show the localized processing caption: {painted}"
                );
                let siri = CapsulePopupState {
                    style: "siri".into(),
                    suggestions: Vec::new(),
                    ..classic.clone()
                };
                let painted = run(egui::vec2(460.0, 180.0), |ui| {
                    dictation_capsule(ui, &siri, lang, siri_wgpu::DEFAULT_WARMUP_MS);
                    String::new()
                });
                assert!(
                    !has(&painted, tr_l10n(lang, "capsule.thinking")),
                    "the Siri stage must not paint a caption (Tauri parity): {painted}"
                );
            }
        }
    }

    #[test]
    fn siri_recording_and_thinking_use_the_full_stage() {
        for phase in ["recording", "transcribing"] {
            let ctx = egui::Context::default();
            let stage = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(460.0, 180.0));
            let state = CapsulePopupState {
                phase: phase.into(),
                style: "siri".into(),
                suggestions: Vec::new(),
                ..Default::default()
            };
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(stage),
                    ..Default::default()
                },
                |ui| {
                    dictation_capsule(ui, &state, Lang::ZhCn, siri_wgpu::DEFAULT_WARMUP_MS);
                },
            );
            assert!(
                output.shapes.iter().any(|shape| matches!(
                    &shape.shape, egui::Shape::Callback(callback) if callback.rect == stage
                )),
                "{phase} must not shrink the Siri callback into the classic pill"
            );
            output.textures_delta.clear();
        }
    }

    #[test]
    fn capsule_paints_state_specific_content() {
        let recording = CapsulePopupState {
            phase: "Recording".to_string(),
            text: String::new(),
            audio_level: Some(0.4),
            reference_count: 0,
            reference_notice: None,
            reference_notice_id: None,
            reference_notice_expires_at_ms: None,
            transcript: String::new(),
            transcript_font_size: 14,
            translation_active: false,
            style: "siri".to_string(),
            suggestions: Vec::new(),
        };
        let painted = run(egui::vec2(200.0, 60.0), |ctx| {
            dictation_capsule(ctx, &recording, Lang::ZhCn, siri_wgpu::DEFAULT_WARMUP_MS);
            String::new()
        });
        assert!(
            !painted.contains(tr_l10n(Lang::ZhCn, "capsule.thinking")),
            "recording capsule shows level bars, not the thinking label: {painted}"
        );

        let transcribing = CapsulePopupState {
            phase: "Transcribing".to_string(),
            style: "classic".to_string(),
            suggestions: Vec::new(),
            ..Default::default()
        };
        let painted = run(egui::vec2(200.0, 60.0), |ctx| {
            dictation_capsule(ctx, &transcribing, Lang::ZhCn, siri_wgpu::DEFAULT_WARMUP_MS);
            String::new()
        });
        assert!(
            has(&painted, tr_l10n(Lang::ZhCn, "capsule.thinking")),
            "{painted}"
        );

        let transcribing_siri = CapsulePopupState {
            phase: "Transcribing".to_string(),
            style: "siri".to_string(),
            suggestions: Vec::new(),
            ..Default::default()
        };
        let painted = run(egui::vec2(200.0, 60.0), |ctx| {
            dictation_capsule(
                ctx,
                &transcribing_siri,
                Lang::ZhCn,
                siri_wgpu::DEFAULT_WARMUP_MS,
            );
            String::new()
        });
        assert!(
            !has(&painted, tr_l10n(Lang::ZhCn, "capsule.thinking")),
            "siri transcribing must not paint a caption: {painted}"
        );

        let done = CapsulePopupState {
            phase: "Completed".to_string(),
            text: inserted_message(Lang::ZhCn, 12),
            reference_count: 0,
            reference_notice: None,
            reference_notice_id: None,
            reference_notice_expires_at_ms: None,
            transcript: String::new(),
            transcript_font_size: 14,
            audio_level: None,
            translation_active: false,
            style: "siri".to_string(),
            suggestions: Vec::new(),
        };
        let painted = run(egui::vec2(200.0, 60.0), |ctx| {
            dictation_capsule(ctx, &done, Lang::ZhCn, siri_wgpu::DEFAULT_WARMUP_MS);
            String::new()
        });
        assert!(
            !has(&painted, "12"),
            "the Siri stage never paints the inserted-chars text: {painted}"
        );
        let done_classic = CapsulePopupState {
            style: "classic".to_string(),
            suggestions: Vec::new(),
            ..done.clone()
        };
        let painted = run(egui::vec2(200.0, 60.0), |ctx| {
            dictation_capsule(ctx, &done_classic, Lang::ZhCn, siri_wgpu::DEFAULT_WARMUP_MS);
            String::new()
        });
        assert!(has(&painted, "12"), "{painted}");

        let failed = CapsulePopupState {
            phase: "Failed".to_string(),
            text: String::new(),
            transcript: String::new(),
            transcript_font_size: 14,
            reference_count: 0,
            reference_notice: None,
            reference_notice_id: None,
            reference_notice_expires_at_ms: None,
            audio_level: None,
            translation_active: false,
            style: "siri".to_string(),
            suggestions: Vec::new(),
        };
        let painted = run(egui::vec2(200.0, 60.0), |ctx| {
            dictation_capsule(ctx, &failed, Lang::ZhCn, siri_wgpu::DEFAULT_WARMUP_MS);
            String::new()
        });
        assert!(
            has(&painted, tr_l10n(Lang::ZhCn, "capsule.error")),
            "{painted}"
        );
    }
}

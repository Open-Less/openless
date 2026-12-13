use super::{design, icons, Step, View};
use egui::{vec2, Align, Color32, Layout, Rect, RichText, Sense, Stroke, Ui};

pub(super) fn action(ui: &mut Ui, label: &str, icon: &str, primary: bool, enabled: bool) -> bool {
    let leading = icon == "chevLeft";
    let ink = if primary {
        Color32::WHITE
    } else {
        ui.visuals().weak_text_color()
    };
    let text = ui.painter().layout_no_wrap(
        label.to_owned(),
        design::semibold(if primary { 14.0 } else { 13.0 }),
        ink,
    );
    let icon_width = if icon.is_empty() { 0.0 } else { 21.0 };
    let padding = if primary { 18.0 } else { 10.0 };
    let size = vec2(
        text.size().x + icon_width + 2.0 * padding,
        if primary { 42.0 } else { 30.0 },
    );
    ui.add_enabled_ui(enabled, |ui| {
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
        if primary {
            let base = design::primary_fill(ui);
            let hover = ui
                .ctx()
                .animate_bool(response.id.with("hover"), response.hovered());
            let fill = if response.is_pointer_button_down_on() {
                base.lerp_to_gamma(Color32::BLACK, 0.20)
            } else {
                base.lerp_to_gamma(ink, 0.12 * hover)
            };
            ui.painter().rect_filled(rect, 15, fill);
        }
        if response.has_focus() && !response.hovered() {
            ui.painter().rect_stroke(
                rect.expand(2.0),
                16,
                Stroke::new(1.0, ui.visuals().hyperlink_color),
                egui::StrokeKind::Outside,
            );
        }
        let start =
            rect.left_center() + vec2(padding + if leading { icon_width } else { 0.0 }, 0.0);
        if !primary {
            ui.painter().hline(
                start.x..=start.x + text.size().x,
                start.y + text.size().y * 0.5,
                Stroke::new(0.8, ink),
            );
        }
        if !icon.is_empty() {
            let x = if leading {
                rect.left() + padding + 7.0
            } else {
                rect.right() - padding - 7.0
            };
            icons::paint(ui, icon, egui::pos2(x, start.y), 14.0, ink);
        }
        ui.painter()
            .galley(start - vec2(0.0, text.size().y * 0.5), text, ink);
        response.clicked()
    })
    .inner
}

pub(super) fn permission(ui: &mut Ui, view: &View<'_>, step: Step, status: &str, granted: bool) {
    let mic = step == Step::Microphone;
    design::panel(ui)
        .inner_margin(20)
        .fill(ui.visuals().faint_bg_color)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                icons::icon(
                    ui,
                    if mic { "mic" } else { "shield" },
                    22.0,
                    ui.visuals().text_color(),
                );
                ui.label(view.t(if granted {
                    "desktopGuide.allowed"
                } else {
                    "desktopGuide.pending"
                }));
                if granted {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        icons::icon(ui, "check", 18.0, Color32::from_rgb(34, 180, 110));
                    });
                }
            });
        });
    let hint = match status {
        "noDevice" => "desktopGuide.unavailable",
        _ if cfg!(windows) && mic && !granted => "desktopGuide.windowsMicrophoneHint",
        _ if mic => "desktopGuide.microphoneHint",
        _ => "desktopGuide.accessibilityHint",
    };
    ui.add_space(6.0);
    ui.weak(view.t(hint));
}

pub(super) fn pipeline(ui: &mut Ui, view: &mut View<'_>, mode: &str) {
    let choices = [
        (
            "traditional",
            "volume",
            "desktopGuide.traditional",
            "desktopGuide.traditionalHint",
        ),
        (
            "multimodal",
            "sparkle",
            "desktopGuide.multimodal",
            "desktopGuide.multimodalHint",
        ),
    ];
    let stacked = ui.ctx().content_rect().width() <= 700.0;
    let width = if stacked {
        ui.available_width()
    } else {
        (ui.available_width() - 16.0) / 2.0
    };
    let choices = choices.map(|(id, icon, name, hint)| {
        let selected = mode == id;
        let ink = ui.visuals().text_color();
        let title =
            ui.painter()
                .layout(view.t(name).into(), design::medium(14.0), ink, width - 48.0);
        let description = ui.painter().layout(
            view.t(hint).into(),
            design::medium(12.0),
            if selected {
                ink
            } else {
                ui.visuals().weak_text_color()
            },
            width - 48.0,
        );
        (id, icon, title, description)
    });
    let height = choices
        .iter()
        .map(|(_, _, title, hint)| 104.0 + title.size().y + hint.size().y)
        .fold(0.0, f32::max);
    let size = if stacked {
        vec2(width, height * 2.0 + 16.0)
    } else {
        vec2(ui.available_width(), height)
    };
    let (area, _) = ui.allocate_exact_size(size, Sense::hover());
    let indicator = ui.painter().add(egui::Shape::Noop);
    let mut target = None;
    for (index, (id, icon, title, hint)) in choices.into_iter().enumerate() {
        let offset = if stacked {
            vec2(0.0, height + 16.0)
        } else {
            vec2(width + 16.0, 0.0)
        };
        let rect = Rect::from_min_size(area.min + offset * index as f32, vec2(width, height));
        let enabled = !view.busy("update_setting_fields") && view.prefs().is_object();
        let response = ui.interact(
            rect,
            ui.scope_id().with(("guide-mode", id)),
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, enabled, mode == id, title.text())
        });
        if mode == id {
            target = Some((response.id, rect));
        } else if response.clicked() {
            crate::services::activate(view, id);
        }
        ui.painter()
            .rect_filled(rect.shrink(1.0), 15, ui.visuals().faint_bg_color);
        let origin = rect.min + vec2(24.0, 24.0);
        icons::paint(
            ui,
            icon,
            origin + vec2(11.5, 11.5),
            23.0,
            ui.visuals().text_color(),
        );
        let hint_y = origin.y + 47.0 + title.size().y;
        ui.painter()
            .galley(origin + vec2(0.0, 35.0), title, ui.visuals().text_color());
        ui.painter().galley(
            egui::pos2(origin.x, hint_y),
            hint,
            ui.visuals().weak_text_color(),
        );
    }
    if let Some((id, rect)) = target {
        let position = crate::motion::selection_rect(ui, id, rect);
        let border = Stroke::new(1.0, ui.visuals().weak_text_color());
        ui.painter().set(
            indicator,
            egui::Shape::rect_stroke(position, 16, border, egui::StrokeKind::Inside),
        );
    }
}

pub(super) fn progress(ui: &mut Ui, step: Step) {
    for item in [
        Step::Tutorial,
        Step::Advanced,
        Step::Materials,
        Step::Finish,
    ] {
        let active = item == step;
        let (rect, _) =
            ui.allocate_exact_size(vec2(if active { 18.0 } else { 6.0 }, 6.0), Sense::hover());
        ui.painter().rect_filled(
            rect,
            3,
            if active {
                ui.visuals().text_color()
            } else {
                ui.visuals().widgets.inactive.bg_fill
            },
        );
    }
}

pub(super) fn description(ui: &mut Ui, label: &str) {
    ui.label(
        RichText::new(label)
            .size(14.0)
            .line_height(Some(26.6))
            .color(ui.visuals().weak_text_color()),
    );
}

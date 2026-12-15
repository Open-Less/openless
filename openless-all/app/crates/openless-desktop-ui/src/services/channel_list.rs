use crate::{ui as design, View};
use egui::{
    vec2, Align, Button, Color32, Frame, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, Vec2,
};
use openless_capsule::icons::svg_texture;

// Kubai duotone masks used by EmptyStateArt. The shared SVG cache retains alpha only.
const SPARKLES: [&str; 2] = [
    r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 16 16"><path transform="translate(8 8) scale(1.083) translate(-8 -8)" d="M6.041 5.101A0.75 0.75 0 0 1 7.519 5.101A2.917 2.917 0 0 0 10.899 8.481A0.75 0.75 0 0 1 10.899 9.959A2.917 2.917 0 0 0 7.519 13.339A0.75 0.75 0 0 1 6.041 13.339A2.917 2.917 0 0 0 2.661 9.959A0.75 0.75 0 0 1 2.661 8.481A2.917 2.917 0 0 0 6.041 5.101Z"/></svg>"#,
    r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 16 16"><path transform="translate(8 8) scale(1.083) translate(-8 -8)" d="M11.25 2.483A0.5 0.5 0 0 1 12.25 2.483A1.313 1.313 0 0 0 13.517 3.75A0.5 0.5 0 0 1 13.517 4.75A1.313 1.313 0 0 0 12.25 6.017A0.5 0.5 0 0 1 11.25 6.017A1.313 1.313 0 0 0 9.983 4.75A0.5 0.5 0 0 1 9.983 3.75A1.313 1.313 0 0 0 11.25 2.483Z"/></svg>"#,
];
const MIC: [&str; 2] = [
    r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 16 16"><rect x="4.5" y="1" width="7" height="8.5" rx="3.5"/></svg>"#,
    r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 16 16"><path d="M2.75 4.75V6a5.25 5.25 0 0 0 10.5 0V4.75M8 11v3.25" fill="none" stroke="black" stroke-width="1.25" stroke-linecap="round"/><rect x="5" y="13.5" width="6" height="1.5" rx=".75"/></svg>"#,
];

fn palette(ui: &Ui) -> (Color32, Color32) {
    if ui.visuals().dark_mode {
        (Color32::from_rgb(42, 42, 46), Color32::from_rgb(39, 39, 42))
    } else {
        (
            Color32::from_rgb(244, 244, 245),
            Color32::from_rgb(228, 228, 231),
        )
    }
}

pub(super) fn channel(ui: &mut Ui, active: bool, content: impl FnOnce(&mut Ui)) {
    let (surface, edge) = if active {
        palette(ui)
    } else {
        (Color32::TRANSPARENT, Color32::TRANSPARENT)
    };
    Frame::new()
        .fill(surface)
        .stroke(Stroke::new(0.5, edge))
        .corner_radius(16)
        .inner_margin(Margin::symmetric(12, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        });
}

fn tile(ui: &mut Ui, kind: &str, surface: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::hover());
    let accent = ui.visuals().hyperlink_color;
    let (fill, border) = if ui.visuals().dark_mode {
        (
            surface.lerp_to_gamma(accent, 0.16),
            Color32::from_rgba_unmultiplied(116, 183, 255, 77),
        )
    } else {
        (
            Color32::from_rgb(239, 244, 255),
            Color32::from_rgba_unmultiplied(96, 165, 250, 61),
        )
    };
    ui.painter().rect_filled(rect, 12, fill);
    ui.painter()
        .rect_stroke(rect, 12, Stroke::new(0.5, border), egui::StrokeKind::Inside);
    let layers = if kind == "asr" { MIC } else { SPARKLES };
    let icon = Rect::from_center_size(rect.center(), Vec2::splat(22.0));
    for (index, svg) in layers.iter().enumerate() {
        let name = format!("channel-empty-{kind}-{index}");
        if let Some(texture) = svg_texture(ui.ctx(), &name, svg, 22.0) {
            let color = if index == 0 {
                surface.lerp_to_gamma(accent, 0.26)
            } else {
                accent
            };
            egui::Image::from_texture(&texture)
                .tint(color)
                .paint_at(ui, icon);
        }
    }
}

fn action_width(ui: &Ui, label: &str, primary: bool) -> f32 {
    let font = design::semibold(if primary { 14.0 } else { 13.0 });
    let width = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, Color32::WHITE)
        .size()
        .x;
    (width + if primary { 58.0 } else { 44.0 })
        .ceil()
        .min(ui.available_width())
}

fn add_button(ui: &mut Ui, label: &str, primary: bool, enabled: bool, width: f32) -> bool {
    let size = if primary { 16.0 } else { 14.0 };
    if primary {
        let fg = if enabled {
            Color32::WHITE
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 160)
        };
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_owned(), design::semibold(14.0), fg);
        let sense = if enabled { Sense::click() } else { Sense::hover() };
        let (rect, response) = ui.allocate_exact_size(vec2(width, 40.0), sense);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
        let press = if enabled {
            crate::motion::spring_bool(
                ui,
                response.id.with("press"),
                response.is_pointer_button_down_on(),
                crate::motion::DURATION_HOVER,
                crate::motion::ease_out,
            )
        } else {
            0.0
        };
        let hover_t = if enabled {
            crate::motion::spring_bool(
                ui,
                response.id.with("hover"),
                response.hovered() || response.has_focus(),
                crate::motion::DURATION_HOVER,
                crate::motion::ease_out,
            )
        } else {
            0.0
        };
        let base = if enabled {
            design::primary_fill(ui)
        } else {
            design::primary_fill(ui).gamma_multiply(0.55)
        };
        let border = base.lerp_to_gamma(Color32::BLACK, 0.24);
        let painted = design::paint_tactile_chrome(ui, rect, 20.0, base, border, press, hover_t, true);
        let total_w = size + 6.0 + galley.size().x;
        let start_x = painted.center().x - total_w * 0.5;
        crate::icons::paint(
            ui,
            "line-plus",
            egui::pos2(start_x + size * 0.5, painted.center().y),
            size,
            fg,
        );
        ui.painter().galley(
            egui::pos2(start_x + size + 6.0, painted.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );
        #[cfg(feature = "desktop-qa")]
        crate::qa::button(ui.ctx(), label, &response);
        return response.clicked();
    }

    let color = design::secondary(ui);
    let text = RichText::new(label)
        .font(design::semibold(13.0))
        .color(color);
    let plus = egui::Atom::paint(Vec2::splat(size), move |ui, args| {
        crate::icons::paint(ui, "line-plus", args.rect.center(), size, color);
    });
    let button = Button::new((plus, text))
        .gap(4.0)
        .wrap()
        .frame(false)
        .min_size(vec2(width, 26.0));
    let response = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding = vec2(12.0, 4.0);
            ui.add_enabled(enabled, button)
        })
        .inner;
    #[cfg(feature = "desktop-qa")]
    crate::qa::button(ui.ctx(), label, &response);
    response.clicked()
}

pub(super) fn heading(ui: &mut Ui, view: &View<'_>, kind: &str, enabled: bool) -> bool {
    let action = view.t("settings.channels.add");
    let width = ui.available_width();
    let button_width = action_width(ui, action, true);
    let inline = width >= 260.0 + 16.0 + button_width;
    let copy = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.y = 7.0;
        let title = if kind == "asr" {
            "settings.channels.asrTitle"
        } else {
            "settings.channels.llmTitle"
        };
        ui.label(
            RichText::new(view.t(title))
                .font(design::semibold(17.0))
                .line_height(Some(23.0)),
        );
        ui.label(
            RichText::new(view.t("settings.channels.orderHint"))
                .size(12.0)
                .line_height(Some(19.8))
                .weak(),
        );
    };
    ui.add_space(8.0);
    let clicked = if inline {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            ui.vertical(|ui| {
                ui.set_width(width - button_width - 16.0);
                copy(ui);
            });
            add_button(ui, action, true, enabled, button_width)
        })
        .inner
    } else {
        ui.vertical(copy);
        add_button(ui, action, true, enabled, button_width)
    };
    ui.add_space(14.0);
    clicked
}

pub(super) fn empty(ui: &mut Ui, view: &View<'_>, kind: &str, enabled: bool) -> bool {
    let (surface, edge) = palette(ui);
    ui.add_space(12.0);
    Frame::new()
        .fill(surface)
        .stroke(Stroke::new(0.5, edge))
        .corner_radius(16)
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            let width = ui.available_width();
            ui.set_width(width);
            let action = view.t("emptyStates.firstUse.channelsAdd");
            let button_width = action_width(ui, action, false);
            let inline = width >= 38.0 + 24.0 + 160.0 + button_width;
            let title_width = width - 50.0 - if inline { 12.0 + button_width } else { 0.0 };
            let clicked = ui
                .horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    tile(ui, kind, surface);
                    ui.allocate_ui_with_layout(
                        vec2(title_width.max(1.0), 38.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.set_width(title_width.max(1.0));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(view.t("emptyStates.firstUse.channelsTitle"))
                                        .font(design::medium(13.0))
                                        .line_height(Some(18.85)),
                                )
                                .wrap(),
                            );
                        },
                    );
                    inline && add_button(ui, action, false, enabled, button_width)
                })
                .inner;
            if inline {
                clicked
            } else {
                ui.horizontal(|ui| {
                    ui.add_space((width - button_width).max(0.0));
                    add_button(ui, action, false, enabled, button_width)
                })
                .inner
            }
        })
        .inner
}

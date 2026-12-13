use crate::icons;
use egui::{
    vec2, Color32, Context, FontFamily, FontId, Frame, Rect, Response, Sense, Stroke, TextStyle,
    Ui, Vec2,
};

pub(crate) fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("openless-medium".into()))
}

pub(crate) fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("openless-semibold".into()))
}

pub(crate) fn sidebar(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(20, 20, 23)
    } else {
        Color32::from_rgb(240, 240, 241)
    }
}

pub(crate) fn primary_fill(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(59, 130, 246)
    } else {
        ui.visuals().text_color()
    }
}

pub(crate) fn secondary(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(212, 212, 216)
    } else {
        Color32::from_rgb(63, 63, 70)
    }
}

pub(crate) fn dim(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(125, 125, 134)
    } else {
        Color32::from_rgb(113, 113, 122)
    }
}

pub(crate) fn install_style(context: &Context, reduce_motion: bool) {
    context.all_styles_mut(|style| {
        let dark = style.visuals.dark_mode;
        let pair = |light, night| if dark { night } else { light };
        let rgb = Color32::from_rgb;
        let ink = pair(rgb(9, 9, 11), rgb(250, 250, 250));
        let border = pair(rgb(228, 228, 231), rgb(39, 39, 42));
        let field = pair(rgb(244, 244, 245), rgb(38, 38, 42));
        let active = pair(rgb(222, 222, 223), rgb(44, 44, 46));
        let blue = pair(rgb(37, 99, 235), rgb(116, 183, 255));
        style.animation_time = if reduce_motion { 0.0 } else { 0.12 };
        style.spacing.item_spacing = vec2(8.0, 8.0);
        style.spacing.interact_size.y = 30.0;
        style.spacing.button_padding = vec2(12.0, 6.0);
        style.text_styles.insert(TextStyle::Heading, semibold(25.0));
        style.text_styles.insert(TextStyle::Button, medium(14.0));
        style
            .text_styles
            .insert(TextStyle::Body, FontId::proportional(14.0));
        style
            .text_styles
            .insert(TextStyle::Small, FontId::proportional(12.0));
        let visuals = &mut style.visuals;
        visuals.panel_fill = pair(Color32::WHITE, rgb(29, 29, 32));
        visuals.window_fill = pair(rgb(248, 248, 250), rgb(35, 35, 38));
        visuals.faint_bg_color = pair(rgb(235, 235, 238), rgb(42, 42, 46));
        visuals.extreme_bg_color = field;
        visuals.text_edit_bg_color = Some(field);
        visuals.weak_text_color = Some(pair(rgb(82, 82, 91), rgb(161, 161, 170)));
        visuals.selection.bg_fill = pair(rgb(219, 234, 254), rgb(47, 67, 92));
        visuals.selection.stroke = Stroke::new(1.0, blue);
        visuals.window_stroke = Stroke::new(0.5, border);
        visuals.window_corner_radius = egui::CornerRadius::same(18);
        visuals.hyperlink_color = blue;
        visuals.warn_fg_color = pair(rgb(180, 83, 9), rgb(245, 158, 11));
        visuals.widgets.noninteractive.bg_stroke = visuals.window_stroke;
        visuals.widgets.noninteractive.fg_stroke.color = ink;
        for (widget, fill) in [
            (&mut visuals.widgets.inactive, active),
            (
                &mut visuals.widgets.hovered,
                pair(rgb(213, 213, 217), rgb(54, 54, 59)),
            ),
            (
                &mut visuals.widgets.active,
                pair(rgb(207, 207, 212), rgb(63, 63, 70)),
            ),
            (&mut visuals.widgets.open, active),
        ] {
            widget.bg_stroke = Stroke::NONE;
            widget.fg_stroke.color = ink;
            widget.weak_bg_fill = fill;
            widget.bg_fill = fill;
            widget.expansion = 0.0;
            widget.corner_radius = egui::CornerRadius::same(8);
        }
    });
}

pub(crate) fn title_bar(ui: &Ui) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let mut rect = ui.max_rect();
    rect.set_height(32.0);
    rect.min.x += 80.0;
    let area = ui.interact(
        rect,
        ui.scope_id().with("title-bar"),
        Sense::click_and_drag(),
    );
    if area.double_clicked() {
        let maximized = ui.input(|input| input.viewport().maximized.unwrap_or_default());
        ui.ctx()
            .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
    } else if area.drag_started() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
}

pub(crate) fn panel(ui: &Ui) -> Frame {
    Frame::new()
        .fill(ui.visuals().window_fill())
        .inner_margin(16)
        .corner_radius(23)
}

pub(crate) fn dialog(
    ui: &Ui,
    key: &'static str,
    title: &str,
    width: f32,
    content: impl FnOnce(&mut Ui) -> bool,
) -> bool {
    let result = egui::Modal::new(egui::Id::unique(key))
        .frame(panel(ui).inner_margin(22))
        .show(ui.ctx(), |ui| {
            ui.set_width(width.min(ui.ctx().content_rect().width() - 80.0).max(200.0));
            ui.label(egui::RichText::new(title).font(semibold(18.0)));
            ui.add_space(8.0);
            egui::ScrollArea::vertical()
                .max_height((ui.ctx().content_rect().height() - 142.0).max(120.0))
                .show(ui, content)
                .inner
        });
    result.inner || result.should_close()
}

pub(crate) fn round_button(ui: &mut Ui, name: &str, label: &str, primary: bool) -> Response {
    let (area, response) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let center = area.center();
    let radius = if response.is_pointer_button_down_on() {
        16.0
    } else {
        18.0
    };
    let color = if primary {
        ui.painter().circle_filled(center, radius, primary_fill(ui));
        Color32::WHITE
    } else {
        if response.hovered() || response.has_focus() {
            ui.painter()
                .circle_filled(center, radius, ui.visuals().faint_bg_color);
        }
        ui.painter().circle_stroke(
            center,
            radius,
            Stroke::new(0.8, ui.visuals().widgets.hovered.weak_bg_fill),
        );
        secondary(ui)
    };
    icons::paint(ui, name, center, 16.0, color);
    #[cfg(feature = "desktop-qa")]
    crate::qa::button(ui.ctx(), label, &response);
    response.on_hover_text(label)
}

pub(crate) fn toggle(ui: &mut Ui, label: &str, hint: Option<&str>, checked: &mut bool) -> bool {
    let available = ui.available_width();
    let width = (available - 60.0).max(20.0);
    let color = ui.visuals().text_color();
    let muted = ui.visuals().weak_text_color();
    let title = ui
        .painter()
        .layout(label.to_owned(), medium(13.0), color, width);
    let subtitle = hint.map(|text| {
        ui.painter()
            .layout(text.to_owned(), FontId::proportional(12.0), muted, width)
    });
    let height = title.size().y + subtitle.as_ref().map_or(0.0, |text| text.size().y + 5.0);
    let (rect, response) =
        ui.allocate_exact_size(vec2(available, (height + 16.0).max(40.0)), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *checked, label)
    });
    let origin = rect.left_center() - vec2(0.0, height / 2.0);
    let below = origin + vec2(0.0, title.size().y + 5.0);
    ui.painter().galley(origin, title, color);
    if let Some(subtitle) = subtitle {
        ui.painter().galley(below, subtitle, muted);
    }
    if response.clicked() {
        *checked = !*checked;
    }
    let progress = ui.ctx().animate_bool(response.id, *checked);
    let track = Rect::from_center_size(rect.right_center() - vec2(19.0, 0.0), vec2(38.0, 22.0));
    let off = if ui.visuals().dark_mode {
        Color32::from_rgb(67, 67, 73)
    } else {
        Color32::from_rgb(207, 207, 213)
    };
    let fill = off.lerp_to_gamma(ui.visuals().hyperlink_color, progress);
    ui.painter().rect_filled(track, 11, fill);
    if response.has_focus() && !response.hovered() {
        ui.painter().rect_stroke(
            track.expand(2.0),
            13,
            Stroke::new(1.0, ui.visuals().hyperlink_color),
            egui::StrokeKind::Outside,
        );
    }
    let knob = track.left_center() + vec2(11.0 + 16.0 * progress, 0.0);
    ui.painter().circle_filled(knob, 8.5, Color32::WHITE);
    response.clicked()
}

pub(crate) fn icon_button(
    ui: &mut Ui,
    name: &str,
    label: &str,
    size: f32,
    enabled: bool,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    if enabled {
        hover(ui, &response, false, 9);
    }
    let color = if enabled {
        ui.visuals().weak_text_color()
    } else {
        dim(ui)
    };
    icons::paint(ui, name, rect.center(), 15.0, color);
    response.on_hover_text(label)
}

pub(crate) fn segments(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    let edge = if ui.visuals().dark_mode {
        Color32::from_rgb(63, 63, 70)
    } else {
        Color32::from_rgb(212, 212, 216)
    };
    let track = Frame::new()
        .fill(ui.visuals().panel_fill)
        .corner_radius(24)
        .inner_margin(4)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            ui.spacing_mut().interact_size.y = 26.0;
            ui.spacing_mut().button_padding = vec2(8.0, 3.0);
            ui.horizontal_wrapped(|ui| {
                // Reserve the background before any labels so it can slide in either direction.
                let indicator = ui.painter().add(egui::Shape::Noop);
                contents(ui);
                let key = ui.unique_id().with("segment-target");
                let Some((id, rect)) = ui
                    .ctx()
                    .data_mut(|data| data.remove_temp::<Option<(egui::Id, Rect)>>(key).flatten())
                else {
                    return;
                };
                let rect = crate::motion::selection_rect(ui, id, rect);
                let fill = if ui.visuals().dark_mode {
                    ui.visuals().faint_bg_color
                } else {
                    ui.visuals().extreme_bg_color
                };
                ui.painter()
                    .set(indicator, egui::Shape::rect_filled(rect, 20, fill));
            });
        });
    ui.painter().rect_stroke(
        track.response.rect,
        24,
        Stroke::new(0.5, edge),
        egui::StrokeKind::Inside,
    );
}

pub(crate) fn segment(ui: &mut Ui, selected: bool, label: &str) -> Response {
    let mut text = egui::RichText::new(label).font(medium(12.0));
    if selected {
        text = text.color(ui.visuals().text_color());
    }
    let idle = if ui.visuals().dark_mode {
        dim(ui)
    } else {
        Color32::from_rgb(133, 133, 142)
    };
    ui.visuals_mut().widgets.inactive.fg_stroke.color = idle;
    let mut button = egui::Button::selectable(selected, text).corner_radius(20);
    if selected {
        button = button.fill(Color32::TRANSPARENT).stroke(Stroke::NONE);
    }
    let response = ui.add(button);
    if selected {
        let key = ui.unique_id().with("segment-target");
        ui.ctx()
            .data_mut(|data| data.insert_temp(key, Some((response.id, response.rect))));
    }
    response
}

pub(crate) fn segment_value<T: PartialEq>(ui: &mut Ui, current: &mut T, value: T, label: &str) {
    if segment(ui, *current == value, label).clicked() {
        *current = value;
    }
}

pub(crate) fn child(ui: &mut Ui, rect: Rect, salt: impl std::hash::Hash + std::fmt::Debug) -> Ui {
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(salt)
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(ui.clip_rect().intersect(rect));
    child
}

pub(crate) fn line(ui: &Ui, rect: Rect, text: &str, font: FontId, color: Color32) -> bool {
    if !ui.is_rect_visible(rect) || !rect.is_positive() {
        return false;
    }
    let mut layout = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    layout.wrap.max_rows = 1;
    layout.wrap.break_anywhere = true;
    layout.wrap.max_width = rect.width();
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(layout));
    let clipped = galley.elided;
    let origin = rect.left_center() - vec2(0.0, galley.size().y / 2.0);
    ui.painter_at(rect).galley(origin, galley, color);
    clipped
}

pub(crate) fn hover(ui: &Ui, response: &Response, selected: bool, radius: u8) {
    let bg = ui.visuals().widgets.inactive.weak_bg_fill;
    let hover = ui
        .ctx()
        .animate_bool(response.id.with("hover"), response.hovered());
    let fill = if selected || response.is_pointer_button_down_on() {
        bg
    } else {
        ui.visuals().faint_bg_color.gamma_multiply(hover)
    };
    if selected || hover > 0.0 {
        ui.painter().rect_filled(response.rect, radius, fill);
    }
    if response.has_focus() && !response.hovered() {
        ui.painter().rect_stroke(
            response.rect,
            radius,
            Stroke::new(1.5, ui.visuals().hyperlink_color),
            egui::StrokeKind::Inside,
        );
    }
}

pub(crate) fn search(
    ui: &mut Ui,
    value: &mut String,
    hint: &str,
    clear: &str,
    focus: bool,
) -> Response {
    let (id, rect) = ui.allocate_space(vec2(ui.available_width(), 36.0));
    let background = ui.painter().add(egui::Shape::Noop);
    let mut field = rect.shrink2(vec2(0.0, 3.0));
    field.min.x += 36.0;
    field.max.x -= if value.is_empty() { 10.0 } else { 32.0 };
    let edit = ui.place(
        field,
        egui::TextEdit::singleline(value)
            .id(id.with("input"))
            .frame(Frame::new())
            .align(egui::Align2::LEFT_CENTER)
            .min_size(field.size())
            .hint_text(hint.to_owned())
            .font(FontId::proportional(13.0))
            .desired_width(field.width()),
    );
    if focus {
        edit.request_focus();
    }
    let color = ui.visuals().weak_text_color();
    let stroke = if edit.has_focus() {
        Stroke::new(1.0, ui.visuals().hyperlink_color)
    } else {
        Stroke::NONE
    };
    ui.painter().set(
        background,
        egui::Shape::rect_filled(rect, 11, ui.visuals().extreme_bg_color),
    );
    ui.painter()
        .rect_stroke(rect, 11, stroke, egui::StrokeKind::Inside);
    let glass = rect.left_center() + vec2(20.0, 0.0);
    icons::paint(ui, "search", glass, 15.0, color);
    if ui
        .interact(
            Rect::from_center_size(glass, Vec2::splat(28.0)),
            id.with("focus"),
            Sense::click(),
        )
        .clicked()
    {
        edit.request_focus();
    }
    if !value.is_empty() {
        let center = rect.right_center() - vec2(16.0, 0.0);
        let button = ui.interact(
            Rect::from_center_size(center, Vec2::splat(26.0)),
            id.with("clear"),
            Sense::click(),
        );
        button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, clear));
        icons::paint(ui, "close", center, 14.0, color);
        if button.on_hover_text(clear).clicked() {
            value.clear();
            edit.request_focus();
        }
    }
    edit
}

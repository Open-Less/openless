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
        Color32::from_rgb(22, 25, 31)
    } else {
        Color32::from_rgb(245, 247, 250)
    }
}

pub(crate) fn selection_fill(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(39, 59, 87)
    } else {
        Color32::from_rgb(224, 235, 253)
    }
}

pub(crate) fn overflow_menu(ui: &Ui, button: &Response) -> egui::Popup<'static> {
    let frame = Frame::popup(ui.style())
        .fill(ui.visuals().panel_fill)
        .corner_radius(13)
        .inner_margin(6)
        .shadow(egui::epaint::Shadow {
            offset: [0, 5],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha(if ui.visuals().dark_mode { 82 } else { 32 }),
        });
    egui::Popup::menu(button)
        .align(egui::RectAlign::BOTTOM_END)
        .gap(6.0)
        .frame(frame)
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
        let ink = pair(rgb(24, 33, 48), rgb(250, 250, 250));
        let border = pair(rgb(215, 222, 232), rgb(56, 63, 74));
        let field = pair(rgb(241, 244, 248), rgb(38, 38, 42));
        let active = pair(rgb(233, 238, 245), rgb(44, 44, 46));
        let blue = pair(rgb(36, 92, 196), rgb(116, 183, 255));
        style.animation_time = if reduce_motion { 0.0 } else { 0.14 };
        // Auto-hiding thin floating scrollbars (`vibedesign.tips`: zero layout shift, no harsh white bar).
        let mut scroll = egui::style::ScrollStyle::floating();
        scroll.bar_width = 5.0;
        scroll.floating_width = 3.5;
        scroll.floating_allocated_width = 0.0;
        scroll.bar_inner_margin = 2.0;
        scroll.bar_outer_margin = 3.0;
        scroll.foreground_color = false;
        scroll.dormant_handle_opacity = 0.0;
        scroll.active_handle_opacity = 0.42;
        scroll.interact_handle_opacity = 0.72;
        scroll.dormant_background_opacity = 0.0;
        scroll.active_background_opacity = 0.0;
        scroll.interact_background_opacity = 0.0;
        style.spacing.scroll = scroll;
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
        visuals.panel_fill = pair(Color32::WHITE, rgb(28, 31, 38));
        visuals.window_fill = pair(rgb(247, 249, 252), rgb(35, 39, 47));
        visuals.faint_bg_color = pair(rgb(229, 235, 244), rgb(42, 42, 46));
        visuals.extreme_bg_color = field;
        visuals.text_edit_bg_color = Some(field);
        visuals.weak_text_color = Some(pair(rgb(92, 105, 125), rgb(161, 161, 170)));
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
                pair(rgb(220, 229, 242), rgb(54, 54, 59)),
            ),
            (
                &mut visuals.widgets.active,
                pair(rgb(207, 220, 238), rgb(63, 63, 70)),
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
        .corner_radius(16)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BadgeTone {
    Neutral,
    Blue,
    Success,
    Danger,
}

pub(crate) fn pill_badge(ui: &mut Ui, text: &str, tone: BadgeTone) {
    let dark = ui.visuals().dark_mode;
    let (fill, stroke, fg) = match tone {
        BadgeTone::Blue => {
            let fg = ui.visuals().hyperlink_color;
            (fg.gamma_multiply(0.15), fg.gamma_multiply(0.35), fg)
        }
        BadgeTone::Success => {
            let fg = if dark {
                Color32::from_rgb(74, 222, 128)
            } else {
                Color32::from_rgb(22, 163, 74)
            };
            (fg.gamma_multiply(0.14), fg.gamma_multiply(0.32), fg)
        }
        BadgeTone::Danger => {
            let fg = if dark {
                Color32::from_rgb(248, 113, 113)
            } else {
                Color32::from_rgb(220, 38, 38)
            };
            (fg.gamma_multiply(0.14), fg.gamma_multiply(0.32), fg)
        }
        BadgeTone::Neutral => (
            ui.visuals().faint_bg_color,
            ui.visuals().window_stroke.color,
            ui.visuals().weak_text_color(),
        ),
    };
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(0.6, stroke))
        .corner_radius(99)
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).font(medium(11.5)).color(fg));
        });
}

pub(crate) fn icon_tile(ui: &mut Ui, name: &str, tinted: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
    let dark = ui.visuals().dark_mode;
    let accent = ui.visuals().hyperlink_color;
    let (fill, border, fg) = if tinted {
        (
            if dark {
                Color32::from_rgb(35, 45, 62)
            } else {
                Color32::from_rgb(239, 244, 255)
            },
            accent.gamma_multiply(0.32),
            accent,
        )
    } else {
        (
            if dark {
                Color32::from_rgb(42, 42, 46)
            } else {
                Color32::from_rgb(241, 244, 248)
            },
            ui.visuals().window_stroke.color,
            secondary(ui),
        )
    };
    ui.painter().rect_filled(rect, 11, fill);
    ui.painter()
        .rect_stroke(rect, 11, Stroke::new(0.6, border), egui::StrokeKind::Inside);
    icons::paint(ui, name, rect.center(), 17.0, fg);
}

pub(crate) fn dialog(
    ui: &Ui,
    key: &'static str,
    title: &str,
    width: f32,
    content: impl FnOnce(&mut Ui) -> bool,
) -> bool {
    let id = egui::Id::unique(key);
    let mut close_clicked = false;
    let dark = ui.visuals().dark_mode;
    let card_fill = if dark {
        Color32::from_rgb(30, 31, 35)
    } else {
        Color32::WHITE
    };
    let card_stroke = Stroke::new(
        1.0,
        if dark {
            Color32::from_rgb(52, 53, 58)
        } else {
            Color32::from_rgb(215, 222, 232)
        },
    );
    let result = egui::Modal::new(id)
        .backdrop_color(Color32::from_rgba_unmultiplied(0, 0, 0, 144))
        .frame(
            Frame::new()
                .fill(card_fill)
                .stroke(card_stroke)
                .corner_radius(22)
                .inner_margin(24),
        )
        .show(ui.ctx(), |ui| {
            let mut inner_close = false;
            crate::motion::paint_modal_enter(ui, id, |ui| {
                ui.set_width(width.min(ui.ctx().content_rect().width() - 64.0).max(220.0));
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(title).font(semibold(17.5)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon_button(ui, "close", "Close", 28.0, true).clicked() {
                            close_clicked = true;
                        }
                    });
                });
                ui.add_space(6.0);
                let divider_slot = ui.painter().add(egui::Shape::Noop);
                let divider_y = ui.next_widget_position().y;
                let divider_x = ui.available_rect_before_wrap().x_range();
                ui.add_space(6.0);
                let scroll_out = egui::ScrollArea::vertical()
                    .id_salt((key, "scroll"))
                    .max_height((ui.ctx().content_rect().height() - 160.0).max(120.0))
                    .show(ui, content);
                inner_close = scroll_out.inner;
                scroll_header_divider_at(
                    ui,
                    divider_slot,
                    divider_x,
                    divider_y,
                    scroll_out.state.clamped_offset().y,
                );
                scroll_fade_masks(ui, &scroll_out, card_fill, 20.0);
            });
            inner_close
        });
    result.inner || close_clicked || result.should_close()
}

/// Paints a tactile 1px physical-sink surface overlay (`vibedesign.tips` No. 001):
/// subtle top highlight hairline at rest, soft bottom contact shadow, and crisp 1px press depression.
pub(crate) fn paint_tactile_chrome(
    ui: &Ui,
    rect: Rect,
    radius: f32,
    fill: Color32,
    border: Color32,
    press: f32,
    hover: f32,
    is_primary: bool,
) -> Rect {
    let sink = press; // 0..1px downward press sink
    let painted = rect.translate(vec2(0.0, sink));
    let dark = ui.visuals().dark_mode;

    // 1. Contact shadow beneath the key (collapses tightly on press, lifts subtly on hover).
    let shadow_alpha = ((1.0 - press * 0.78) * (if is_primary { 46.0 } else { 26.0 })
        + hover * (1.0 - press) * 10.0) as u8;
    if shadow_alpha > 0 {
        let shadow_offset = (1.5 + hover * 0.5) * (1.0 - press * 0.7);
        ui.painter().rect_filled(
            painted.translate(vec2(0.0, shadow_offset)),
            radius,
            Color32::from_rgba_unmultiplied(0, 0, 0, shadow_alpha),
        );
    }

    // 2. Main button face (brightens subtly on hover, deepens slightly on press).
    let face = if press > 0.01 {
        fill.lerp_to_gamma(Color32::BLACK, press * 0.10)
    } else if hover > 0.01 {
        fill.lerp_to_gamma(Color32::WHITE, hover * if is_primary { 0.08 } else { 0.05 })
    } else {
        fill
    };
    ui.painter().rect_filled(painted, radius, face);

    // 3. Top inner highlight hairline (flips to subtle recess on press).
    let top_inset = (radius * 0.45).clamp(4.0, painted.width() * 0.35);
    if painted.width() > top_inset * 2.0 + 4.0 {
        let (line_y, line_color) = if press > 0.45 {
            (
                painted.top() + 1.0,
                Color32::from_rgba_unmultiplied(0, 0, 0, (42.0 * press) as u8),
            )
        } else {
            let hi_alpha = if is_primary {
                if dark {
                    54
                } else {
                    42
                }
            } else if dark {
                26
            } else {
                130
            };
            (
                painted.top() + 1.0,
                Color32::from_rgba_unmultiplied(
                    255,
                    255,
                    255,
                    ((1.0 - press) * hi_alpha as f32) as u8,
                ),
            )
        };
        ui.painter().line_segment(
            [
                egui::pos2(painted.left() + top_inset, line_y),
                egui::pos2(painted.right() - top_inset, line_y),
            ],
            Stroke::new(1.0, line_color),
        );
    }

    // 4. Crisp 1px outer key edge.
    ui.painter().rect_stroke(
        painted,
        radius,
        Stroke::new(0.85, border),
        egui::StrokeKind::Inside,
    );
    painted
}

/// Paints dynamic top/bottom scroll-edge gradient fade masks (`vibedesign.tips` No. 008 & 029).
/// Masks ONLY appear on edges where additional scrollable content exists and fade smoothly to 0
/// over the first/last 24px of scroll — zero hard clipping cutoffs, zero layout shift.
pub(crate) fn scroll_fade_masks<R>(
    ui: &Ui,
    output: &egui::scroll_area::ScrollAreaOutput<R>,
    bg: Color32,
    fade_height: f32,
) {
    scroll_fade_masks_rounded(ui, output, bg, fade_height, 0.0);
}

/// Like `scroll_fade_masks`, but horizontally insets the bottom gradient bands along a circular
/// corner arc of radius `bottom_radius` so masks inside rounded cards never overhang the corner.
pub(crate) fn scroll_fade_masks_rounded<R>(
    ui: &Ui,
    output: &egui::scroll_area::ScrollAreaOutput<R>,
    bg: Color32,
    fade_height: f32,
    bottom_radius: f32,
) {
    let viewport = output.inner_rect;
    let content_h = output.content_size.y;
    let view_h = viewport.height();
    if content_h <= view_h + 2.0 || view_h <= fade_height * 1.5 {
        return;
    }
    let offset_y = output.state.clamped_offset().y.max(0.0);
    let remaining_bottom = (content_h - view_h - offset_y).max(0.0);
    let top_strength = (offset_y / 24.0).clamp(0.0, 1.0);
    let bottom_strength = (remaining_bottom / 24.0).clamp(0.0, 1.0);
    if top_strength <= 0.01 && bottom_strength <= 0.01 {
        return;
    }

    let painter = ui.painter_at(viewport);
    const BANDS: usize = 8;
    let band_h = fade_height / BANDS as f32;
    let [r, g, b, _] = bg.to_srgba_unmultiplied();

    if top_strength > 0.01 {
        for i in 0..BANDS {
            let t = 1.0 - (i as f32 + 0.5) / BANDS as f32;
            let alpha = (t * t * top_strength * 245.0) as u8;
            if alpha == 0 {
                continue;
            }
            let y0 = viewport.top() + i as f32 * band_h;
            let band = Rect::from_min_max(
                egui::pos2(viewport.left(), y0),
                egui::pos2(viewport.right(), (y0 + band_h + 0.6).min(viewport.bottom())),
            );
            painter.rect_filled(band, 0.0, Color32::from_rgba_unmultiplied(r, g, b, alpha));
        }
    }
    if bottom_strength > 0.01 {
        for i in 0..BANDS {
            let t = (i as f32 + 0.5) / BANDS as f32;
            let alpha = (t * t * bottom_strength * 245.0) as u8;
            if alpha == 0 {
                continue;
            }
            let y0 = (viewport.bottom() - fade_height + i as f32 * band_h).max(viewport.top());
            let y1 = (y0 + band_h + 0.6).min(viewport.bottom());
            let x_inset = if bottom_radius > 0.0 {
                let dist_from_bottom = (viewport.bottom() - y1).max(0.0);
                if dist_from_bottom < bottom_radius {
                    let dy = bottom_radius - dist_from_bottom;
                    (bottom_radius - (bottom_radius * bottom_radius - dy * dy).max(0.0).sqrt())
                        .min(viewport.width() * 0.4)
                } else {
                    0.0
                }
            } else {
                0.0
            };
            let band = Rect::from_min_max(
                egui::pos2(viewport.left() + x_inset, y0),
                egui::pos2(viewport.right() - x_inset, y1),
            );
            painter.rect_filled(band, 0.0, Color32::from_rgba_unmultiplied(r, g, b, alpha));
        }
    }
}

/// Paints a 1px scrolled-state sticky-header hairline whose opacity smoothly eases in
/// as scroll offset increases past 0..16px (`vibedesign.tips` No. 026).
pub(crate) fn scroll_header_divider_at(
    ui: &Ui,
    slot: egui::layers::ShapeIdx,
    x_range: egui::Rangef,
    y: f32,
    scroll_offset_y: f32,
) {
    let alpha = (scroll_offset_y / 16.0).clamp(0.0, 1.0);
    if alpha <= 0.01 {
        return;
    }
    let color = ui.visuals().window_stroke.color.gamma_multiply(alpha);
    ui.painter().set(
        slot,
        egui::Shape::hline(x_range, y, Stroke::new(1.0, color)),
    );
}

/// Paints a smooth animated skeleton placeholder (`vibedesign.tips` No. 017 & 028).
/// Static subtle surface when `reduce_motion` is enabled.
pub(crate) fn skeleton_rect(ui: &Ui, rect: Rect, radius: f32) {
    let dark = ui.visuals().dark_mode;
    let base = if dark {
        Color32::from_rgb(38, 39, 44)
    } else {
        Color32::from_rgb(235, 236, 240)
    };
    let highlight = if dark {
        Color32::from_rgb(54, 55, 62)
    } else {
        Color32::from_rgb(248, 249, 252)
    };
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, radius, base);

    if ui.style().animation_time == 0.0 || !ui.is_rect_visible(rect) {
        return;
    }
    ui.ctx().request_repaint();
    let period = 1.5;
    let phase = ((ui.ctx().time() % period) / period) as f32;
    let band_w = (rect.width() * 0.42).clamp(64.0, 220.0);
    let band_center = rect.left() - band_w + phase * (rect.width() + band_w * 2.0);
    const STRIPS: usize = 10;
    let strip_w = band_w / STRIPS as f32;
    for i in 0..STRIPS {
        let u = (i as f32 + 0.5) / STRIPS as f32; // 0..1 across band
        let bell = (u * std::f32::consts::PI).sin();
        let x0 = band_center - band_w * 0.5 + i as f32 * strip_w;
        let x1 = x0 + strip_w + 0.6;
        if x1 < rect.left() || x0 > rect.right() {
            continue;
        }
        let clipped = Rect::from_min_max(
            egui::pos2(x0.max(rect.left()), rect.top()),
            egui::pos2(x1.min(rect.right()), rect.bottom()),
        );
        let color = base.lerp_to_gamma(highlight, bell * bell * 0.85);
        painter.rect_filled(clipped, 0.0, color);
    }
}

/// Height-matched skeleton rows (`vibedesign.tips` No. 017 & 028) to prevent layout shift on load.
pub(crate) fn skeleton_rows(ui: &mut Ui, count: usize, row_height: f32, radius: f32) {
    let width = ui.available_width();
    for idx in 0..count {
        let (_, area) = ui.allocate_space(vec2(width, row_height));
        let card = area.shrink2(vec2(0.0, 3.0));
        skeleton_rect(ui, card, radius);
        // Subtle inner text skeleton bars for realistic structural preview
        let bar_y = card.top() + (card.height() * 0.28).max(12.0);
        let title_w = (card.width() * [0.46, 0.58, 0.38, 0.52][idx % 4]).max(60.0);
        let sub_w = (card.width() * [0.68, 0.52, 0.74, 0.60][idx % 4]).max(80.0);
        let inner = if ui.visuals().dark_mode {
            Color32::from_rgba_unmultiplied(255, 255, 255, 14)
        } else {
            Color32::from_rgba_unmultiplied(0, 0, 0, 12)
        };
        ui.painter().rect_filled(
            Rect::from_min_size(egui::pos2(card.left() + 16.0, bar_y), vec2(title_w, 11.0)),
            5.5,
            inner,
        );
        if card.height() >= 54.0 {
            ui.painter().rect_filled(
                Rect::from_min_size(
                    egui::pos2(card.left() + 16.0, bar_y + 19.0),
                    vec2(sub_w, 9.0),
                ),
                4.5,
                inner.gamma_multiply(0.75),
            );
        }
    }
}

/// Intent-aware tooltip on a hover group (`vibedesign.tips` No. 025 & 029):
/// waits 360ms on initial group hover, then switches in 0ms between siblings; resets after 400ms cooldown.
pub(crate) fn group_tooltip(ui: &Ui, group: &'static str, response: &Response, text: &str) {
    let group_id = egui::Id::unique(("hover-group", group));
    let show =
        crate::motion::hover_group_ready(ui, group_id, response.id, response.hovered(), 0.36);
    if show && !text.is_empty() {
        let pos = response.rect.center_top() - vec2(0.0, 6.0);
        let layer = egui::LayerId::new(egui::Order::Tooltip, group_id.with("tip"));
        let painter = ui.ctx().layer_painter(layer);
        let dark = ui.visuals().dark_mode;
        let bg = if dark {
            Color32::from_rgb(38, 39, 44)
        } else {
            Color32::from_rgb(24, 24, 28)
        };
        let fg = Color32::from_rgb(250, 250, 252);
        let galley = painter.layout_no_wrap(text.to_owned(), medium(11.5), fg);
        let pad = vec2(9.0, 5.0);
        let size = galley.size() + pad * 2.0;
        let vp = ui.ctx().content_rect().shrink(12.0);
        let x = (pos.x - size.x / 2.0).clamp(vp.left(), (vp.right() - size.x).max(vp.left()));
        let mut y = pos.y - size.y;
        if y < vp.top() {
            y = response.rect.bottom() + 6.0;
        }
        let rect = Rect::from_min_size(egui::pos2(x, y), size);
        painter.rect_filled(
            rect.translate(vec2(0.0, 2.0)),
            7.0,
            Color32::from_rgba_unmultiplied(0, 0, 0, 52),
        );
        painter.rect_filled(rect, 7.0, bg);
        painter.rect_stroke(
            rect,
            7.0,
            Stroke::new(0.7, Color32::from_rgba_unmultiplied(255, 255, 255, 24)),
            egui::StrokeKind::Inside,
        );
        painter.galley(rect.min + pad, galley, fg);
    }
}

/// Tactile secondary key button (`vibedesign.tips` No. 001): crisp neutral layered key with 1px physical press sink.
pub(crate) fn secondary_button(
    ui: &mut Ui,
    icon_name: Option<&str>,
    label: &str,
    enabled: bool,
) -> Response {
    let dark = ui.visuals().dark_mode;
    let fg = if enabled { secondary(ui) } else { dim(ui) };
    let font = medium(12.5);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, fg);
    let icon_space = if icon_name.is_some() { 18.0 } else { 0.0 };
    let width = (galley.size().x + icon_space + 22.0).ceil();
    let height = 30.0;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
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
    let fill = if dark {
        Color32::from_rgb(44, 45, 50)
    } else {
        Color32::from_rgb(247, 247, 249)
    };
    let border = if dark {
        Color32::from_rgb(63, 64, 72)
    } else {
        Color32::from_rgb(212, 212, 218)
    };
    let painted = paint_tactile_chrome(ui, rect, 10.0, fill, border, press, hover_t, false);
    let total_w = galley.size().x + icon_space;
    let mut x = painted.center().x - total_w * 0.5;
    if let Some(name) = icon_name {
        icons::paint(ui, name, egui::pos2(x + 6.5, painted.center().y), 13.0, fg);
        x += icon_space;
    }
    ui.painter().galley(
        egui::pos2(x, painted.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    #[cfg(feature = "desktop-qa")]
    crate::qa::button(ui.ctx(), label, &response);
    response
}

/// Zero-layout-shift inline spinner (`vibedesign.tips` No. 017 & 028):
/// renders a crisp rotating arc centered inside `rect` without changing button geometry.
pub(crate) fn paint_inline_spinner(ui: &Ui, center: egui::Pos2, radius: f32, color: Color32) {
    let painter = ui.painter();
    let track = color.gamma_multiply(0.22);
    painter.circle_stroke(center, radius, Stroke::new(1.6, track));
    let angle = if ui.style().animation_time == 0.0 {
        0.0
    } else {
        ui.ctx().request_repaint();
        (ui.ctx().time() * std::f64::consts::TAU * 1.25) as f32
    };
    const SEGMENTS: usize = 12;
    let arc_len = std::f32::consts::TAU * 0.30;
    let mut pts = Vec::with_capacity(SEGMENTS + 1);
    for i in 0..=SEGMENTS {
        let a = angle + arc_len * (i as f32 / SEGMENTS as f32);
        pts.push(center + vec2(a.cos() * radius, a.sin() * radius));
    }
    painter.add(egui::Shape::line(pts, Stroke::new(1.8, color)));
}

pub(crate) fn round_button(ui: &mut Ui, name: &str, label: &str, primary: bool) -> Response {
    let (area, response) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let press = crate::motion::spring_bool(
        ui,
        response.id.with("press"),
        response.is_pointer_button_down_on(),
        0.14,
        crate::motion::ease_out,
    );
    let hover_t = crate::motion::spring_bool(
        ui,
        response.id.with("hover"),
        response.hovered() || response.has_focus(),
        0.14,
        crate::motion::ease_out,
    );
    let radius = 18.0 - 0.8 * press;
    let center = area.center() + vec2(0.0, press);
    let color = if primary {
        let shadow_alpha = ((1.0 - press * 0.75) * 44.0 + hover_t * 10.0) as u8;
        ui.painter().circle_filled(
            center + vec2(0.0, 1.5 * (1.0 - press * 0.6)),
            radius,
            Color32::from_rgba_unmultiplied(0, 0, 0, shadow_alpha),
        );
        let base = primary_fill(ui);
        let face = if press > 0.01 {
            base.lerp_to_gamma(Color32::BLACK, press * 0.10)
        } else {
            base.lerp_to_gamma(Color32::WHITE, hover_t * 0.08)
        };
        ui.painter().circle_filled(center, radius, face);
        ui.painter().circle_stroke(
            center,
            radius,
            Stroke::new(0.8, base.lerp_to_gamma(Color32::BLACK, 0.22)),
        );
        Color32::WHITE
    } else {
        if hover_t > 0.0 {
            ui.painter().circle_filled(
                center,
                radius,
                ui.visuals().faint_bg_color.gamma_multiply(hover_t),
            );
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
    let progress = crate::motion::spring_bool(
        ui,
        response.id,
        *checked,
        0.22,
        crate::motion::ease_spring_soft,
    );
    let press = crate::motion::spring_bool(
        ui,
        response.id.with("press"),
        response.is_pointer_button_down_on(),
        0.12,
        crate::motion::ease_out,
    );
    let track = Rect::from_center_size(rect.right_center() - vec2(19.0, 0.0), vec2(38.0, 22.0));
    let off = if ui.visuals().dark_mode {
        Color32::from_rgb(67, 67, 73)
    } else {
        Color32::from_rgb(207, 207, 213)
    };
    let fill = off.lerp_to_gamma(ui.visuals().hyperlink_color, progress.clamp(0.0, 1.0));
    ui.painter().rect_filled(track, 11, fill);
    if response.has_focus() && !response.hovered() {
        ui.painter().rect_stroke(
            track.expand(2.0),
            13,
            Stroke::new(1.0, ui.visuals().hyperlink_color),
            egui::StrokeKind::Outside,
        );
    }
    let stretch = 3.0 * press;
    let knob_w = 17.0 + stretch;
    let travel = (16.0 - stretch).max(0.0);
    let knob_x = track.min.x + 2.5 + travel * progress.clamp(0.0, 1.0);
    let knob_rect = Rect::from_min_size(
        egui::pos2(knob_x, track.center().y - 8.5),
        vec2(knob_w, 17.0),
    );
    ui.painter().rect_filled(
        knob_rect.translate(vec2(0.0, 1.0)),
        8.5,
        Color32::from_rgba_unmultiplied(0, 0, 0, 38),
    );
    ui.painter().rect_filled(knob_rect, 8.5, Color32::WHITE);
    response.clicked()
}

/// Standalone spring-animated switch (used inside 2-column forms and channel rows).
pub(crate) fn inline_switch(ui: &mut Ui, label: &str, checked: &mut bool, compact: bool) -> bool {
    let (track_w, track_h, knob_d) = if compact {
        (32.0, 18.0, 14.0)
    } else {
        (38.0, 22.0, 17.0)
    };
    let (rect, response) = ui.allocate_exact_size(vec2(track_w, track_h), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *checked, label)
    });
    if response.clicked() {
        *checked = !*checked;
    }
    let progress = crate::motion::spring_bool(
        ui,
        response.id,
        *checked,
        0.22,
        crate::motion::ease_spring_soft,
    );
    let press = crate::motion::spring_bool(
        ui,
        response.id.with("press"),
        response.is_pointer_button_down_on(),
        0.12,
        crate::motion::ease_out,
    );
    let off = if ui.visuals().dark_mode {
        Color32::from_rgb(67, 67, 73)
    } else {
        Color32::from_rgb(207, 207, 213)
    };
    let fill = off.lerp_to_gamma(ui.visuals().hyperlink_color, progress.clamp(0.0, 1.0));
    let radius = track_h / 2.0;
    ui.painter().rect_filled(rect, radius, fill);
    let pad = (track_h - knob_d) / 2.0;
    let stretch = if compact { 2.0 } else { 3.0 } * press;
    let knob_w = knob_d + stretch;
    let travel = (track_w - 2.0 * pad - knob_w).max(0.0);
    let knob_x = rect.min.x + pad + travel * progress.clamp(0.0, 1.0);
    let knob_rect = Rect::from_min_size(
        egui::pos2(knob_x, rect.center().y - knob_d / 2.0),
        vec2(knob_w, knob_d),
    );
    ui.painter().rect_filled(
        knob_rect.translate(vec2(0.0, 1.0)),
        knob_d / 2.0,
        Color32::from_rgba_unmultiplied(0, 0, 0, 38),
    );
    ui.painter()
        .rect_filled(knob_rect, knob_d / 2.0, Color32::WHITE);
    response.clicked()
}

pub(crate) fn primary_pill_button(ui: &mut Ui, label: &str, enabled: bool) -> Response {
    let font = semibold(13.5);
    let fg = if enabled {
        Color32::WHITE
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 160)
    };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, fg);
    let width = (galley.size().x + 36.0).max(68.0).ceil();
    let height = 36.0;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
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
        primary_fill(ui)
    } else {
        primary_fill(ui).gamma_multiply(0.55)
    };
    let border = base.lerp_to_gamma(Color32::BLACK, 0.24);
    let painted = paint_tactile_chrome(ui, rect, 18.0, base, border, press, hover_t, true);
    ui.painter()
        .galley(painted.center() - galley.size() * 0.5, galley, fg);
    #[cfg(feature = "desktop-qa")]
    crate::qa::button(ui.ctx(), label, &response);
    response
}

pub(crate) fn danger_outline_button(
    ui: &mut Ui,
    icon_name: Option<&str>,
    label: &str,
    enabled: bool,
) -> Response {
    let dark = ui.visuals().dark_mode;
    let fg = if dark {
        Color32::from_rgb(248, 113, 113)
    } else {
        Color32::from_rgb(220, 38, 38)
    };
    let fg = if enabled { fg } else { fg.gamma_multiply(0.5) };
    let border = fg.gamma_multiply(if dark { 0.44 } else { 0.36 });
    let fill = fg.gamma_multiply(0.09);
    let font = medium(13.0);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, fg);
    let icon_space = if icon_name.is_some() { 20.0 } else { 0.0 };
    let width = (galley.size().x + icon_space + 28.0).ceil();
    let height = 34.0;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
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
    let painted = rect.translate(vec2(0.0, press));
    let bg = fill.lerp_to_gamma(fg.gamma_multiply(0.18), hover_t);
    ui.painter().rect_filled(painted, 17.0, bg);
    ui.painter().rect_stroke(
        painted,
        17.0,
        Stroke::new(0.85, border),
        egui::StrokeKind::Inside,
    );

    let total_w = galley.size().x + icon_space;
    let mut x = painted.center().x - total_w * 0.5;
    if let Some(name) = icon_name {
        icons::paint(ui, name, egui::pos2(x + 7.0, painted.center().y), 14.0, fg);
        x += icon_space;
    }
    ui.painter().galley(
        egui::pos2(x, painted.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    #[cfg(feature = "desktop-qa")]
    crate::qa::button(ui.ctx(), label, &response);
    response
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
    segment_with_icon(ui, selected, None, label)
}

pub(crate) fn segment_with_icon(
    ui: &mut Ui,
    selected: bool,
    icon_name: Option<&str>,
    label: &str,
) -> Response {
    let idle = if ui.visuals().dark_mode {
        dim(ui)
    } else {
        Color32::from_rgb(133, 133, 142)
    };
    let fg = if selected {
        ui.visuals().text_color()
    } else {
        idle
    };
    let text = egui::RichText::new(label).font(medium(12.0)).color(fg);
    ui.visuals_mut().widgets.inactive.fg_stroke.color = idle;
    let mut button = if let Some(name) = icon_name {
        let icon = egui::Atom::paint(Vec2::splat(13.0), move |ui, args| {
            icons::paint(ui, name, args.rect.center(), 13.0, fg);
        });
        egui::Button::selectable(selected, (icon, text))
            .gap(5.0)
            .corner_radius(20)
    } else {
        egui::Button::selectable(selected, text).corner_radius(20)
    };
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
    let hover = crate::motion::spring_bool(
        ui,
        response.id.with("hover"),
        response.hovered(),
        crate::motion::DURATION_HOVER,
        crate::motion::ease_out,
    );
    let fill = if selected {
        selection_fill(ui)
    } else if response.is_pointer_button_down_on() {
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

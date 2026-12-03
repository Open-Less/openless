use eframe::egui;

use openless_linux_egui::{fmt_l10n, tr_l10n};

use super::icons::{self, IconName};
use super::theme;
use super::view_model::{FrontendAction, FrontendViewModel, Page};

pub const SIDEBAR_WIDTH: f32 = 188.0;
pub const TITLEBAR_HEIGHT: f32 = 36.0;
pub const PAGE_TOP_PADDING: f32 = 56.0;
pub const PAGE_BOTTOM_PADDING: f32 = 24.0;
const WINDOW_MARGIN: f32 = 6.0;
const WINDOW_RADIUS: u8 = 14;

pub fn window_fills_the_screen(ctx: &egui::Context) -> bool {
    let surface = ctx.content_rect();
    ctx.input(|input| {
        let viewport = input.viewport();
        if viewport.maximized.unwrap_or(false) || viewport.fullscreen.unwrap_or(false) {
            return true;
        }
        viewport.monitor_size.is_some_and(|monitor| {
            let size = viewport.inner_rect.unwrap_or(surface).size();
            size.x >= monitor.x - 1.0 && size.y >= monitor.y - 1.0
        })
    })
}

pub fn window_margin(ctx: &egui::Context) -> f32 {
    if window_fills_the_screen(ctx) {
        0.0
    } else {
        WINDOW_MARGIN
    }
}

pub fn window_corner_radius(ctx: &egui::Context) -> egui::CornerRadius {
    if window_fills_the_screen(ctx) {
        egui::CornerRadius::ZERO
    } else {
        egui::CornerRadius::same(WINDOW_RADIUS)
    }
}

pub fn body_corner_radius(ctx: &egui::Context) -> egui::CornerRadius {
    if window_fills_the_screen(ctx) {
        egui::CornerRadius::ZERO
    } else {
        egui::CornerRadius {
            nw: 0,
            ne: 0,
            sw: WINDOW_RADIUS,
            se: WINDOW_RADIUS,
        }
    }
}

/// Paint the live blurred backdrop and tint beneath an in-window modal.
pub fn paint_blurred_overlay(
    ctx: &egui::Context,
    ui: &egui::Ui,
    rect: egui::Rect,
    corners: egui::CornerRadius,
) {
    if let Some(texture) = crate::ui::backdrop::published(ctx) {
        ui.painter().add(egui::Shape::Rect(
            egui::epaint::RectShape::filled(rect, corners, egui::Color32::WHITE)
                .with_texture(texture, crate::ui::backdrop::uv_for(ctx, rect)),
        ));
    }
    ui.painter().rect_filled(rect, corners, theme::OVERLAY);
}

pub fn content_overlay_corner_radius(ctx: &egui::Context) -> egui::CornerRadius {
    let outer = body_corner_radius(ctx);
    egui::CornerRadius {
        nw: 0,
        ne: 0,
        sw: 0,
        se: outer.se,
    }
}

pub fn window_rect(ctx: &egui::Context) -> egui::Rect {
    ctx.content_rect().shrink(window_margin(ctx))
}

pub fn body_rect(ctx: &egui::Context) -> egui::Rect {
    let window = window_rect(ctx);
    egui::Rect::from_min_max(window.min + egui::vec2(0.0, TITLEBAR_HEIGHT), window.max)
}

pub fn load_app_icon(ctx: &egui::Context) -> egui::TextureHandle {
    let id = egui::Id::unique("openless-frontend-app-icon");
    if let Some(texture) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id)) {
        return texture;
    }
    let image = image::load_from_memory(include_bytes!("../../../../../app/public/AppIcon.png"))
        .expect("OpenLess AppIcon.png must be valid")
        .into_rgba8();
    let color = egui::ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    );
    let texture = ctx.load_texture("openless-app-icon", color, egui::TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
    texture
}

pub fn style_pack_icon_texture(
    ctx: &egui::Context,
    pack_id: &str,
    data_url: &str,
) -> Option<egui::TextureHandle> {
    use base64::Engine as _;
    let key = egui::Id::unique(("openless-style-icon", pack_id));
    if let Some((cached_url, texture)) =
        ctx.data(|data| data.get_temp::<(String, egui::TextureHandle)>(key))
    {
        if cached_url == data_url {
            return Some(texture);
        }
    }
    let encoded = data_url.split_once(";base64,").map(|(_, value)| value)?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    let image = image::load_from_memory(&bytes).ok()?.into_rgba8();
    let color = egui::ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    );
    let texture = ctx.load_texture(
        format!("openless-style-icon-{pack_id}"),
        color,
        egui::TextureOptions::LINEAR,
    );
    ctx.data_mut(|data| {
        data.insert_temp(key, (data_url.to_string(), texture.clone()));
    });
    Some(texture)
}

pub fn paint_app_icon(ui: &egui::Ui, rect: egui::Rect, texture: &egui::TextureHandle) {
    ui.painter().image(
        texture.id(),
        rect,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
}

pub fn paint_window_background(ctx: &egui::Context) {
    let window = window_rect(ctx);
    let body = body_rect(ctx);
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("openless-window-background"),
    ));
    painter.rect_filled(window, window_corner_radius(ctx), theme::SURFACE);
    let titlebar = egui::Rect::from_min_max(
        window.min,
        egui::pos2(window.max.x, window.min.y + TITLEBAR_HEIGHT),
    );
    let radius = window_corner_radius(ctx);
    painter.rect_filled(
        titlebar,
        egui::CornerRadius {
            nw: radius.nw,
            ne: radius.ne,
            sw: 0,
            se: 0,
        },
        theme::TITLEBAR,
    );
    painter.rect_filled(body, body_corner_radius(ctx), theme::SURFACE);
    painter.line_segment(
        [
            egui::pos2(titlebar.left(), titlebar.bottom()),
            egui::pos2(titlebar.right(), titlebar.bottom()),
        ],
        egui::Stroke::new(1.0, theme::LINE),
    );
    painter.rect_stroke(
        window,
        window_corner_radius(ctx),
        egui::Stroke::new(1.0, theme::LINE),
        egui::StrokeKind::Inside,
    );
}

pub fn titlebar(ctx: &egui::Context, actions: &mut Vec<FrontendAction>) {
    let window = window_rect(ctx);
    let titlebar = egui::Rect::from_min_max(
        window.min,
        egui::pos2(window.max.x, window.min.y + TITLEBAR_HEIGHT),
    );

    egui::Area::new(egui::Id::unique("openless-titlebar"))
        .order(egui::Order::Middle)
        .sense(egui::Sense::hover())
        .fixed_pos(window.min)
        .show(ctx, |ui| {
            ui.set_min_size(egui::vec2(window.width(), TITLEBAR_HEIGHT));

            let button_width = 40.0;
            let controls_left = titlebar.right() - button_width * 3.0;
            let drag_rect = egui::Rect::from_min_max(
                titlebar.min,
                egui::pos2(controls_left, titlebar.bottom()),
            );
            let drag = ui.interact(
                drag_rect,
                ui.scope_id().with("titlebar-drag"),
                egui::Sense::click_and_drag(),
            );
            let pressed_now =
                drag.is_pointer_button_down_on() && ui.input(|input| input.pointer.any_pressed());
            let focused = ui.input(|input| input.viewport().focused.unwrap_or(false));
            let maximized = ui.input(|input| input.viewport().maximized.unwrap_or(false));
            let holding = drag.is_pointer_button_down_on();
            let wants_drag = drag.drag_started() || pressed_now;
            if wants_drag && !focused {
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            if maximized && wants_drag {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
            } else if wants_drag || (holding && !focused) {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                note_window_gesture_handoff(ctx);
            }
            if drag.double_clicked() {
                actions.push(FrontendAction::WindowMaximize);
            }

            let texture = load_app_icon(ctx);
            paint_app_icon(
                ui,
                egui::Rect::from_center_size(
                    window.min + egui::vec2(16.0, TITLEBAR_HEIGHT / 2.0),
                    egui::vec2(26.0, 26.0),
                ),
                &texture,
            );
            ui.painter().text(
                window.min + egui::vec2(34.0, TITLEBAR_HEIGHT / 2.0 + 0.5),
                egui::Align2::LEFT_CENTER,
                "OpenLess",
                egui::FontId::proportional(13.0),
                theme::INK_2,
            );

            let close = egui::Rect::from_min_max(
                egui::pos2(titlebar.right() - button_width, titlebar.top()),
                titlebar.right_bottom(),
            );
            let maximize = close.translate(egui::vec2(-button_width, 0.0));
            let minimize = maximize.translate(egui::vec2(-button_width, 0.0));
            let close_response = ui.interact(close, ui.scope_id().with("close"), egui::Sense::click());
            let maximize_response =
                ui.interact(maximize, ui.scope_id().with("maximize"), egui::Sense::click());
            let minimize_response =
                ui.interact(minimize, ui.scope_id().with("minimize"), egui::Sense::click());
            if close_response.clicked() {
                actions.push(FrontendAction::WindowClose);
            }
            if maximize_response.clicked() {
                actions.push(FrontendAction::WindowMaximize);
            }
            if minimize_response.clicked() {
                actions.push(FrontendAction::WindowMinimize);
            }
            for (rect, response) in [
                (minimize, &minimize_response),
                (maximize, &maximize_response),
            ] {
                if response.hovered() {
                    ui.painter()
                        .rect_filled(rect, egui::CornerRadius::same(6), theme::SURFACE_2);
                }
            }
            if close_response.hovered() {
                let center = close.center();
                let arm = 5.0;
                let stroke = egui::Stroke::new(1.0, theme::ERR);
                ui.painter().line_segment(
                    [
                        center + egui::vec2(-arm, -arm),
                        center + egui::vec2(arm, arm),
                    ],
                    stroke,
                );
                ui.painter().line_segment(
                    [
                        center + egui::vec2(arm, -arm),
                        center + egui::vec2(-arm, arm),
                    ],
                    stroke,
                );
            }

            let stroke = egui::Stroke::new(1.0, theme::INK_3);
            ui.painter().line_segment(
                [
                    minimize.center() - egui::vec2(5.0, 0.0),
                    minimize.center() + egui::vec2(5.0, 0.0),
                ],
                stroke,
            );
            let maximized = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
            let center = maximize.center();
            if maximized {
                let half = 4.0;
                ui.painter().rect_stroke(
                    egui::Rect::from_min_max(
                        center + egui::vec2(-half - 2.0, -half),
                        center + egui::vec2(half - 2.0, half),
                    ),
                    egui::CornerRadius::ZERO,
                    stroke,
                    egui::StrokeKind::Inside,
                );
                ui.painter().rect_stroke(
                    egui::Rect::from_min_max(
                        center + egui::vec2(-half + 2.0, -half + 2.0),
                        center + egui::vec2(half + 2.0, half + 2.0),
                    ),
                    egui::CornerRadius::ZERO,
                    stroke,
                    egui::StrokeKind::Inside,
                );
            } else {
                ui.painter().rect_stroke(
                    egui::Rect::from_center_size(center, egui::vec2(10.0, 10.0)),
                    egui::CornerRadius::ZERO,
                    stroke,
                    egui::StrokeKind::Inside,
                );
            }
            let close_stroke = egui::Stroke::new(
                1.0,
                if close_response.hovered() {
                    theme::ERR
                } else {
                    theme::INK_3
                },
            );
            ui.painter().line_segment(
                [
                    close.center() - egui::vec2(5.0, 5.0),
                    close.center() + egui::vec2(5.0, 5.0),
                ],
                close_stroke,
            );
            ui.painter().line_segment(
                [
                    close.center() + egui::vec2(5.0, -5.0),
                    close.center() + egui::vec2(-5.0, 5.0),
                ],
                close_stroke,
            );
        });
}

pub fn resize_handles(ctx: &egui::Context) {
    let window = window_rect(ctx);
    let edge = 6.0;
    let corner = 18.0;
    let left = window.left();
    let right = window.right();
    let top = window.top();
    let bottom = window.bottom();
    let zones = [
        (
            egui::Rect::from_min_max(
                egui::pos2(left, top),
                egui::pos2(left + corner, top + corner),
            ),
            egui::ResizeDirection::NorthWest,
        ),
        (
            egui::Rect::from_min_max(
                egui::pos2(right - corner, top),
                egui::pos2(right, top + corner),
            ),
            egui::ResizeDirection::NorthEast,
        ),
        (
            egui::Rect::from_min_max(
                egui::pos2(left, bottom - corner),
                egui::pos2(left + corner, bottom),
            ),
            egui::ResizeDirection::SouthWest,
        ),
        (
            egui::Rect::from_min_max(
                egui::pos2(right - corner, bottom - corner),
                egui::pos2(right, bottom),
            ),
            egui::ResizeDirection::SouthEast,
        ),
        (
            egui::Rect::from_min_max(
                egui::pos2(left + corner, top),
                egui::pos2(right - corner, top + edge),
            ),
            egui::ResizeDirection::North,
        ),
        (
            egui::Rect::from_min_max(
                egui::pos2(left + corner, bottom - edge),
                egui::pos2(right - corner, bottom),
            ),
            egui::ResizeDirection::South,
        ),
        (
            egui::Rect::from_min_max(
                egui::pos2(left, top + corner),
                egui::pos2(left + edge, bottom - corner),
            ),
            egui::ResizeDirection::West,
        ),
        (
            egui::Rect::from_min_max(
                egui::pos2(right - edge, top + corner),
                egui::pos2(right, bottom - corner),
            ),
            egui::ResizeDirection::East,
        ),
    ];

    for (index, (rect, direction)) in zones.into_iter().enumerate() {
        let response = egui::Area::new(egui::Id::unique(("openless-resize", index)))
            .order(egui::Order::Tooltip)
            .fixed_pos(rect.min)
            .default_size(rect.size())
            .sense(egui::Sense::drag())
            .show(ctx, |ui| ui.set_min_size(rect.size()))
            .response;
        let hovering = ctx
            .input(|input| input.pointer.latest_pos())
            .is_some_and(|position| rect.contains(position));
        if hovering {
            ctx.set_cursor_icon(resize_cursor(direction));
        }
        let _ = &response;
        if response.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(direction));
            note_window_gesture_handoff(ctx);
        }
    }
}

fn resize_cursor(direction: egui::ResizeDirection) -> egui::CursorIcon {
    use egui::ResizeDirection as D;
    match direction {
        D::North | D::South => egui::CursorIcon::ResizeVertical,
        D::East | D::West => egui::CursorIcon::ResizeHorizontal,
        D::NorthWest | D::SouthEast => egui::CursorIcon::ResizeNwSe,
        D::NorthEast | D::SouthWest => egui::CursorIcon::ResizeNeSw,
    }
}

pub fn sidebar(ctx: &egui::Context, vm: &mut FrontendViewModel, actions: &mut Vec<FrontendAction>) {
    let body = body_rect(ctx);
    egui::Area::new(egui::Id::unique("openless-sidebar"))
        .order(egui::Order::Middle)
        .sense(egui::Sense::hover())
        .fixed_pos(body.min)
        .show(ctx, |ui| {
            ui.set_min_size(egui::vec2(SIDEBAR_WIDTH, body.height()));
            ui.set_max_size(egui::vec2(SIDEBAR_WIDTH, body.height()));
            ui.set_clip_rect(egui::Rect::from_min_size(
                body.min,
                egui::vec2(SIDEBAR_WIDTH, body.height()),
            ));
            let sidebar_rect =
                egui::Rect::from_min_size(body.min, egui::vec2(SIDEBAR_WIDTH, body.height()));
            ui.painter().rect_filled(
                sidebar_rect,
                egui::CornerRadius {
                    nw: 0,
                    ne: 0,
                    sw: WINDOW_RADIUS,
                    se: 0,
                },
                theme::SIDEBAR,
            );
            ui.painter().line_segment(
                [
                    egui::pos2(body.left() + SIDEBAR_WIDTH, body.top()),
                    egui::pos2(body.left() + SIDEBAR_WIDTH, body.bottom()),
                ],
                egui::Stroke::new(1.0, theme::LINE),
            );
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(10, 12))
                .show(ui, |ui| {
                    ui.set_width(SIDEBAR_WIDTH - 20.0);
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        beta_badge(ui, vm.lang);
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.label(
                            egui::RichText::new(fmt_l10n(vm.lang, "shell.version", &[&vm.version]))
                                .size(12.0)
                                .color(theme::INK_4),
                        );
                    });
                    ui.add_space(12.0);
                    const PINNED_SETTINGS_HEIGHT: f32 = 46.0;
                    let nav_height = (ui.available_height() - PINNED_SETTINGS_HEIGHT).max(80.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(SIDEBAR_WIDTH - 20.0, nav_height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("openless-sidebar-nav")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.set_width(SIDEBAR_WIDTH - 20.0);
                                    nav(
                                        ui,
                                        vm,
                                        "nav.overview",
                                        NavTarget::Page(Page::Overview),
                                        IconName::Overview,
                                        actions,
                                    );
                                    nav(
                                        ui,
                                        vm,
                                        "nav.history",
                                        NavTarget::Page(Page::History),
                                        IconName::History,
                                        actions,
                                    );
                                    nav(
                                        ui,
                                        vm,
                                        "nav.vocab",
                                        NavTarget::Page(Page::Vocab),
                                        IconName::Vocab,
                                        actions,
                                    );
                                    ui.add_space(4.0);
                                    group(
                                        ui,
                                        vm,
                                        "nav.group_style",
                                        IconName::Style,
                                        vm.style_open,
                                        FrontendAction::SidebarToggleStyle,
                                        actions,
                                    );
                                    if vm.style_open {
                                        subnav(
                                            ui,
                                            vm,
                                            "nav.polish_mode",
                                            NavTarget::Page(Page::Style),
                                            actions,
                                        );
                                        subnav(
                                            ui,
                                            vm,
                                            "nav.marketplace",
                                            NavTarget::Page(Page::Marketplace),
                                            actions,
                                        );
                                    }
                                    group(
                                        ui,
                                        vm,
                                        "nav.group_tools",
                                        IconName::SelectionAsk,
                                        vm.tools_open,
                                        FrontendAction::SidebarToggleTools,
                                        actions,
                                    );
                                    if vm.tools_open {
                                        subnav(
                                            ui,
                                            vm,
                                            "nav.translation",
                                            NavTarget::Page(Page::Translation),
                                            actions,
                                        );
                                        if openless_linux_egui::ASK_ANYTHING_AVAILABLE {
                                            subnav(
                                                ui,
                                                vm,
                                                "nav.selection_ask",
                                                NavTarget::Page(Page::SelectionAsk),
                                                actions,
                                            );
                                        }
                                        subnav(
                                            ui,
                                            vm,
                                            "nav.quickNote",
                                            NavTarget::Page(Page::QuickNote),
                                            actions,
                                        );
                                        subnav(
                                            ui,
                                            vm,
                                            "nav.corrections",
                                            NavTarget::Page(Page::Corrections),
                                            actions,
                                        );
                                    }
                                });
                        },
                    );
                    ui.add_space(4.0);
                    nav_with_icon(
                        ui,
                        vm,
                        "nav.settings",
                        NavTarget::Page(Page::Settings),
                        IconName::Settings,
                        actions,
                    );
                });
        });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NavTarget {
    Page(Page),
}

fn nav_active(vm: &FrontendViewModel, target: NavTarget) -> bool {
    match target {
        NavTarget::Page(Page::Settings) => vm.settings_open,
        NavTarget::Page(page) => vm.active_page == page,
    }
}

fn nav_click(target: NavTarget, actions: &mut Vec<FrontendAction>) {
    match target {
        NavTarget::Page(Page::Settings) => {
            actions.push(FrontendAction::ToggleSettings);
        }
        NavTarget::Page(page) => {
            actions.push(FrontendAction::Navigate(page));
        }
    }
}

fn nav(
    ui: &mut egui::Ui,
    vm: &mut FrontendViewModel,
    key: &'static str,
    target: NavTarget,
    icon: IconName,
    actions: &mut Vec<FrontendAction>,
) {
    nav_with_icon(ui, vm, key, target, icon, actions);
}

fn beta_badge(ui: &mut egui::Ui, lang: openless_linux_egui::Lang) {
    let label = tr_l10n(lang, "shell.beta_tag");
    let font = theme::medium_font(10.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, theme::BLUE);
    let padding = egui::vec2(6.0, 1.0);
    let (rect, _) = ui.allocate_exact_size(galley.size() + padding * 2.0, egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(5),
        egui::Stroke::new(0.8, theme::BLUE_PILL_BORDER),
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.min + padding, galley, theme::BLUE);
}

fn nav_with_icon(
    ui: &mut egui::Ui,
    vm: &mut FrontendViewModel,
    key: &'static str,
    target: NavTarget,
    icon: IconName,
    actions: &mut Vec<FrontendAction>,
) {
    let label = tr_l10n(vm.lang, key);
    let active = nav_active(vm, target);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(SIDEBAR_WIDTH - 20.0, 32.0), egui::Sense::click());
    if active {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(8), theme::SURFACE_2);
    }
    let color = if active { theme::INK } else { theme::INK_3 };
    icons::draw_icon(ui, rect.min + egui::vec2(20.0, 16.0), icon, color);
    ui.painter().text(
        rect.min + egui::vec2(38.0, 16.0),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.0),
        color,
    );
    if response.clicked() {
        nav_click(target, actions);
    }
}

fn subnav(
    ui: &mut egui::Ui,
    vm: &mut FrontendViewModel,
    key: &'static str,
    target: NavTarget,
    actions: &mut Vec<FrontendAction>,
) {
    let label = tr_l10n(vm.lang, key);
    let active = nav_active(vm, target);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(SIDEBAR_WIDTH - 20.0, 30.0), egui::Sense::click());
    if active {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(8), theme::SURFACE_2);
    }
    ui.painter().text(
        rect.min + egui::vec2(30.0, 15.0),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(12.5),
        if active { theme::INK } else { theme::INK_3 },
    );
    if response.clicked() {
        nav_click(target, actions);
    }
}

#[allow(clippy::too_many_arguments)]
fn group(
    ui: &mut egui::Ui,
    vm: &mut FrontendViewModel,
    key: &'static str,
    icon: IconName,
    is_open: bool,
    toggle: FrontendAction,
    actions: &mut Vec<FrontendAction>,
) {
    let label = tr_l10n(vm.lang, key);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(SIDEBAR_WIDTH - 20.0, 32.0), egui::Sense::click());
    let color = if response.hovered() {
        theme::INK_2
    } else {
        theme::INK_3
    };
    icons::draw_icon(ui, rect.min + egui::vec2(20.0, 16.0), icon, color);
    ui.painter().text(
        rect.min + egui::vec2(38.0, 16.0),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.0),
        color,
    );
    let x = rect.max.x - 18.0;
    let y = rect.center().y;
    if is_open {
        ui.painter().line_segment(
            [egui::pos2(x - 3.0, y - 1.0), egui::pos2(x, y + 2.0)],
            egui::Stroke::new(1.2, color),
        );
        ui.painter().line_segment(
            [egui::pos2(x, y + 2.0), egui::pos2(x + 3.0, y - 1.0)],
            egui::Stroke::new(1.2, color),
        );
    } else {
        ui.painter().line_segment(
            [egui::pos2(x - 1.0, y - 3.0), egui::pos2(x + 2.0, y)],
            egui::Stroke::new(1.2, color),
        );
        ui.painter().line_segment(
            [egui::pos2(x + 2.0, y), egui::pos2(x - 1.0, y + 3.0)],
            egui::Stroke::new(1.2, color),
        );
    }
    if response.clicked() {
        actions.push(toggle);
    }
}

const WINDOW_GESTURE_HANDOFF: &str = "openless-window-gesture-handoff";

const ORPHANED_PRESS_TIMEOUT: f64 = 0.4;

/// 记录指针已移交给合成器拖动/拉伸，用于后续清理丢失的释放事件。
pub fn note_window_gesture_handoff(ctx: &egui::Context) {
    let id = egui::Id::unique(WINDOW_GESTURE_HANDOFF);
    let now = ctx.input(|input| input.time);
    ctx.data_mut(|data| {
        if data.get_temp::<f64>(id).is_none() {
            data.insert_temp(id, now);
        }
    });
}

/// 每帧修正合成器接管拖动/拉伸后遗留的按压状态与过期指针坐标。
pub fn route_pointer_before_pass(ctx: &egui::Context, raw_input: &mut egui::RawInput) {
    release_orphaned_press(ctx, raw_input);
    point_stale_pointer_at_the_body(ctx, raw_input);
}

fn pointer_release_event(event: &egui::Event) -> bool {
    matches!(event, egui::Event::PointerButton { pressed: false, .. })
}

fn release_orphaned_press(ctx: &egui::Context, raw_input: &mut egui::RawInput) {
    let id = egui::Id::unique(WINDOW_GESTURE_HANDOFF);
    let Some(handed_off_at) = ctx.data(|data| data.get_temp::<f64>(id)) else {
        return;
    };
    let (down, now) = ctx.input(|input| (input.pointer.any_down(), input.time));
    if !down {
        ctx.data_mut(|data| data.remove::<f64>(id));
        return;
    }
    if raw_input.events.iter().any(pointer_release_event) {
        ctx.data_mut(|data| data.remove::<f64>(id));
        return;
    }
    if now - handed_off_at < ORPHANED_PRESS_TIMEOUT {
        return;
    }
    let pos = ctx
        .input(|input| input.pointer.interact_pos())
        .unwrap_or_else(|| body_rect(ctx).center());
    raw_input.events.push(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    ctx.data_mut(|data| data.remove::<f64>(id));
}

fn point_stale_pointer_at_the_body(ctx: &egui::Context, raw_input: &mut egui::RawInput) {
    let wheel = raw_input
        .events
        .iter()
        .any(|event| matches!(event, egui::Event::MouseWheel { .. }));
    if !wheel {
        return;
    }
    if raw_input.events.iter().any(|event| {
        matches!(
            event,
            egui::Event::PointerMoved(_) | egui::Event::PointerButton { .. }
        )
    }) {
        return;
    }
    let body = body_rect(ctx);
    let known = ctx.input(|input| input.pointer.interact_pos());
    if known.is_some_and(|pos| body.contains(pos)) {
        return;
    }
    raw_input
        .events
        .insert(0, egui::Event::PointerMoved(body.center()));
}

pub fn content_panel(ctx: &egui::Context, add_contents: impl FnOnce(&mut egui::Ui)) {
    let body = body_rect(ctx);
    let content = egui::Rect::from_min_max(
        egui::pos2(
            body.left() + SIDEBAR_WIDTH + 28.0,
            body.top() + PAGE_TOP_PADDING,
        ),
        egui::pos2(body.right() - 2.0, body.bottom() - PAGE_BOTTOM_PADDING),
    );
    egui::Area::new(egui::Id::unique("openless-content"))
        .order(egui::Order::Middle)
        .sense(egui::Sense::hover())
        .fixed_pos(content.min)
        .show(ctx, |area| {
            let mut ui = area.new_child(
                egui::UiBuilder::new()
                    .id_salt("current-content-viewport")
                    .max_rect(content),
            );
            ui.set_clip_rect(content);
            #[cfg(test)]
            ctx.data_mut(|data| {
                data.insert_temp(egui::Id::unique("content-available-size"), ui.available_size());
            });
            let scroll = &mut ui.style_mut().spacing.scroll;
            scroll.floating = true;
            scroll.bar_width = 8.0;
            scroll.handle_min_length = 24.0;
            scroll.bar_inner_margin = 0.0;
            scroll.bar_outer_margin = 0.0;
            scroll.foreground_color = false;
            scroll.floating_width = 6.0;
            scroll.floating_allocated_width = 8.0;
            let visuals = &mut ui.style_mut().visuals.widgets;
            visuals.inactive.corner_radius = egui::CornerRadius::same(6);
            visuals.hovered.corner_radius = egui::CornerRadius::same(6);
            visuals.active.corner_radius = egui::CornerRadius::same(6);
            add_contents(&mut ui);
            area.set_min_size(content.size());
        });
}

pub fn card_salt(rect: egui::Rect) -> (i32, i32) {
    (rect.left().round() as i32, rect.top().round() as i32)
}

/// Run `contents` inside a child `Ui` pinned to `rect` without advancing the parent cursor.
pub fn fixed_ui<R>(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id_salt)
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(child.clip_rect().intersect(rect));
    contents(&mut child)
}

pub fn mono_text_width(ui: &egui::Ui, text: &str, size: f32) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    ui.fonts_mut(|fonts| {
        fonts
            .layout_no_wrap(
                text.to_owned(),
                egui::FontId::monospace(size),
                egui::Color32::PLACEHOLDER,
            )
            .size()
            .x
    })
}

pub fn text_width(ui: &egui::Ui, text: &str, size: f32) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    ui.fonts_mut(|fonts| {
        fonts
            .layout_no_wrap(
                text.to_owned(),
                egui::FontId::proportional(size),
                egui::Color32::PLACEHOLDER,
            )
            .size()
            .x
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Ghost,
    Blue,
    Disabled,
}

pub fn action_button(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    label: &str,
    icon: Option<IconName>,
    kind: ButtonKind,
) -> egui::Response {
    let id = ui.scope_id().with((
        "openless-action-button",
        label,
        rect.left().round() as i32,
        rect.top().round() as i32,
    ));
    let response = ui.interact(rect, id, egui::Sense::click());
    let (fill, stroke, ink) = match kind {
        ButtonKind::Ghost => (
            if response.hovered() {
                theme::SURFACE_2
            } else {
                egui::Color32::TRANSPARENT
            },
            Some(egui::Stroke::new(0.8, theme::LINE)),
            theme::INK_2,
        ),
        ButtonKind::Blue => (
            if response.hovered() {
                theme::BLUE.linear_multiply(0.92)
            } else {
                theme::BLUE
            },
            None,
            egui::Color32::WHITE,
        ),
        ButtonKind::Disabled => (
            egui::Color32::TRANSPARENT,
            Some(egui::Stroke::new(0.5, theme::LINE_SOFT)),
            theme::INK_4.linear_multiply(0.6),
        ),
    };
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, egui::CornerRadius::same(8), fill);
    if let Some(stroke) = stroke {
        painter.rect_stroke(
            rect,
            egui::CornerRadius::same(8),
            stroke,
            egui::StrokeKind::Inside,
        );
    }
    let label_width = text_width(ui, label, 12.5);
    let icon_space = if icon.is_some() { 19.0 } else { 0.0 };
    let mut x = rect.center().x - (label_width + icon_space) / 2.0;
    if let Some(icon) = icon {
        let icon_center = if label.is_empty() {
            rect.center()
        } else {
            egui::pos2(x + 6.5, rect.center().y)
        };
        icons::draw_icon(ui, icon_center, icon, ink);
        x += icon_space;
    }
    painter.text(
        egui::pos2(x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(12.5),
        ink,
    );
    response
}

pub fn page_header(
    ui: &mut egui::Ui,
    width: f32,
    kicker: &str,
    title: &str,
    desc: Option<&str>,
) -> egui::Rect {
    let height = if desc.is_some() { 84.0 } else { 60.0 };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let painter = ui.painter().with_clip_rect(rect);
    painter.text(
        egui::pos2(rect.left(), rect.top() + 2.0),
        egui::Align2::LEFT_TOP,
        kicker,
        egui::FontId::proportional(11.0),
        theme::INK_4,
    );
    painter.text(
        egui::pos2(rect.left(), rect.top() + 18.0),
        egui::Align2::LEFT_TOP,
        title,
        egui::FontId::proportional(26.0),
        theme::INK,
    );
    if let Some(desc) = desc {
        painter.text(
            egui::pos2(rect.left(), rect.top() + 56.0),
            egui::Align2::LEFT_TOP,
            desc,
            egui::FontId::proportional(13.0),
            theme::INK_3,
        );
    }
    rect
}

pub fn paint_card(painter: &egui::Painter, rect: egui::Rect) {
    painter.rect_filled(rect, egui::CornerRadius::same(14), theme::SURFACE);
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(14),
        egui::Stroke::new(0.5, theme::LINE),
        egui::StrokeKind::Inside,
    );
}

pub fn card(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    padding: f32,
    contents: impl FnOnce(&mut egui::Ui, egui::Rect),
) {
    paint_card(ui.painter(), rect);
    let inner = rect.shrink(padding);
    fixed_ui(ui, inner, card_salt(rect), |ui| contents(ui, inner));
}

pub fn toggle(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    on: bool,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
) -> egui::Response {
    let response = ui.interact(rect, ui.scope_id().with(id_salt), egui::Sense::click());
    let track = if on { theme::BLUE } else { theme::TOGGLE_OFF };
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(10), track);
    let knob_x = if on {
        rect.right() - 10.0
    } else {
        rect.left() + 10.0
    };
    ui.painter().circle_filled(
        egui::pos2(knob_x, rect.center().y),
        8.0,
        egui::Color32::WHITE,
    );
    response
}

pub fn text_galley(
    ui: &egui::Ui,
    text: &str,
    color: egui::Color32,
    size: f32,
    max_width: f32,
    max_rows: usize,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = max_width.max(1.0);
    job.wrap.max_rows = max_rows;
    job.append(
        text,
        0.0,
        egui::text::TextFormat {
            font_id: egui::FontId::proportional(size),
            color,
            ..Default::default()
        },
    );
    ui.fonts_mut(|fonts| fonts.layout_job(job))
}

pub fn segmented_width(ui: &egui::Ui, options: &[&str]) -> f32 {
    let mut width = 4.0;
    for (index, option) in options.iter().enumerate() {
        if index > 0 {
            width += 2.0;
        }
        width += text_width(ui, option, 12.0) + 18.0;
    }
    width
}

pub fn segmented(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    options: &[&str],
    selected: usize,
) -> Option<usize> {
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, egui::CornerRadius::same(8), theme::SEGMENTED_TRACK);
    let mut x = rect.left() + 2.0;
    let mut clicked = None;
    for (index, option) in options.iter().enumerate() {
        let width = text_width(ui, option, 12.0) + 18.0;
        let option_rect = egui::Rect::from_min_size(
            egui::pos2(x, rect.top() + 2.0),
            egui::vec2(width, rect.height() - 4.0),
        );
        let id = ui.scope_id().with((
            "openless-segment",
            index,
            rect.left().round() as i32,
            rect.top().round() as i32,
        ));
        let response = ui.interact(option_rect, id, egui::Sense::click());
        let is_selected = index == selected;
        if is_selected {
            painter.rect_filled(
                option_rect.expand(1.0).translate(egui::vec2(0.0, 1.0)),
                egui::CornerRadius::same(7),
                theme::SEGMENTED_ACTIVE_SHADOW,
            );
            painter.rect_filled(
                option_rect,
                egui::CornerRadius::same(6),
                theme::SEGMENTED_ACTIVE_BG,
            );
            painter.rect_stroke(
                option_rect,
                egui::CornerRadius::same(6),
                egui::Stroke::new(0.5, theme::SEGMENTED_ACTIVE_RING),
                egui::StrokeKind::Inside,
            );
        } else if response.hovered() {
            painter.rect_filled(
                option_rect,
                egui::CornerRadius::same(6),
                egui::Color32::from_white_alpha(140),
            );
        }
        painter.text(
            option_rect.center(),
            egui::Align2::CENTER_CENTER,
            option,
            theme::medium_font(12.0),
            if is_selected {
                theme::INK
            } else {
                theme::INK_3
            },
        );
        if response.clicked() {
            clicked = Some(index);
        }
        x += width + 2.0;
    }
    clicked
}
pub const INPUT_HEIGHT: f32 = 32.0;
pub const INPUT_FONT_SIZE: f32 = 13.5;
pub const INPUT_MAX_WIDTH: f32 = 360.0;

pub fn text_input(
    ui: &mut egui::Ui,
    value: &mut String,
    id: egui::Id,
    hint: &str,
    width: f32,
    password: bool,
) -> egui::Response {
    text_input_sized(
        ui,
        value,
        id,
        hint,
        width.clamp(80.0, INPUT_MAX_WIDTH),
        INPUT_HEIGHT,
        password,
    )
}

pub fn text_input_sized(
    ui: &mut egui::Ui,
    value: &mut String,
    id: egui::Id,
    hint: &str,
    width: f32,
    height: f32,
    password: bool,
) -> egui::Response {
    let width = width.clamp(80.0, 640.0);
    let (outer, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    ui.painter()
        .rect_filled(outer, egui::CornerRadius::same(8), theme::SURFACE);
    ui.painter().rect_stroke(
        outer,
        egui::CornerRadius::same(8),
        egui::Stroke::new(0.5, theme::LINE_STRONG),
        egui::StrokeKind::Inside,
    );
    let inner = outer.shrink2(egui::vec2(10.0, 1.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id)
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let mut edit = egui::TextEdit::singleline(value)
        .id(id)
        .hint_text(hint)
        .font(egui::FontId::proportional(INPUT_FONT_SIZE))
        .text_color(theme::INK)
        .frame(egui::Frame::NONE)
        .desired_width(inner.width())
        .align(egui::Align2::CENTER_CENTER);
    if password {
        edit = edit.password(true);
    }
    child.add(edit)
}

pub fn section_title(ui: &mut egui::Ui, width: f32, title: &str, desc: Option<&str>) {
    let height = if desc.is_some() { 40.0 } else { 20.0 };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let painter = ui.painter().with_clip_rect(rect);
    painter.text(
        egui::pos2(rect.left(), rect.top()),
        egui::Align2::LEFT_TOP,
        title,
        egui::FontId::proportional(14.0),
        theme::INK,
    );
    if let Some(desc) = desc {
        painter.text(
            egui::pos2(rect.left(), rect.top() + 20.0),
            egui::Align2::LEFT_TOP,
            desc,
            egui::FontId::proportional(11.5),
            theme::INK_4,
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PillTone {
    Outline,
    Gray,
    Blue,
    Green,
}

pub fn pill_size(ui: &egui::Ui, text: &str) -> egui::Vec2 {
    egui::vec2(text_width(ui, text, 10.5) + 16.0, 18.0)
}

pub fn paint_pill(painter: &egui::Painter, rect: egui::Rect, text: &str, tone: PillTone) {
    let (fill, border, color) = match tone {
        PillTone::Outline => (egui::Color32::TRANSPARENT, Some(theme::LINE), theme::INK_3),
        PillTone::Gray => (theme::SURFACE_2, None, theme::INK_3),
        PillTone::Blue => (theme::BLUE_SOFT, None, theme::BLUE),
        PillTone::Green => (egui::Color32::from_rgb(235, 250, 239), None, theme::OK),
    };
    painter.rect_filled(rect, egui::CornerRadius::same(9), fill);
    if let Some(border) = border {
        painter.rect_stroke(
            rect,
            egui::CornerRadius::same(9),
            egui::Stroke::new(0.7, border),
            egui::StrokeKind::Inside,
        );
    }
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(10.5),
        color,
    );
}

pub fn unsupported_page(ui: &mut egui::Ui, lang: openless_linux_egui::Lang, title: &str) {
    ui.add_space(28.0);
    if !title.is_empty() {
        ui.label(
            egui::RichText::new(title)
                .size(28.0)
                .strong()
                .color(theme::INK),
        );
        ui.add_space(22.0);
    }
    egui::Frame::new()
        .fill(theme::SURFACE)
        .stroke(egui::Stroke::new(1.0, theme::LINE))
        .corner_radius(egui::CornerRadius::same(14))
        .inner_margin(egui::Margin::same(28))
        .show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(openless_linux_egui::tr_l10n(
                        lang,
                        "common.unsupported_title",
                    ))
                    .size(13.0)
                    .color(theme::INK_3),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(openless_linux_egui::tr_l10n(
                        lang,
                        "common.unsupported_hint",
                    ))
                    .size(11.0)
                    .color(theme::INK_4),
                );
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_input_metrics_match_the_tauri_input_style() {
        assert_eq!(INPUT_HEIGHT, 32.0);
        assert_eq!(INPUT_FONT_SIZE, 13.5);
        assert_eq!(INPUT_MAX_WIDTH, 360.0);
    }

    #[test]
    fn the_selected_segment_uses_the_tauri_shadow_tokens() {
        assert_ne!(theme::SEGMENTED_ACTIVE_RING, theme::LINE);
        assert_eq!(theme::SEGMENTED_ACTIVE_BG, theme::SURFACE);
        assert!(theme::SEGMENTED_ACTIVE_SHADOW.a() > 0);
        assert!(theme::SEGMENTED_ACTIVE_SHADOW.a() < theme::SEGMENTED_ACTIVE_RING.a());
    }
}

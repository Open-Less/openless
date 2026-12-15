use crate::{icons, ui as design, View};
use egui::{vec2, Align2, Frame, Margin, Panel, Rect, Response, Sense, Ui};

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub(crate) enum Page {
    #[default]
    Overview,
    History,
    Vocab,
    Style,
    Marketplace,
    AppStyles,
    Ask,
    Corrections,
    Translation,
    QuickNote,
    Usage,
    Settings,
}

const MAIN: &[(Page, &str, &str)] = &[
    (Page::Overview, "nav.overview", "overview"),
    (Page::History, "nav.history", "history"),
    (Page::Vocab, "nav.vocab", "vocab"),
];
const STYLES: &[(Page, &str)] = &[
    (Page::Style, "nav.polishMode"),
    (Page::Marketplace, "nav.marketplace"),
    (Page::AppStyles, "appStyles.title"),
];
const TOOLS: &[(Page, &str)] = &[
    (Page::Ask, "selectionAsk.title"),
    (Page::Corrections, "nav.corrections"),
    (Page::Translation, "nav.translation"),
    (Page::QuickNote, "nav.quickNote"),
];
const FOOTER: &[(Page, &str, &str)] = &[
    (Page::Settings, "shell.footer.settings", "settings"),
    (Page::Usage, "shell.footer.usage", "overview"),
];
const ROW: f32 = 37.0;

#[derive(Default)]
pub(crate) struct Navigation {
    pub(crate) page: Page,
    pub(crate) restore_focus: bool,
    styles: bool,
    tools: bool,
}

impl Navigation {
    pub(crate) fn show(&mut self, ui: &mut Ui, view: &mut View<'_>) {
        let compact = ui.available_width() < 760.0;
        let mut margin = Margin::symmetric(10, 12);
        if cfg!(target_os = "macos") {
            margin.top = if compact { 32 } else { 44 };
        }
        let frame = Frame::new().fill(design::sidebar(ui)).inner_margin(margin);
        if compact {
            Panel::top("compact-navigation")
                .frame(frame)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.menu_button("OpenLess", |ui| {
                            let destinations = MAIN
                                .iter()
                                .map(|&(page, label, _)| (page, label))
                                .chain(STYLES.iter().chain(TOOLS).copied());
                            for (page, key) in destinations {
                                if ui
                                    .selectable_label(page == self.page, view.t(key))
                                    .clicked()
                                {
                                    self.styles |= STYLES.iter().any(|entry| entry.0 == page);
                                    self.tools |= TOOLS.iter().any(|entry| entry.0 == page);
                                    view.navigate(page);
                                    ui.close();
                                }
                            }
                        });
                        for &(page, key, _) in FOOTER {
                            let item = ui.selectable_label(self.page == page, view.t(key));
                            if page == Page::Settings && self.restore_focus {
                                item.request_focus();
                            }
                            if item.clicked() {
                                view.navigate(page);
                            }
                        }
                    });
                });
        } else {
            Panel::left("desktop-sidebar")
                .exact_size(226.0)
                .resizable(false)
                .show_separator_line(false)
                .frame(frame)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    if brand(ui, view).clicked() {
                        view.navigate(Page::Overview);
                    }
                    let height = (ui.available_height() - ROW - 11.0).max(0.0);
                    let rail_bg = design::sidebar(ui);
                    let scroll_out = egui::ScrollArea::vertical()
                        .id_salt("main-nav-scroll")
                        .max_height(height)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let indicator = ui.painter().add(egui::Shape::Noop);
                            let mut active_target = None;
                            for &(page, key, icon) in MAIN {
                                let selected = self.page == page;
                                let resp = row(ui, view.t(key), icon, selected, None, false);
                                if selected {
                                    active_target = Some((resp.id, resp.rect));
                                }
                                if resp.clicked() {
                                    view.navigate(page);
                                }
                            }
                            if let Some(target) = group(
                                ui,
                                view,
                                "nav.group.style",
                                "style",
                                STYLES,
                                self.page,
                                &mut self.styles,
                            ) {
                                active_target = Some(target);
                            }
                            if let Some(target) = group(
                                ui,
                                view,
                                "nav.group.tools",
                                "selectionAsk",
                                TOOLS,
                                self.page,
                                &mut self.tools,
                            ) {
                                active_target = Some(target);
                            }
                            if let Some((id, rect)) = active_target {
                                let animated = crate::motion::selection_rect(ui, id, rect);
                                ui.painter().set(
                                    indicator,
                                    egui::Shape::rect_filled(
                                        animated,
                                        8,
                                        design::selection_fill(ui),
                                    ),
                                );
                            }
                        });
                    design::scroll_fade_masks(ui, &scroll_out, rail_bg, 20.0);
                    ui.add_space(10.0);
                    let (_, footer) = ui.allocate_space(vec2(ui.available_width(), ROW));
                    for &(page, key, icon) in FOOTER {
                        let label = view.t(key);
                        let width = ui
                            .painter()
                            .layout_no_wrap(
                                label.to_owned(),
                                design::medium(15.0),
                                ui.visuals().text_color(),
                            )
                            .size()
                            .x;
                        let width = (width + 50.0).min(footer.width() / 2.0 - 2.0);
                        let mut area = footer;
                        if page == Page::Settings {
                            area.max.x = area.min.x + width;
                        } else {
                            area.min.x = area.max.x - width;
                        }
                        let item = row(
                            &mut design::child(ui, area, page),
                            label,
                            icon,
                            self.page == page,
                            None,
                            true,
                        );
                        if page == Page::Settings && self.restore_focus {
                            item.request_focus();
                        }
                        if item.clicked() {
                            view.navigate(page);
                        }
                    }
                });
        }
        self.restore_focus = false;
    }
}

fn brand(ui: &mut Ui, view: &View<'_>) -> Response {
    let (area, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, view.t("shell.homeLabel"))
    });
    let center = area.left_top() + vec2(10.0, 9.0);
    let bounds = ui.painter().text(
        center,
        Align2::LEFT_CENTER,
        "OpenLess",
        design::semibold(15.0),
        ui.visuals().text_color(),
    );
    if include_str!("../../../../../VERSION").contains('-') {
        let color = ui.visuals().hyperlink_color;
        let text = view.t("shell.betaTag").to_uppercase();
        let galley = ui
            .painter()
            .layout_no_wrap(text, design::medium(10.0), color);
        let start = bounds.right_center() + vec2(14.0, 0.0);
        let rect = Rect::from_min_size(start - vec2(6.0, 8.5), vec2(galley.size().x + 12.0, 17.0));
        ui.painter()
            .rect_filled(rect, 5, color.gamma_multiply(0.15));
        ui.painter().rect_stroke(
            rect,
            5,
            egui::Stroke::new(0.7, color.gamma_multiply(0.5)),
            egui::StrokeKind::Inside,
        );
        ui.painter()
            .galley(start - vec2(0.0, galley.size().y / 2.0), galley, color);
    }
    response
}

fn group(
    ui: &mut Ui,
    view: &mut View<'_>,
    key: &'static str,
    icon: &str,
    children: &[(Page, &'static str)],
    current: Page,
    expanded: &mut bool,
) -> Option<(egui::Id, Rect)> {
    let active = children.iter().any(|entry| entry.0 == current);
    let header_active = active && !*expanded;
    let header = row(ui, view.t(key), icon, header_active, Some(*expanded), false);
    if header.clicked() {
        *expanded = !*expanded;
    }
    let mut active_target = header_active.then_some((header.id, header.rect));
    let progress = transition(ui, header.id.with("height"), *expanded, 0.24);
    if progress > 0.0 {
        let height = (children.len() as f32 * (ROW + 1.0) + 2.0) * progress;
        let (_, area) = ui.allocate_space(vec2(ui.available_width(), height));
        let mut nested = design::child(ui, area, key);
        if !*expanded {
            nested.disable();
        }
        for (idx, &(page, label)) in children.iter().enumerate() {
            // Subtle staggered reveal per `vibedesign.tips` No. 027 (container opens, then items follow).
            let stagger = (idx as f32 * 0.08).min(0.24);
            let child_alpha = ((progress - stagger) / (1.0 - stagger)).clamp(0.0, 1.0);
            let child_selected = page == current;
            let resp = nested
                .scope(|ui| {
                    ui.multiply_opacity(child_alpha);
                    row(ui, view.t(label), "", child_selected, None, false)
                })
                .inner;
            if child_selected && *expanded {
                active_target = Some((resp.id, resp.rect));
            }
            if resp.clicked() {
                view.navigate(page);
            }
        }
    }
    active_target
}

fn transition(ui: &Ui, id: egui::Id, expanded: bool, duration: f32) -> f32 {
    if ui.style().animation_time == 0.0 {
        return if expanded { 1.0 } else { 0.0 };
    }
    ui.ctx()
        .animate_bool_with_time_and_easing(id, expanded, duration, crate::motion::ease_in_out)
}

fn row(
    ui: &mut Ui,
    label: &str,
    icon: &str,
    active: bool,
    expanded: Option<bool>,
    paint_selected: bool,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, label));
    design::hover(ui, &response, active && paint_selected, 8);
    let ink = if active {
        ui.visuals().hyperlink_color
    } else if response.hovered() {
        ui.visuals().text_color()
    } else {
        design::secondary(ui)
    };
    let mut title = rect;
    title.min.x += if icon.is_empty() { 30.0 } else { 36.0 };
    title.max.x -= if expanded.is_some() { 26.0 } else { 5.0 };
    if !icon.is_empty() {
        icons::paint(ui, icon, rect.left_center() + vec2(18.0, 0.0), 16.0, ink);
    }
    if let Some(open) = expanded {
        let angle =
            transition(ui, response.id.with("arrow"), open, 0.2) * std::f32::consts::FRAC_PI_2;
        icons::rotated(
            ui,
            "chevRight",
            rect.right_center() - vec2(15.0, 0.0),
            12.0,
            ink,
            angle,
        );
    }
    let font = if active {
        design::semibold(14.5)
    } else {
        design::medium(14.5)
    };
    if design::line(ui, title, label, font, ink) {
        design::group_tooltip(ui, "main-nav", &response, label);
    }
    response
}

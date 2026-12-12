use crate::View;
use egui::{
    vec2, Align2, Color32, Context, FontId, Frame, Panel, RichText, Sense, Stroke, TextStyle, Ui,
};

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

const MAIN: &[(Page, &str)] = &[
    (Page::Overview, "nav.overview"),
    (Page::History, "nav.history"),
    (Page::Vocab, "nav.vocab"),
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

#[derive(Default)]
pub(crate) struct Navigation {
    pub(crate) page: Page,
    styles: bool,
    tools: bool,
}

pub(crate) fn install_style(context: &Context, reduce_motion: bool) {
    context.all_styles_mut(|style| {
        let dark = style.visuals.dark_mode;
        let ink = if dark {
            Color32::from_gray(250)
        } else {
            Color32::from_rgb(9, 9, 11)
        };
        let border = if dark {
            Color32::from_rgb(39, 39, 42)
        } else {
            Color32::from_rgb(228, 228, 231)
        };
        style.animation_time = if reduce_motion { 0.0 } else { 0.18 };
        style.spacing.item_spacing = vec2(8.0, 8.0);
        style.spacing.interact_size.y = 30.0;
        style.spacing.button_padding = vec2(12.0, 6.0);
        style
            .text_styles
            .insert(TextStyle::Heading, FontId::proportional(25.0));
        style
            .text_styles
            .insert(TextStyle::Body, FontId::proportional(14.0));
        style
            .text_styles
            .insert(TextStyle::Button, FontId::proportional(14.0));
        style
            .text_styles
            .insert(TextStyle::Small, FontId::proportional(12.0));
        let visuals = &mut style.visuals;
        visuals.panel_fill = if dark {
            Color32::from_rgb(29, 29, 32)
        } else {
            Color32::WHITE
        };
        visuals.window_fill = if dark {
            Color32::from_rgb(35, 35, 38)
        } else {
            Color32::from_rgb(248, 248, 250)
        };
        visuals.faint_bg_color = if dark {
            Color32::from_rgb(51, 51, 54)
        } else {
            Color32::from_rgb(235, 235, 238)
        };
        visuals.selection.bg_fill = if dark {
            Color32::from_rgb(59, 130, 246)
        } else {
            Color32::from_rgb(37, 99, 235)
        };
        visuals.window_stroke = Stroke::new(1.0, border);
        visuals.window_corner_radius = egui::CornerRadius::same(16);
        visuals.hyperlink_color = if dark {
            Color32::from_rgb(147, 197, 253)
        } else {
            Color32::from_rgb(37, 99, 235)
        };
        visuals.widgets.noninteractive.bg_stroke = visuals.window_stroke;
        visuals.widgets.noninteractive.fg_stroke.color = ink;
        visuals.widgets.inactive.fg_stroke.color = ink;
        visuals.widgets.inactive.weak_bg_fill = if dark {
            Color32::from_rgb(44, 44, 46)
        } else {
            Color32::from_rgb(244, 244, 245)
        };
        for widget in [
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
        ] {
            widget.corner_radius = egui::CornerRadius::same(8);
        }
    });
}

impl Navigation {
    pub(crate) fn show(&mut self, ui: &mut Ui, view: &mut View<'_>, settings_open: bool) {
        let selected = if settings_open {
            Page::Settings
        } else {
            self.page
        };
        let dark = ui.visuals().dark_mode;
        let sidebar = if dark {
            Color32::from_rgb(20, 20, 23)
        } else {
            Color32::from_rgb(240, 240, 241)
        };
        if ui.available_width() < 760.0 {
            Panel::top("compact-navigation")
                .frame(Frame::new().fill(sidebar).inner_margin(8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.menu_button("OpenLess", |ui| {
                            for &(page, label) in MAIN.iter().chain(STYLES).chain(TOOLS) {
                                if ui
                                    .selectable_label(selected == page, view.t(label))
                                    .clicked()
                                {
                                    view.navigate(page);
                                    ui.close();
                                }
                            }
                        });
                        for (page, label) in [
                            (Page::Usage, "shell.footer.usage"),
                            (Page::Settings, "shell.footer.settings"),
                        ] {
                            if ui
                                .selectable_label(selected == page, view.t(label))
                                .clicked()
                            {
                                view.navigate(page);
                            }
                        }
                    });
                });
            return;
        }
        Panel::left("desktop-sidebar")
            .exact_size(226.0)
            .resizable(false)
            .show_separator_line(true)
            .frame(Frame::new().fill(sidebar).inner_margin(10))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("OpenLess").strong().size(15.0))
                                .frame(false),
                        )
                        .clicked()
                    {
                        view.navigate(Page::Overview);
                    }
                    if include_str!("../../../../../VERSION").contains("Beta") {
                        let accent = ui.visuals().hyperlink_color;
                        Frame::new()
                            .fill(accent.gamma_multiply(0.12))
                            .stroke(Stroke::new(0.7, accent.gamma_multiply(0.48)))
                            .inner_margin(egui::Margin::symmetric(6, 2))
                            .corner_radius(5)
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(view.t("shell.betaTag"))
                                        .size(10.0)
                                        .strong()
                                        .color(accent),
                                );
                            });
                    }
                });
                ui.add_space(12.0);
                let top_height = (ui.available_height() - 49.0).max(40.0);
                egui::ScrollArea::vertical()
                    .max_height(top_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for &(page, label) in MAIN {
                            if row(ui, view.t(label), page, selected == page, None, false) {
                                view.navigate(page);
                            }
                        }
                        for (key, children, expanded) in [
                            ("nav.group.style", STYLES, &mut self.styles),
                            ("nav.group.tools", TOOLS, &mut self.tools),
                        ] {
                            let active = children.iter().any(|(page, _)| *page == selected);
                            if row(
                                ui,
                                view.t(key),
                                children[0].0,
                                active && !*expanded,
                                Some(*expanded),
                                false,
                            ) {
                                *expanded = !*expanded;
                            }
                            if *expanded {
                                for &(page, label) in children {
                                    if row(ui, view.t(label), page, page == selected, None, true) {
                                        view.navigate(page);
                                    }
                                }
                            }
                        }
                    });
                ui.add_space(6.0);
                ui.columns(2, |columns| {
                    for (column, (page, label)) in columns.iter_mut().zip([
                        (Page::Settings, "shell.footer.settings"),
                        (Page::Usage, "shell.footer.usage"),
                    ]) {
                        if row(column, view.t(label), page, page == selected, None, false) {
                            view.navigate(page);
                        }
                    }
                });
            });
    }
}

fn row(
    ui: &mut Ui,
    label: &str,
    page: Page,
    active: bool,
    expanded: Option<bool>,
    child: bool,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, label));
    let dark = ui.visuals().dark_mode;
    let hover = response.hovered() || response.has_focus();
    if active || hover {
        let fill = match (dark, active) {
            (true, true) => Color32::from_rgb(44, 44, 46),
            (true, false) => Color32::from_rgb(28, 28, 31),
            (false, true) => Color32::from_rgb(222, 222, 223),
            (false, false) => Color32::from_rgb(230, 230, 231),
        };
        ui.painter().rect_filled(rect, 8, fill);
    }
    let ink = if hover || active {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().text_color()
    };
    let painter = ui.painter_at(rect);
    if !child {
        let center = rect.left_center() + vec2(18.0, 0.0);
        let stroke = Stroke::new(1.5, ink);
        match page {
            Page::Overview | Page::Usage => {
                for (offset, height) in [(-5.0, 6.0), (0.0, 13.0), (5.0, 9.0)] {
                    painter.line_segment(
                        [
                            center + vec2(offset, 6.0),
                            center + vec2(offset, 6.0 - height),
                        ],
                        Stroke::new(2.5, ink),
                    );
                }
            }
            Page::History => {
                painter.circle_stroke(center, 7.0, stroke);
                painter.line_segment([center, center - vec2(0.0, 4.5)], stroke);
                painter.line_segment([center, center + vec2(3.0, 2.0)], stroke);
            }
            Page::Vocab => {
                painter.rect_stroke(
                    egui::Rect::from_center_size(center, vec2(13.0, 15.0)),
                    2,
                    stroke,
                    egui::StrokeKind::Inside,
                );
                painter.line_segment(
                    [center + vec2(-3.0, -6.5), center + vec2(-3.0, 6.5)],
                    stroke,
                );
            }
            Page::Settings => {
                for offset in [-4.0, 4.0] {
                    painter.line_segment(
                        [center + vec2(-7.0, offset), center + vec2(7.0, offset)],
                        stroke,
                    );
                    painter.circle_filled(center + vec2(-offset * 0.7, offset), 2.6, ink);
                }
            }
            Page::Ask => {
                painter.rect_stroke(
                    egui::Rect::from_center_size(center, vec2(16.0, 12.0)),
                    4,
                    stroke,
                    egui::StrokeKind::Inside,
                );
                painter.line_segment([center + vec2(-2.0, 5.5), center + vec2(-5.0, 8.0)], stroke);
            }
            _ => {
                for offset in [-5.0, 0.0, 5.0] {
                    painter.line_segment(
                        [center + vec2(-6.0, offset), center + vec2(6.0, offset)],
                        stroke,
                    );
                }
            }
        }
    }
    let inset = if rect.width() < 110.0 { 30.0 } else { 36.0 };
    let origin = rect.left_center() + vec2(inset, 0.0);
    let width = rect.width() - inset - if expanded.is_some() { 26.0 } else { 5.0 };
    let mut layout =
        egui::text::LayoutJob::simple_singleline(label.to_owned(), FontId::proportional(15.0), ink);
    layout.wrap.max_width = width;
    layout.wrap.max_rows = 1;
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(layout));
    let clipped = galley.elided;
    painter.galley(origin - vec2(0.0, galley.size().y * 0.5), galley, ink);
    if let Some(open) = expanded {
        painter.text(
            rect.right_center() - vec2(12.0, 0.0),
            Align2::CENTER_CENTER,
            if open { "⌄" } else { "›" },
            FontId::proportional(16.0),
            ink,
        );
    }
    let clicked = response.clicked();
    if clipped {
        response.on_hover_text(label);
    }
    clicked
}

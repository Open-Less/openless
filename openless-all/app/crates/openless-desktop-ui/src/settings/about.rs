use super::Settings;
use crate::{ui as design, View};
use egui::{vec2, Align, Button, Layout, RichText, Sense, Stroke, Ui};
use serde_json::json;

const ABOUT: &str = "desktop_about";

fn hairline(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(0.5, ui.visuals().window_stroke.color),
    );
}

fn with_arrow(label: &str) -> String {
    if label.contains('↗') {
        label.to_owned()
    } else {
        format!("{label} ↗")
    }
}

fn links(ui: &mut Ui, label: &str, items: &[(&str, &str)]) {
    let width = ui.available_width();
    let pill_fill = ui.visuals().faint_bg_color.gamma_multiply(0.65);
    let pill_stroke = Stroke::new(0.7, ui.visuals().window_stroke.color);
    let buttons = |ui: &mut Ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            ui.spacing_mut().button_padding = vec2(12.0, 5.0);
            for &(name, url) in items {
                if ui
                    .add(
                        Button::new(RichText::new(name).font(design::medium(12.5)))
                            .fill(pill_fill)
                            .stroke(pill_stroke)
                            .corner_radius(15)
                            .min_size(vec2(64.0, 29.0))
                            .wrap(),
                    )
                    .on_hover_text(url)
                    .clicked()
                {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                }
            }
        });
    };
    ui.add_space(7.0);
    if width < 430.0 {
        ui.label(RichText::new(label).font(design::medium(13.0)));
        ui.add_space(6.0);
        buttons(ui);
    } else {
        let label_w = (width * 0.30).clamp(140.0, 195.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                vec2(label_w, 29.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(label_w);
                    ui.set_max_width(label_w);
                    ui.add(
                        egui::Label::new(RichText::new(label).font(design::medium(13.0))).wrap(),
                    );
                },
            );
            ui.vertical(buttons);
        });
    }
    ui.add_space(7.0);
}

impl Settings {
    pub(super) fn about_resources(&mut self, ui: &mut Ui, view: &mut View<'_>) {
        view.read(ABOUT);
        if self.app_icon.is_none() {
            if let Ok(icon) =
                eframe::icon_data::from_png_bytes(include_bytes!("../../../../public/AppIcon.png"))
            {
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [icon.width as usize, icon.height as usize],
                    &icon.rgba,
                );
                self.app_icon = Some(ui.ctx().load_texture(
                    "settings-about",
                    image,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
        ui.add_space(16.0);
        // Hero row: app icon + title/version left, update check pill right-aligned on the same row.
        let show_beta = view.data("get_update_channel") == "beta";
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            if let Some(icon) = &self.app_icon {
                ui.add(
                    egui::Image::from_texture(icon)
                        .fit_to_exact_size(egui::Vec2::splat(52.0))
                        .corner_radius(13),
                );
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.label(RichText::new("OpenLess").font(design::semibold(18.0)));
                let tagline = view.t("settings.about.tagline");
                if let Some(version) = view.data(ABOUT)["version"].as_str() {
                    ui.label(
                        RichText::new(format!("{tagline} · v{}", version.trim_start_matches('v')))
                            .size(12.5)
                            .weak(),
                    );
                } else {
                    ui.label(RichText::new(tagline).size(12.5).weak());
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                crate::updates::check_button(ui, view, "stable");
                if show_beta {
                    crate::updates::check_button(ui, view, "beta");
                }
            });
        });
        ui.add_space(24.0);
        let lang = if view.locale == "zh-CN" { "zh" } else { "en" };
        let home = format!("https://openless.top/{lang}/");
        let docs_label = with_arrow(view.t("settings.about.docs"));
        let qq_label = with_arrow(view.t("settings.about.qq"));
        hairline(ui);
        links(
            ui,
            view.t("aboutResources.website"),
            &[("openless.top ↗", &home)],
        );
        hairline(ui);
        links(
            ui,
            view.t("aboutResources.docs"),
            &[(&docs_label, &format!("{home}docs/"))],
        );
        ui.add_space(18.0);
        hairline(ui);
        links(
            ui,
            view.t("modal.about.source"),
            &[("GitHub", "https://github.com/Open-Less/openless")],
        );
        hairline(ui);
        links(
            ui,
            view.t("modal.about.feedback"),
            &[(
                "GitHub Issues ↗",
                "https://github.com/Open-Less/openless/issues",
            )],
        );
        hairline(ui);
        links(
            ui,
            view.t("modal.about.qq"),
            &[(&qq_label, &format!("{home}#qq-support"))],
        );
        hairline(ui);
        links(
            ui,
            view.t("shell.footer.helpPopover.credits"),
            &[
                (
                    "Rare UI · GitHub Activity",
                    "https://rareui.com/components/githubactivity",
                ),
                (
                    "Rare UI · Password Input",
                    "https://www.rareui.com/components/passwordinput",
                ),
                ("Rare UI · Toast", "https://rareui.com/components/toast"),
                (
                    "Rare UI · Prompt Box",
                    "https://rareui.com/components/promptbox",
                ),
                ("Kubai Icons", "https://icons.kubai.design/"),
            ],
        );
        ui.add_space(16.0);
    }

    pub(super) fn startup_diagnostics(&self, ui: &mut Ui, view: &mut View<'_>) {
        view.read(ABOUT);
        let about = view.data(ABOUT);
        let chinese = view.locale.starts_with("zh");
        ui.weak(view.t("uiRefinement.startupHint"));
        ui.add_space(12.0);
        design::panel(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.strong("OpenLess");
                for field in ["version", "os", "arch"] {
                    if let Some(text) = about[field].as_str() {
                        ui.monospace(text);
                    }
                }
                if ui.button(view.t("common.copy")).clicked() {
                    let report = json!({"app":about,"milestones":self.startup});
                    if let Ok(text) = serde_json::to_string_pretty(&report) {
                        ui.ctx().copy_text(text);
                    }
                }
            });
            let mut timings: Vec<_> = self.startup.iter().collect();
            timings.sort_by_key(|(_, elapsed)| **elapsed);
            let total = timings.last().map_or(1, |(_, elapsed)| **elapsed).max(1);
            for (&name, &elapsed) in timings {
                let label = match (name, chinese) {
                    ("hostHandshakeMs", true) => "宿主握手",
                    ("graphicsAndFontsReadyMs", true) => "图形与字体就绪",
                    ("firstLayoutMs", true) => "首次布局",
                    ("initialDataMs", true) => "初始数据就绪",
                    ("hostHandshakeMs", false) => "Host handshake",
                    ("graphicsAndFontsReadyMs", false) => "Graphics and fonts ready",
                    ("firstLayoutMs", false) => "First layout",
                    ("initialDataMs", false) => "Initial data ready",
                    _ => name,
                };
                ui.add_space(12.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(label);
                    ui.monospace(format!("{elapsed} ms"));
                });
                ui.add(egui::ProgressBar::new(elapsed as f32 / total as f32).desired_height(5.0));
            }
        });
    }
}

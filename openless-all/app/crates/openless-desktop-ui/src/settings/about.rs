use super::Settings;
use crate::{ui as design, View};
use egui::{Button, RichText, Ui};
use serde_json::json;

const ABOUT: &str = "desktop_about";

fn links(ui: &mut Ui, label: &str, items: &[(&str, &str)]) {
    let width = ui.available_width();
    let buttons = |ui: &mut Ui| {
        ui.horizontal_wrapped(|ui| {
            for &(name, url) in items {
                if ui
                    .add(
                        Button::new(name)
                            .corner_radius(15)
                            .min_size(egui::vec2(74.0, 30.0))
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
    ui.add_space(9.0);
    if width < 430.0 {
        ui.label(label);
        buttons(ui);
    } else {
        ui.horizontal(|ui| {
            ui.add_sized(
                [(width * 0.30).min(220.0), 30.0],
                egui::Label::new(label).wrap(),
            );
            ui.vertical(buttons);
        });
    }
    ui.add_space(9.0);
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
        ui.add_space(20.0);
        ui.horizontal_wrapped(|ui| {
            if let Some(icon) = &self.app_icon {
                ui.add(egui::Image::from_texture(icon).fit_to_exact_size(egui::Vec2::splat(60.0)));
            }
            ui.vertical(|ui| {
                ui.label(RichText::new("OpenLess").font(design::semibold(19.0)));
                let tagline = view.t("settings.about.tagline");
                if let Some(version) = view.data(ABOUT)["version"].as_str() {
                    ui.weak(format!("{tagline} · v{}", version.trim_start_matches('v')));
                } else {
                    ui.weak(tagline);
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            crate::updates::check_button(ui, view, "stable");
            if view.data("get_update_channel") == "beta" {
                crate::updates::check_button(ui, view, "beta");
            }
        });
        ui.add_space(35.0);
        let lang = if view.locale == "zh-CN" { "zh" } else { "en" };
        let home = format!("https://openless.top/{lang}/");
        ui.separator();
        links(
            ui,
            view.t("aboutResources.website"),
            &[("openless.top ↗", &home)],
        );
        ui.separator();
        links(
            ui,
            view.t("aboutResources.docs"),
            &[(view.t("settings.about.docs"), &format!("{home}docs/"))],
        );
        ui.add_space(24.0);
        ui.separator();
        links(
            ui,
            view.t("modal.about.source"),
            &[("GitHub", "https://github.com/Open-Less/openless")],
        );
        ui.separator();
        links(
            ui,
            view.t("modal.about.feedback"),
            &[(
                "GitHub Issues ↗",
                "https://github.com/Open-Less/openless/issues",
            )],
        );
        ui.separator();
        links(
            ui,
            view.t("modal.about.qq"),
            &[(view.t("settings.about.qq"), &format!("{home}#qq-support"))],
        );
        ui.separator();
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
                ("Rare UI · Toast", "https://www.rareui.com/components/toast"),
                (
                    "Rare UI · Prompt Box",
                    "https://rareui.com/components/promptbox",
                ),
                ("Kubai Icons", "https://icons.kubai.design/"),
            ],
        );
        ui.add_space(18.0);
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

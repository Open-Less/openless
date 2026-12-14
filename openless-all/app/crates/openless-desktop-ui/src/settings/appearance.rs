use super::{
    controls::{group, row},
    Settings,
};
use crate::{ui as design, View};
use egui::{Context, FontFamily, Id, TextStyle, Ui};
use serde_json::{json, Value};

const ABOUT: &str = "desktop_about";
const SAVE: &str = "desktop_set_typography";
const LANGUAGES: [(&str, &str); 9] = [
    ("system", "settings.language.followSystem"),
    ("zh-CN", "settings.language.zh"),
    ("zh-TW", "settings.language.zhTW"),
    ("en", "settings.language.en"),
    ("ja", "settings.language.ja"),
    ("ko", "settings.language.ko"),
    ("es", "settings.language.es"),
    ("fr", "settings.language.fr"),
    ("de", "settings.language.de"),
];

fn typography(ctx: &Context) -> Value {
    ctx.data(|data| data.get_temp::<Value>(Id::unique("desktop-typography")))
        .unwrap_or_else(||json!({
            "version":1,
            "fonts":{"ui":"system","body":"system","title":"system","numbers":"system","code":"mono"},
            "width":"comfortable"
        }))
}

fn family(ctx: &Context, id: &str) -> FontFamily {
    if id == "system" {
        return FontFamily::Proportional;
    }
    if id == "mono" {
        return FontFamily::Monospace;
    }
    // Resolve only known installed files. Other scripts still use the native fallback provider.
    let paths: &[&str] = match id {
        "humanist" => &[
            "/System/Library/Fonts/Avenir Next.ttc",
            r"C:\Windows\Fonts\aptos.ttf",
            "/usr/share/fonts/truetype/lato/Lato-Regular.ttf",
        ],
        "cjk" => &[
            r"C:\Windows\Fonts\msyh.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        ],
        "serif" => &[
            "/System/Library/Fonts/Supplemental/Georgia.ttf",
            r"C:\Windows\Fonts\georgia.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf",
        ],
        "song" => &[
            "/System/Library/Fonts/Supplemental/Songti.ttc",
            r"C:\Windows\Fonts\simsun.ttc",
            "/usr/share/fonts/opentype/noto/NotoSerifCJK-Regular.ttc",
        ],
        "menlo" => &[
            "/System/Library/Fonts/Menlo.ttc",
            r"C:\Windows\Fonts\consola.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        ],
        _ => return FontFamily::Proportional,
    };
    let name = format!("openless-typography-{id}");
    let family = FontFamily::Name(name.clone().into());
    let loaded = Id::unique(&name);
    if ctx.data(|data| data.get_temp::<bool>(loaded)) != Some(true) {
        let Some(bytes) = paths
            .iter()
            .map(std::path::Path::new)
            .filter(|path| path.is_absolute())
            .find_map(|path| std::fs::read(path).ok())
        else {
            return if id == "menlo" {
                FontFamily::Monospace
            } else {
                FontFamily::Proportional
            };
        };
        ctx.add_font(egui::FontInsert {
            name,
            data: egui::FontData::from_owned(bytes),
            families: vec![egui::InsertFontFamily {
                family: family.clone(),
                priority: egui::FontPriority::Highest,
            }],
        });
        ctx.data_mut(|data| data.insert_temp(loaded, true));
    }
    family
}

fn apply(ctx: &Context, value: Value) {
    let previous = typography(ctx);
    if previous == value {
        return;
    }
    if previous["fonts"] != value["fonts"] {
        let fonts = &value["fonts"];
        let body = family(ctx, fonts["body"].as_str().unwrap_or("system"));
        let ui = family(ctx, fonts["ui"].as_str().unwrap_or("system"));
        let heading = family(ctx, fonts["title"].as_str().unwrap_or("system"));
        // Fonts registered after layout become available on the next pass.
        ctx.data_mut(|data| {
            data.insert_temp(Id::unique("settings-next-fonts"), (body, ui, heading))
        });
    }
    ctx.data_mut(|data| data.insert_temp(Id::unique("desktop-typography"), value));
    ctx.request_repaint();
}

fn install_pending_fonts(ctx: &Context) {
    let key = Id::unique("settings-next-fonts");
    let pending = ctx.data_mut(|data| {
        let value = data.get_temp::<(FontFamily, FontFamily, FontFamily)>(key);
        if value.is_some() {
            data.remove::<(FontFamily, FontFamily, FontFamily)>(key);
        }
        value
    });
    if let Some((body, ui, heading)) = pending {
        ctx.all_styles_mut(|style| {
            for (role, selected) in [
                (TextStyle::Body, &body),
                (TextStyle::Small, &body),
                (TextStyle::Button, &ui),
                (TextStyle::Heading, &heading),
            ] {
                let fallback = match role {
                    TextStyle::Button => design::medium(14.0).family,
                    TextStyle::Heading => design::semibold(25.0).family,
                    _ => FontFamily::Proportional,
                };
                if let Some(font) = style.text_styles.get_mut(&role) {
                    font.family = if *selected == FontFamily::Proportional {
                        fallback
                    } else {
                        selected.clone()
                    };
                }
            }
        });
        ctx.request_repaint();
    }
}

fn select(ui: &mut Ui, id: &str, current: &str, options: &[(&str, &str)]) -> String {
    let mut next = current.to_owned();
    let title = options
        .iter()
        .find(|(value, _)| *value == current)
        .unwrap_or(&options[0])
        .1;
    egui::ComboBox::from_id_salt(id)
        .width(ui.available_width().min(280.0))
        .truncate()
        .selected_text(title)
        .show_ui(ui, |ui| {
            for &(value, label) in options {
                ui.selectable_value(&mut next, value.to_owned(), label);
            }
        });
    next
}

impl Settings {
    pub(crate) fn apply_typography(&self, ctx: &Context, view: &mut View<'_>) {
        install_pending_fonts(ctx);
        view.read(ABOUT);
        let revision = view.revision(ABOUT);
        let id = Id::unique("settings-typography-revision");
        if revision == 0 || ctx.data(|data| data.get_temp::<u64>(id)) == Some(revision) {
            return;
        }
        ctx.data_mut(|data| data.insert_temp(id, revision));
        let value = &view.data(ABOUT)["typography"];
        if value["version"] == 1 && value["fonts"].is_object() {
            apply(ctx, value.clone());
        }
    }

    pub(crate) fn reading_width(ctx: &Context) -> f32 {
        match typography(ctx)["width"].as_str() {
            Some("narrow") => 760.0,
            Some("wide") => 1220.0,
            _ => 1000.0,
        }
    }

    pub(crate) fn guide_language(ui: &mut Ui, view: &mut View<'_>) {
        let snapshot = view.data(crate::INTERFACE);
        let enabled = snapshot.is_object()
            && !view.busy(crate::SAVE_INTERFACE)
            && !view.loading(crate::INTERFACE);
        let languages = LANGUAGES.map(|(tag, key)| (tag, view.t(key)));
        ui.add_enabled_ui(enabled, |ui| {
            ui.set_width(160.0);
            let locale = select(ui, "guide-language", view.locale, &languages[1..]);
            if locale != view.locale {
                view.run(
                    crate::SAVE_INTERFACE,
                    json!({"locale":locale,"fontScale":snapshot["preferences"]["fontScale"].as_str().unwrap_or("large"),"expectedRevision":snapshot["revision"]}),
                    &[crate::INTERFACE],
                );
            }
        });
    }

    fn interface_controls(&mut self, ui: &mut Ui, view: &mut View<'_>) {
        let snapshot = view.data(crate::INTERFACE);
        let prefs = &snapshot["preferences"];
        let current = prefs["locale"].as_str().unwrap_or("system");
        let scale = prefs["fontScale"].as_str().unwrap_or("large");
        let mut locale = current.to_owned();
        let mut size = scale.to_owned();
        let enabled = snapshot.is_object()
            && !view.busy(crate::SAVE_INTERFACE)
            && !view.loading(crate::INTERFACE);
        let mut device = typography(ui.ctx());
        let fonts = [
            ("system", view.t("uiRefinement.native")),
            ("humanist", "Avenir Next · Aptos"),
            ("cjk", "PingFang · 苹方 / 微软雅黑"),
            ("serif", "New York · Georgia"),
            ("song", "Songti · 宋体"),
            ("mono", "SF Mono · Cascadia Code"),
            ("menlo", "Menlo · Consolas"),
        ];
        let writable = !view.busy(SAVE) && !view.loading(ABOUT);
        group(ui, view.t("uiRefinement.typography"), false, |ui| {
            ui.add_enabled_ui(writable, |ui| {
                let family = device["fonts"]["ui"].as_str().unwrap_or("system");
                let next = row(
                    ui,
                    view.t("uiRefinement.family"),
                    Some(view.t("uiRefinement.fontHint")),
                    |ui| select(ui, "font-family", family, &fonts),
                );
                if next != family {
                    for role in ["ui", "body", "title", "numbers"] {
                        device["fonts"][role] = json!(next);
                    }
                }
            });
            ui.add_enabled_ui(enabled, |ui| {
                size = row(ui, view.t("uiRefinement.fontSize"), None, |ui| {
                    select(
                        ui,
                        "font-scale",
                        scale,
                        &[("small", "90%"), ("medium", "100%"), ("large", "110%")],
                    )
                });
            });
            ui.add_enabled_ui(writable, |ui| {
                let width = device["width"].as_str().unwrap_or("comfortable");
                let next = row(ui, view.t("uiRefinement.width"), None, |ui| {
                    select(
                        ui,
                        "reading-width",
                        width,
                        &[
                            ("narrow", view.t("uiRefinement.narrow")),
                            ("comfortable", view.t("uiRefinement.comfortable")),
                            ("wide", view.t("uiRefinement.wide")),
                        ],
                    )
                });
                device["width"] = Value::from(next);
            });
        });
        if device != typography(ui.ctx()) {
            if view.data(ABOUT).get("typography").is_some() {
                view.run(SAVE, json!({"typography":device}), &[ABOUT]);
            } else {
                apply(ui.ctx(), device);
            }
        }
        let options = LANGUAGES.map(|(tag, key)| (tag, view.t(key)));
        ui.add_enabled_ui(enabled, |ui| {
            locale = row(ui, view.t("settings.language.title"), None, |ui| {
                select(ui, "interface-language", current, &options)
            });
        });
        if locale != current || size != scale {
            view.run(
                crate::SAVE_INTERFACE,
                json!({"locale":locale,"fontScale":size,"expectedRevision":snapshot["revision"]}),
                &[crate::INTERFACE],
            );
        }
    }

    pub(in crate::settings) fn appearance(&mut self, ui: &mut Ui, view: &mut View<'_>) {
        group(ui, view.t("settings.theme.title"), false, |ui| {
            self.choice(
                ui,
                view,
                "/themeMode",
                "settings.theme.label",
                &[
                    ("system", "settings.theme.system"),
                    ("light", "settings.theme.light"),
                    ("dark", "settings.theme.dark"),
                ],
            );
            self.toggle(
                ui,
                view,
                "/showOverviewActivityHeatmap",
                "settings.theme.activityHeatmapLabel",
                None,
            );
        });
        self.interface_controls(ui, view);
    }
}

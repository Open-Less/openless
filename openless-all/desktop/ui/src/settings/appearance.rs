use crate::{
    locale::{LANGUAGES, Language},
    shell::Workspace,
    widgets::*,
};
use gpui::{prelude::*, *};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::Path};

const FONTS: &[(&str, &str, &[&str])] = &[
    ("system", "", &[]),
    (
        "humanist",
        "Avenir Next · Aptos",
        &["Avenir Next", "Aptos", "Carlito"],
    ),
    (
        "cjk",
        "PingFang · Microsoft YaHei",
        &["PingFang SC", "Microsoft YaHei", "Noto Sans CJK SC"],
    ),
    (
        "serif",
        "New York · Georgia",
        &[
            "New York",
            "Georgia",
            "Songti SC",
            "Noto Serif",
            "DejaVu Serif",
        ],
    ),
    (
        "song",
        "Songti · SimSun",
        &["Songti SC", "SimSun", "Noto Serif CJK SC"],
    ),
    (
        "mono",
        "SF Mono · Cascadia Code",
        &["SF Mono", "Cascadia Code", "Consolas", "DejaVu Sans Mono"],
    ),
    (
        "menlo",
        "Menlo · Consolas",
        &["Menlo", "Consolas", "Liberation Mono"],
    ),
];

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
struct Fonts {
    ui: String,
    body: String,
    title: String,
    code: String,
    numbers: String,
}
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct Typography {
    version: u8,
    fonts: Fonts,
    width: String,
}
impl Default for Typography {
    fn default() -> Self {
        Self {
            version: 1,
            fonts: Fonts {
                ui: "system".into(),
                body: "system".into(),
                title: "system".into(),
                code: "mono".into(),
                numbers: "system".into(),
            },
            width: "comfortable".into(),
        }
    }
}
impl Typography {
    fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > 16384 {
            return None;
        }
        let value: Self = serde_json::from_slice(bytes).ok()?;
        let f = &value.fonts;
        (value.version == 1
            && matches!(value.width.as_str(), "comfortable" | "narrow" | "wide")
            && [&f.ui, &f.body, &f.title, &f.code, &f.numbers]
                .into_iter()
                .all(|name| FONTS.iter().any(|(id, _, _)| id == name)))
        .then_some(value)
    }
    pub(crate) fn load(path: &Path) -> Self {
        let path = path.join("typography.json");
        if path.metadata().is_ok_and(|m| m.len() <= 16384)
            && let Ok(data) = std::fs::read(&path)
            && let Some(prefs) = Self::parse(&data)
        {
            return prefs;
        }
        Self::default()
    }
    fn write(&self, dir: &Path) -> anyhow::Result<()> {
        use openless_core::fs_ops;
        let temporary = dir.join(format!(".typography-{}.tmp", uuid::Uuid::new_v4()));
        let destination = dir.join("typography.json");
        if let Err(e) = fs_ops::atomic_write(&temporary, &destination, &serde_json::to_vec(self)?) {
            let _ = fs_ops::remove_file(&temporary);
            return Err(e.into());
        }
        fs_ops::sync_directory(dir)?;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct InterfaceBoot {
    pub(crate) locale: String,
    pub(crate) scale: String,
}

impl InterfaceBoot {
    fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > 512 {
            return None;
        }
        let value: Self = serde_json::from_slice(bytes).ok()?;
        (!value.locale.is_empty()
            && value.locale.len() <= 32
            && matches!(value.scale.as_str(), "small" | "medium" | "large"))
        .then_some(value)
    }

    pub(crate) fn load(dir: &Path) -> Option<Self> {
        let path = dir.join("interface-boot.json");
        if path.metadata().is_ok_and(|m| m.len() <= 512)
            && let Ok(data) = std::fs::read(&path)
        {
            return Self::parse(&data);
        }
        None
    }

    pub(crate) fn write(&self, dir: &Path) -> anyhow::Result<()> {
        use openless_core::fs_ops;
        let temporary = dir.join(format!(".interface-boot-{}.tmp", uuid::Uuid::new_v4()));
        let destination = dir.join("interface-boot.json");
        if let Err(e) = fs_ops::atomic_write(&temporary, &destination, &serde_json::to_vec(self)?) {
            let _ = fs_ops::remove_file(&temporary);
            return Err(e.into());
        }
        let _ = fs_ops::sync_directory(dir);
        Ok(())
    }
}

#[derive(Default)]
pub struct Appearance {
    stored: Typography,
    committed: Typography,
    pub(crate) fonts: Typefaces,
    installed: Option<HashSet<String>>,
    writing_font: bool,
    pub(crate) ui_write: bool,
    pub(crate) generation: u64,
    error: Option<SharedString>,
}
impl Appearance {
    pub(crate) fn font_pending(&self) -> bool {
        self.writing_font
    }
    pub fn saving(&self) -> bool {
        self.writing_font || self.ui_write
    }
    pub(crate) fn apply(&mut self, value: Typography, cx: &App) {
        self.committed = value.clone();
        self.preview(value, cx);
    }
    fn preview(&mut self, value: Typography, cx: &App) {
        self.stored = value;
        let defaults = Typefaces::default();
        if self.stored.fonts == Typography::default().fonts {
            self.fonts = defaults;
            return;
        }
        let installed = self
            .installed
            .get_or_insert_with(|| cx.text_system().all_font_names().into_iter().collect());
        let resolve = |key: &str| {
            FONTS
                .iter()
                .find(|(id, _, _)| *id == key)
                .and_then(|(_, _, list)| {
                    list.iter().copied().find(|name| installed.contains(*name))
                })
        };
        let f = &self.stored.fonts;
        let ui = resolve(&f.ui).unwrap_or(defaults.ui);
        self.fonts = Typefaces {
            ui,
            body: resolve(&f.body).unwrap_or(ui),
            title: resolve(&f.title).unwrap_or(ui),
            numbers: resolve(&f.numbers).unwrap_or(ui),
            code: if f.code == "system" {
                ui
            } else {
                resolve(&f.code).unwrap_or(defaults.code)
            },
        };
    }
}

impl Workspace {
    fn change_typography(&mut self, value: Typography, cx: &mut Context<Self>) {
        self.settings.appearance.preview(value, cx);
        self.flush_typography(cx);
        cx.notify();
    }
    fn flush_typography(&mut self, cx: &mut Context<Self>) {
        let appearance = &mut self.settings.appearance;
        if appearance.writing_font || appearance.stored == appearance.committed {
            return;
        }
        appearance.writing_font = true;
        let dir = self.desktop.core.config().data_dir.clone();
        let value = appearance.stored.clone();
        let saved = value.clone();
        self.work(
            cx,
            async move { tokio::task::spawn_blocking(move || saved.write(&dir)).await? },
            move |s, result, cx| {
                let err_msg = s.t("uiRefinement.storageError");
                let state = &mut s.settings.appearance;
                state.writing_font = false;
                if result.is_ok() {
                    state.committed = value;
                    state.error = None;
                } else if state.stored == value {
                    state.preview(state.committed.clone(), cx);
                    state.error = Some(err_msg);
                }
                s.flush_typography(cx);
                s.finish_save(cx);
            },
        );
    }
    pub fn set_interface(&mut self, locale: String, scale: String, cx: &mut Context<Self>) {
        if self.locale == locale && self.scale == scale {
            return;
        }
        self.scale = scale;
        self.locale = locale;
        self.lang = Language::new(&self.locale);
        gpui_component::set_locale(self.lang.code);
        self.sync_tray();
        self.update_remote(cx);
        self.reset_input("search");
        self.settings.appearance.generation += 1;
        self.flush_interface(cx);
        cx.notify();
    }
    fn flush_interface(&mut self, cx: &mut Context<Self>) {
        if self.settings.appearance.ui_write {
            return;
        }
        self.settings.appearance.ui_write = true;
        let generation = self.settings.appearance.generation;
        let core = self.desktop.core.clone();
        let revision = self.revision.clone();
        let locale = self.locale.clone();
        let scale = self.scale.clone();
        let dir = core.config().data_dir.clone();
        let boot = InterfaceBoot {
            locale: locale.clone(),
            scale: scale.clone(),
        };
        let conflict_msg = self.t("desktop.interfaceConflict").to_string();
        self.work(
            cx,
            async move {
                let _ = tokio::task::spawn_blocking(move || boot.write(&dir)).await;
                core.cloud_sync_e2ee_set_ui_preferences_checked(
                    locale.clone(),
                    scale.clone(),
                    revision,
                )
                .await?;
                let latest = core.cloud_sync_e2ee_get_ui_preferences_snapshot().await?;
                let wrote = serde_json::to_value(latest.preferences)?;
                anyhow::ensure!(
                    wrote["locale"] == locale && wrote["fontScale"] == scale,
                    "{conflict_msg}"
                );
                Ok(latest.revision)
            },
            move |s, result, cx| {
                s.settings.appearance.ui_write = false;
                match result {
                    Ok(revision) => {
                        s.revision = revision;
                        s.settings.appearance.error = None;
                        if generation != s.settings.appearance.generation {
                            s.flush_interface(cx)
                        }
                    }
                    Err(error) => {
                        s.settings.appearance.error = Some(error.to_string().into());
                        s.reload(cx);
                    }
                }
                s.finish_save(cx)
            },
        )
    }
    pub(super) fn appearance_page(&self, cx: &Context<Self>) -> Div {
        let prefs = &self.prefs;
        let typography = &self.settings.appearance.stored;
        let p = self.p;
        let themes = [
            ("system", "settings.theme.system"),
            ("light", "settings.theme.light"),
            ("dark", "settings.theme.dark"),
        ];
        let current = serde_json::to_value(&prefs.theme_mode).unwrap_or_default();
        let segments = p.segments();
        let mode = segments
            .track()
            .children(themes.into_iter().map(|(id, key)| {
                segments
                    .item(key, self.t(key), current == id)
                    .on_press(self.click(cx, move |s, _, cx| s.edit("/themeMode", id, cx)))
            }));
        let fonts: Vec<_> = FONTS
            .iter()
            .map(|(id, name, _)| {
                (
                    if *id == "system" {
                        self.t("uiRefinement.native")
                    } else {
                        SharedString::from(*name)
                    },
                    *id == typography.fonts.ui,
                )
            })
            .collect();
        let current = fonts.iter().find(|e| e.1).unwrap_or(&fonts[0]).0.clone();
        let family = self.picker("font", current, fonts, cx, |s, index, _, cx| {
            let mut next = s.settings.appearance.stored.clone();
            let font = FONTS[index].0;
            let f = &mut next.fonts;
            f.ui = font.into();
            f.body = font.into();
            f.title = font.into();
            f.numbers = font.into();
            s.change_typography(next, cx)
        });
        let scales = [("small", "90%"), ("medium", "100%"), ("large", "110%")];
        let sizes = scales
            .iter()
            .map(|(id, label)| ((*label).into(), *id == self.scale))
            .collect::<Vec<_>>();
        let size = self.picker(
            "scale",
            scales
                .iter()
                .find(|e| e.0 == self.scale)
                .unwrap_or(&scales[2])
                .1,
            sizes,
            cx,
            move |s, i, _, cx| s.set_interface(s.locale.clone(), scales[i].0.into(), cx),
        );
        let widths = ["narrow", "comfortable", "wide"];
        let names = widths
            .iter()
            .map(|id| {
                (
                    self.t(&format!("uiRefinement.{id}")),
                    *id == typography.width,
                )
            })
            .collect::<Vec<_>>();
        let width = self.picker(
            "reading-width",
            names.iter().find(|e| e.1).unwrap_or(&names[1]).0.clone(),
            names,
            cx,
            move |s, i, _, cx| {
                let mut value = s.settings.appearance.stored.clone();
                value.width = widths[i].into();
                s.change_typography(value, cx)
            },
        );
        let mut locales = vec![(
            self.t("settings.language.followSystem"),
            self.locale == "system",
        )];
        locales.extend(
            LANGUAGES
                .iter()
                .map(|(code, name)| (SharedString::from(*name), *code == self.locale)),
        );
        let locale = self.picker(
            "locale",
            locales
                .iter()
                .find(|e| e.1)
                .unwrap_or(&locales[0])
                .0
                .clone(),
            locales,
            cx,
            |s, i, _, cx| {
                let code = if i == 0 { "system" } else { LANGUAGES[i - 1].0 };
                s.set_interface(code.into(), s.scale.clone(), cx)
            },
        );
        col()
            .gap(dp(14.))
            .child(crate::motion::Disclosure {
                id: "appearance-error".into(),
                body: self.settings.appearance.error.clone().map(|err| {
                    row()
                        .w_full()
                        .p(dp(12.))
                        .gap(dp(10.))
                        .rounded(radius::inner(radius::CARD, 16.))
                        .bg(p.red.opacity(0.08))
                        .child(paragraph(err, 13., p.red).flex_1())
                }),
            })
            .child(
                self.group_card("settings.theme.title")
                    .child(self.setting("settings.theme.label", "", mode))
                    .child(self.switch_row(
                        "/showOverviewActivityHeatmap",
                        "settings.theme.activityHeatmapLabel",
                        "",
                        prefs.show_overview_activity_heatmap,
                        cx,
                    )),
            )
            .child(
                self.group_card("uiRefinement.typography")
                    .child(self.setting("uiRefinement.family", "uiRefinement.fontHint", family))
                    .child(self.setting("uiRefinement.fontSize", "", size))
                    .child(self.setting("uiRefinement.width", "", width)),
            )
            .child(
                self.group_card("settings.language.title")
                    .child(self.setting("settings.language.label", "", locale)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::InterfaceBoot;

    #[test]
    fn interface_boot_cache_roundtrips_and_rejects_invalid_scale() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert!(InterfaceBoot::load(dir.path()).is_none());

        let boot = InterfaceBoot {
            locale: "zh-CN".into(),
            scale: "small".into(),
        };
        let bytes = serde_json::to_vec(&boot).expect("serialize boot cache");
        std::fs::write(dir.path().join("interface-boot.json"), &bytes).expect("write boot cache");
        let loaded = InterfaceBoot::load(dir.path()).expect("read boot cache");
        assert_eq!(loaded, boot);

        std::fs::write(
            dir.path().join("interface-boot.json"),
            br#"{"locale":"en","scale":"giant"}"#,
        )
        .expect("write invalid boot cache");
        assert!(InterfaceBoot::load(dir.path()).is_none());
        assert!(InterfaceBoot::parse(&vec![b' '; 513]).is_none());
    }
}

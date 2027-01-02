extern crate openless_facade;
use super::*;
use crate::std::sync::{Arc, LazyLock, OnceLock};
use openless_facade::lifecycle::{FontFamily, Fonts};

#[derive(Clone, Copy)]
pub(super) struct Faces {
    pub ui: &'static str,
    pub body: &'static str,
    pub title: &'static str,
    pub code: &'static str,
    pub numbers: &'static str,
}

impl Faces {
    pub(super) fn resolve(settings: Fonts, cx: &Context<Surface>) -> Self {
        static INSTALLED: OnceLock<Vec<String>> = OnceLock::new();
        let family = |id: FontFamily, fallback| {
            let candidates: &[&'static str] = match id {
                FontFamily::System => return fallback,
                FontFamily::Humanist => &["Avenir Next", "Aptos", "Carlito"],
                FontFamily::Cjk => &["PingFang SC", "Microsoft YaHei", "Noto Sans CJK SC"],
                FontFamily::Serif => &[
                    "New York",
                    "Georgia",
                    "Songti SC",
                    "Noto Serif",
                    "DejaVu Serif",
                ],
                FontFamily::Song => &["Songti SC", "SimSun", "Noto Serif CJK SC"],
                FontFamily::Mono => &["SF Mono", "Cascadia Code", "Consolas", "DejaVu Sans Mono"],
                FontFamily::Menlo => &["Menlo", "Consolas", "Liberation Mono"],
            };
            let names = INSTALLED.get_or_init(|| cx.text_system().all_font_names());
            candidates
                .iter()
                .copied()
                .find(|candidate| names.iter().any(|f| f == candidate))
                .unwrap_or(fallback)
        };
        let ui = family(settings.ui, tokens::SYSTEM_FONT);
        let mono = if cfg!(target_os = "macos") {
            "Menlo"
        } else if cfg!(windows) {
            "Consolas"
        } else {
            "DejaVu Sans Mono"
        };
        Self {
            ui,
            body: family(settings.body, ui),
            title: family(settings.title, ui),
            numbers: family(settings.numbers, ui),
            code: if settings.code == FontFamily::System {
                ui
            } else {
                family(settings.code, mono)
            },
        }
    }
}

pub(super) fn tabular<E: Styled>(mut text: E) -> E {
    static FEATURES: LazyLock<gpui::FontFeatures> =
        LazyLock::new(|| gpui::FontFeatures(Arc::new(crate::std::vec![("tnum".into(), 1)])));
    text.text_style()
        .get_or_insert_with(Default::default)
        .font_features = Some(FEATURES.clone());
    text
}

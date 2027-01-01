use crate::ui::ToastTone;
mod cards;
mod editor;
mod files;
mod marketplace;
mod routing;
use crate::{
    shell::Workspace,
    ui::{ListDeleteCollapse, OverlayScroll, Popconfirm, SemanticText},
    widgets::*,
};
use gpui::{prelude::*, *};
use openless_core::{PolishMode, StylePack, StylePackKind, app_style_routing::AppStyleRouting};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};

static BUILTINS: LazyLock<Vec<StylePack>> = LazyLock::new(openless_core::builtin_style_packs);
static LEGACY: LazyLock<serde_json::Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/styles.json")).expect("legacy style metadata")
});

struct BuiltinLabels {
    source: &'static StylePack,
    key: &'static str,
    current: bool,
}

fn builtin_labels(pack: &StylePack) -> Option<BuiltinLabels> {
    if pack.kind != StylePackKind::Builtin {
        return None;
    }
    let source = BUILTINS.iter().find(|source| {
        source.base_mode == pack.base_mode
            && source.origin_pack_id == pack.origin_pack_id
            && source.origin_author_login == pack.origin_author_login
            && (source.id == pack.id
                || (source.id == openless_core::BUILTIN_INTENT_ID
                    && !pack.id.is_empty()
                    && !pack.id.starts_with("builtin.")
                    && pack.version == source.version
                    && pack.prompt == source.prompt
                    && pack.selection_prompt == source.selection_prompt
                    && pack.voice_edit_prompt == source.voice_edit_prompt
                    && pack.examples == source.examples
                    && pack.recommended_model == source.recommended_model))
    })?;
    let key = if source.id == openless_core::BUILTIN_INTENT_ID {
        "intent"
    } else {
        match source.base_mode {
            PolishMode::Raw => "raw",
            PolishMode::Light => "light",
            PolishMode::Formal => "formal",
            PolishMode::Structured => "structured",
        }
    };
    let current = pack.version == source.version;
    if !current
        && !LEGACY["versions"][key]
            .as_array()?
            .iter()
            .any(|version| version == pack.version.as_str())
    {
        return None;
    }
    Some(BuiltinLabels {
        source,
        key,
        current,
    })
}

fn narrow_detail(width: f32) -> bool {
    width - crate::shell::SIDEBAR_WIDTH_DP - 48. < 680.
}

#[derive(Default)]
pub struct Packs {
    removing: Option<(usize, StylePack)>,
    selection: bool,
    expanded: std::collections::HashSet<String>,
    overflow: std::collections::HashSet<String>,
    activating: bool,
    importing: bool,
    creating: bool,
    creating_opened: Option<std::time::Instant>,
    creating_epoch: u64,
    editor_epoch: u64,
    pub icons: HashMap<String, Arc<Image>>,
    pub apps: HashMap<String, Arc<Image>>,
    icon_request: u64,
    pub(crate) routing: Option<AppStyleRouting>,
    route_revision: u64,
    route_cache: routing::RouteCache,
    member_scroll: UniformListScrollHandle,
    route_scope: routing::RouteScope,
    pub(crate) route_selected: Option<routing::RouteTarget>,
    pub(crate) route_detail_open: bool,
    route_busy: bool,
    route_pending: Option<bool>,
    route_local_at: Option<std::time::Instant>,
    route_net_at: Option<std::time::Instant>,
    route_error: bool,
    route_initial_error: Option<SharedString>,
    pub market: marketplace::Market,
    editor: Option<editor::Editor>,
}

impl crate::locale::Language {
    pub fn style_label(&self, pack: &StylePack) -> SharedString {
        match builtin_labels(pack) {
            Some(labels) if pack.name == labels.source.name => {
                if labels.key == "intent" {
                    self.t("desktop.intentPack")
                } else {
                    self.mode(pack.base_mode)
                }
            }
            _ => pack.name.clone().into(),
        }
    }

    fn style_description(&self, pack: &StylePack) -> SharedString {
        if let Some(labels) = builtin_labels(pack) {
            let key = labels.key;
            if labels.current && pack.description == labels.source.description {
                return if key == "intent" {
                    self.t("desktop.intentDescription")
                } else {
                    self.t(&format!("style.modes.{key}.desc"))
                };
            }
            if !labels.current
                && LEGACY["descriptions"][key]
                    .as_array()
                    .is_some_and(|values| values.iter().any(|v| v == pack.description.as_str()))
            {
                return self.t(&format!("desktop.legacyStyleDescriptions.{key}"));
            }
        }
        pack.description.clone().into()
    }

    fn style_tag(&self, pack: &StylePack, index: usize) -> SharedString {
        let tag = &pack.tags[index];
        if let Some(labels) = builtin_labels(pack) {
            // A custom tag list may reuse a shipped word in a different context.
            if labels.current && pack.tags == labels.source.tags {
                return self.t(&format!("desktop.styleTags.{}.{index}", labels.key));
            }
            if !labels.current
                && let Some(key) = LEGACY["tags"][labels.key][tag.as_str()].as_str()
            {
                return self.t(key);
            }
        }
        tag.clone().into()
    }
}

impl Workspace {
    pub fn style_label(&self, pack: &StylePack) -> SharedString {
        self.lang.style_label(pack)
    }
    pub fn fetch_icons(&mut self, cx: &mut Context<Self>) {
        let authors: Vec<String> = self
            .styles
            .iter()
            .filter_map(|pack| pack.origin_author_login.clone())
            .collect();
        for author in authors {
            self.prefetch_avatar(&author, None, cx);
        }
        let keys = self
            .styles
            .iter()
            .filter(|pack| pack.icon_path.is_some())
            .map(|pack| pack.id.clone())
            .collect::<Vec<_>>();
        self.packs.icon_request += 1;
        let seq = self.packs.icon_request;
        if keys.is_empty() {
            self.packs.icons.clear();
            return;
        }
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move {
                let mut icons = HashMap::new();
                for key in keys {
                    if let Ok(Some(icon)) = core.read_style_pack_icon_bytes(&key)
                        && let Some(format) = ImageFormat::from_mime_type(icon.mime_type())
                    {
                        icons.insert(key, Arc::new(Image::from_bytes(format, icon.into_bytes())));
                    }
                }
                Ok(icons)
            },
            move |s, result, _| {
                if s.packs.icon_request == seq
                    && let Ok(icons) = result
                {
                    s.packs.icons = icons;
                }
            },
        );
    }
    fn activate_style(&mut self, id: String, cx: &mut Context<Self>) {
        if self.packs.activating {
            return;
        }
        if self.packs.selection {
            self.edit("/selectionPolishStylePackId", id, cx);
            return;
        }
        self.activate_dictation_style(id, cx);
    }

    pub(super) fn activate_dictation_style(&mut self, id: String, cx: &mut Context<Self>) {
        if self.packs.activating {
            return;
        }
        self.packs.activating = true;
        cx.notify();
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move { Ok(core.activate_style_pack(&id)?) },
            |s, r, cx| {
                s.packs.activating = false;
                if let Err(e) = r {
                    s.toast_status(
                        crate::error_map::map_toast(
                            &s.lang,
                            crate::error_map::ErrorScope::Generic,
                            &e.to_string(),
                        ),
                        ToastTone::Error,
                        cx,
                    );
                }
            },
        );
    }
}

pub(crate) fn png_data(url: &str) -> Option<Arc<Image>> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let raw = url.strip_prefix("data:image/png;base64,")?;
    if raw.len() > 96_000 {
        return None;
    }
    let bytes = STANDARD.decode(raw).ok()?;
    Some(Arc::new(Image::from_bytes(ImageFormat::Png, bytes)))
}

#[cfg(test)]
mod tests {
    use super::builtin_labels;
    use crate::locale::{LANGUAGES, Language};
    use openless_core::StylePackKind;

    #[test]
    fn builtin_labels_are_localized_only_for_exact_fields_and_verified_origins() {
        let en = Language::new("en");
        for mut pack in openless_core::builtin_style_packs() {
            let labels = builtin_labels(&pack).unwrap();
            let key = labels.key;
            for &(code, _) in LANGUAGES {
                let lang = Language::new(code);
                let (name, desc) = if key == "intent" {
                    (lang.t("desktop.intentPack"), lang.t("desktop.intentDescription"))
                } else {
                    (lang.mode(pack.base_mode), lang.t(&format!("style.modes.{key}.desc")))
                };
                assert_eq!(lang.style_label(&pack), name);
                assert_eq!(lang.style_description(&pack), desc);
                for i in 0..pack.tags.len() {
                    assert_eq!(
                        lang.style_tag(&pack, i),
                        lang.t(&format!("desktop.styleTags.{key}.{i}"))
                    );
                }
            }
            let mut copy = pack.clone();
            copy.kind = StylePackKind::Imported;
            assert!(builtin_labels(&copy).is_none());
            copy = pack.clone();
            copy.version = "99.0.0".into();
            assert!(builtin_labels(&copy).is_none());
            copy = pack.clone();
            copy.id = "imported.alias".into();
            if key == "intent" {
                assert_eq!(en.style_label(&copy), en.style_label(&pack));
                copy.prompt.push('!');
                assert!(builtin_labels(&copy).is_none());
                copy = pack.clone();
                copy.origin_author_login = Some("other".into());
                assert!(builtin_labels(&copy).is_none());
                copy = pack.clone();
                copy.origin_pack_id = None;
            }
            assert!(builtin_labels(&copy).is_none());
            pack.name.push(' ');
            pack.description.push('!');
            pack.tags[0] = "强纠错".into();
            assert_eq!(en.style_label(&pack).to_string(), pack.name);
            assert_eq!(en.style_description(&pack).to_string(), pack.description);
            for i in 0..pack.tags.len() {
                assert_eq!(en.style_tag(&pack, i).to_string(), pack.tags[i]);
            }
        }
    }

    #[test]
    fn narrow_style_editor_and_market_preview_leave_room_for_the_sidebar() {
        assert!(super::narrow_detail(800.));
        assert!(super::narrow_detail(953.9));
        assert!(!super::narrow_detail(954.));
        assert!(!super::narrow_detail(1200.));
    }
}

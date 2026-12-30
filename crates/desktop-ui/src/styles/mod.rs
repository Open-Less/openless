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

static DEFAULTS: LazyLock<serde_json::Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/styles.json")).expect("style metadata")
});
static INTENT: LazyLock<StylePack> = LazyLock::new(openless_core::builtin_intent_pack);

fn shipped_intent(pack: &StylePack) -> bool {
    pack.kind == StylePackKind::Builtin && pack.id == openless_core::BUILTIN_INTENT_ID
}

fn mode_key(mode: PolishMode) -> &'static str {
    match mode {
        PolishMode::Raw => "raw",
        PolishMode::Light => "light",
        PolishMode::Formal => "formal",
        PolishMode::Structured => "structured",
    }
}
fn original(pack: &StylePack) -> bool {
    pack.kind == StylePackKind::Builtin
        && pack.id == openless_core::builtin_style_pack_id(pack.base_mode)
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
    route_removal: Option<(routing::RouteTarget, AppStyleRouting)>,
    member_scroll: UniformListScrollHandle,
    route_scope: routing::RouteScope,
    route_show_all: bool,
    route_busy: bool,
    route_pending: Option<bool>,
    route_local_at: Option<std::time::Instant>,
    route_net_at: Option<std::time::Instant>,
    route_error: bool,
    route_initial_error: Option<SharedString>,
    pub(crate) member: Option<String>,
    pub market: marketplace::Market,
    editor: Option<editor::Editor>,
}

impl crate::locale::Language {
    pub fn style_label(&self, pack: &StylePack) -> SharedString {
        if shipped_intent(pack) && pack.name == INTENT.name {
            self.t("desktop.intentPack")
        } else if original(pack) && DEFAULTS["names"][mode_key(pack.base_mode)] == pack.name.trim()
        {
            self.mode(pack.base_mode)
        } else {
            pack.name.trim().to_string().into()
        }
    }
}

impl Workspace {
    pub fn style_label(&self, pack: &StylePack) -> SharedString {
        self.lang.style_label(pack)
    }
    fn style_description(&self, pack: &StylePack) -> SharedString {
        let mode = mode_key(pack.base_mode);
        if shipped_intent(pack) && pack.description == INTENT.description {
            self.t("desktop.intentDescription")
        } else if original(pack)
            && DEFAULTS["descriptions"][mode]
                .as_array()
                .is_some_and(|list| list.iter().any(|d| d == pack.description.trim()))
        {
            self.t(&format!("style.modes.{mode}.desc"))
        } else {
            pack.description.clone().into()
        }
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
                    s.toast(
                        crate::error_map::map_toast(
                            &s.lang,
                            crate::error_map::ErrorScope::Generic,
                            &e.to_string(),
                        ),
                        true,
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
    #[test]
    fn narrow_style_editor_and_market_preview_leave_room_for_the_sidebar() {
        assert!(super::narrow_detail(800.));
        assert!(super::narrow_detail(953.9));
        assert!(!super::narrow_detail(954.));
        assert!(!super::narrow_detail(1200.));
    }
}

pub(crate) use crate::access::Accessible;
pub(crate) use crate::empty::{
    EmptyAction, EmptyKind, EmptySize, EmptyState, Wireframe,
};
pub(crate) use crate::error_map::ErrorScope;
pub(crate) use crate::hover::{HoverExt, Placement};
use crate::ui::{ScrollbarVisibility, control_height, space, type_size};
use gpui::{prelude::*, *};
use std::{borrow::Cow, collections::HashMap, sync::LazyLock};

pub(crate) static TABULAR: LazyLock<FontFeatures> =
    LazyLock::new(|| FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])));

static GLYPHS: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/icons.json")).expect("Lucide artwork")
});
static DUOTONE: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/duotone-icons.json"))
        .expect("Kubai duotone artwork")
});
static APP_ICON_PATHS: LazyLock<HashMap<String, SharedString>> = LazyLock::new(|| {
    GLYPHS
        .keys()
        .map(|k| (k.clone(), SharedString::from(format!("app/{k}.svg"))))
        .collect()
});
static DUOTONE_ICON_PATHS: LazyLock<HashMap<String, SharedString>> = LazyLock::new(|| {
    DUOTONE
        .keys()
        .map(|k| (k.clone(), SharedString::from(format!("duotone/{k}.svg"))))
        .collect()
});

#[derive(Hash, PartialEq, Eq)]
struct TextWidthKey {
    font_ptr: usize,
    weight_bits: u32,
    size_bits: u32,
    rem_bits: u32,
    text: SharedString,
}

thread_local! {
    static TEXT_WIDTH_CACHE: std::cell::RefCell<HashMap<TextWidthKey, f32>> =
        std::cell::RefCell::new(HashMap::with_capacity(256));
}

pub struct Artwork;
impl Artwork {
    fn component_icon(name: &str) -> Option<&'static [u8]> {
        Some(match name {
            "asterisk" => br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M12 6v12"/><path d="M17.196 9 6.804 15"/><path d="m6.804 9 10.392 6"/></svg>"#,
            "case-sensitive" => br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="m2 16 4.039-9.69a.5.5 0 0 1 .923 0L11 16"/><path d="M22 9v7"/><path d="M3.304 13h6.392"/><circle cx="18.5" cy="12.5" r="3.5"/></svg>"#,
            "chevron-down" => br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="m6 9 6 6 6-6"/></svg>"#,
            "chevron-left" => br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="m15 18-6-6 6-6"/></svg>"#,
            "chevron-right" => br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="m9 18 6-6-6-6"/></svg>"#,
            "circle-check" => br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><path d="m9 12 2 2 4-4"/></svg>"#,
            "circle-x" => br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><path d="m15 9-6 6"/><path d="m9 9 6 6"/></svg>"#,
            "external-link" => br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M15 3h6v6"/><path d="M10 14 21 3"/><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/></svg>"#,
            "eye-off" => br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M10.733 5.076a10.744 10.744 0 0 1 11.205 6.575 1 1 0 0 1 0 .696 10.747 10.747 0 0 1-1.444 2.49"/><path d="M14.084 14.158a3 3 0 0 1-4.242-4.242"/><path d="M17.479 17.499a10.75 10.75 0 0 1-15.417-5.151 1 1 0 0 1 0-.696 10.75 10.75 0 0 1 4.446-5.143"/><path d="m2 2 20 20"/></svg>"#,
            "loader" => br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2v4"/><path d="m16.2 7.8 2.9-2.9"/><path d="M18 12h4"/><path d="m16.2 16.2 2.9 2.9"/><path d="M12 18v4"/><path d="m4.9 19.1 2.9-2.9"/><path d="M2 12h4"/><path d="m4.9 4.9 2.9 2.9"/></svg>"#,
            "minus" => br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h14"/></svg>"#,
            "replace" => br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M14 4a2 2 0 0 1 2-2"/><path d="M16 10a2 2 0 0 1-2-2"/><path d="M20 2a2 2 0 0 1 2 2"/><path d="M22 8a2 2 0 0 1-2 2"/><path d="m3 7 3 3 3-3"/><path d="M6 10V5a3 3 0 0 1 3-3h1"/><rect x="2" y="14" width="8" height="8" rx="2"/></svg>"#,
            "triangle-alert" => br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"/><path d="M12 9v4"/><path d="M12 17h.01"/></svg>"#,
            _ => return None,
        })
    }
}
impl AssetSource for Artwork {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(name) = path
            .strip_prefix("app/")
            .and_then(|n| n.strip_suffix(".svg"))
        {
            return Ok(GLYPHS.get(name).map(|s| Cow::Borrowed(s.as_bytes())));
        }
        if let Some(name) = path
            .strip_prefix("duotone/")
            .and_then(|n| n.strip_suffix(".svg"))
        {
            return Ok(DUOTONE.get(name).map(|s| Cow::Borrowed(s.as_bytes())));
        }
        if let Some(name) = path
            .strip_prefix("icons/")
            .and_then(|n| n.strip_suffix(".svg"))
        {
            return Ok(GLYPHS
                .get(name)
                .map(|s| Cow::Borrowed(s.as_bytes()))
                .or_else(|| Self::component_icon(name).map(Cow::Borrowed)));
        }
        if path == "app/logo.png" {
            return Ok(Some(Cow::Borrowed(include_bytes!("../../../shared/assets/desktop/icon.png"))));
        }
        Ok(None)
    }
    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

#[derive(Clone, Copy)]
pub struct Typefaces {
    pub ui: &'static str,
    pub title: &'static str,
    pub body: &'static str,
    pub code: &'static str,
    pub numbers: &'static str,
}
impl Default for Typefaces {
    fn default() -> Self {
        let system = ".SystemUIFont";
        let code = if cfg!(target_os = "macos") {
            "Menlo"
        } else if cfg!(windows) {
            "Consolas"
        } else {
            "DejaVu Sans Mono"
        };
        Self {
            ui: system,
            body: system,
            title: system,
            numbers: system,
            code,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub fonts: Typefaces,
    pub dark: bool,
    pub scrollbar_visibility: ScrollbarVisibility,
    pub bg: Hsla,
    pub card: Hsla,
    pub surface: Hsla,
    pub line: Hsla,
    pub ink: Hsla,
    pub text: Hsla,
    pub secondary: Hsla,
    pub muted: Hsla,
    pub side: Hsla,
    pub idle: Hsla,
    pub hover: Hsla,
    pub active: Hsla,
    pub blue: Hsla,
    pub subtle: Hsla,
    pub green: Hsla,
    pub red: Hsla,
}

/// Relative luminance of the rendered sRGB colors, after compositing.
#[cfg(test)]
pub(crate) fn contrast_ratio(foreground: Hsla, background: Hsla) -> f32 {
    let luminance = |color: Hsla| {
        let color = color.to_rgb();
        let linear = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    };
    let fg = luminance(background.blend(foreground));
    let bg = luminance(background);
    (fg.max(bg) + 0.05) / (fg.min(bg) + 0.05)
}

impl Palette {
    pub fn new(dark: bool) -> Self {
        let pair = |light, night| Hsla::from(rgb(if dark { night } else { light }));
        Self {
            fonts: Default::default(),
            dark,
            scrollbar_visibility: ScrollbarVisibility::System,
            bg: pair(0xffffff, 0x1c1c1f),
            card: pair(0xf8f8f8, 0x242427),
            surface: pair(0xf4f4f5, 0x2a2a2e),
            line: pair(0xe4e4e7, 0x27272a),
            ink: pair(0x09090b, 0xfafafa),
            text: pair(0x3f3f46, 0xd4d4d8),
            secondary: pair(0x52525b, 0xa1a1aa),
            muted: pair(0x676771, 0x9a9aa4),
            side: pair(0xf0f0f1, 0x141417),
            idle: pair(0x676771, 0x93939d),
            hover: pair(0xededef, 0x1c1c1f),
            active: pair(0xdededf, 0x2c2c2e),
            blue: pair(0x2563eb, 0x74b7ff),
            subtle: pair(0xeff4ff, 0x74b7ff).opacity(if dark { 0.16 } else { 1. }),
            green: pair(0x1f6b36, 0x71cd89),
            red: pair(0xdc353e, 0xfd8187),
        }
    }

    pub fn text_width(self, w: &Window, text: SharedString, font: f32, weight: FontWeight) -> f32 {
        Self::text_width_for(self.fonts.ui, w, text, font, weight)
    }

    pub(crate) fn text_width_for(
        family: &'static str,
        w: &Window,
        text: SharedString,
        font: f32,
        weight: FontWeight,
    ) -> f32 {
        let rem = f32::from(w.rem_size());
        let key = TextWidthKey {
            font_ptr: family.as_ptr() as usize,
            weight_bits: weight.0.to_bits(),
            size_bits: font.to_bits(),
            rem_bits: rem.to_bits(),
            text: text.clone(),
        };
        if let Some(width) = TEXT_WIDTH_CACHE.with(|c| c.borrow().get(&key).copied()) {
            return width;
        }
        let mut style = w.text_style();
        style.font_family = family.into();
        style.font_weight = weight;
        let run = style.to_run(text.len());
        let size = dp(font).to_pixels(w.rem_size());
        let width = f32::from(w.text_system().shape_line(text, size, &[run], None).width) * 16.
            / rem;
        TEXT_WIDTH_CACHE.with(|c| {
            let mut map = c.borrow_mut();
            if map.len() >= 1024 {
                map.clear();
            }
            map.insert(key, width);
        });
        width
    }

    pub fn numeric(self, text: impl Into<SharedString>, size: f32, color: Hsla) -> Div {
        self.tabular(label(text, size, color).font_family(self.fonts.numbers))
    }
    /// Applies tabular numeral OpenType features (`tnum`) to any GPUI element.
    pub fn tabular<E: Styled>(self, mut el: E) -> E {
        el.text_style()
            .get_or_insert_with(Default::default)
            .font_features = Some(TABULAR.clone());
        el
    }
    /// Single-line label that shrinks cleanly in flex rows (`Display::Block` + `min_w_0` +
    /// ellipsis) and reveals the full text in a hover tooltip only when actually truncated.
    /// Uses `Display::Block` rather than `label()`'s `Display::Flex` because GPUI/Taffy clamps
    /// `nowrap` text children inside flex containers to their full min-content width, causing
    /// hard clipping instead of ellipsis truncation.
    pub fn truncated(
        self,
        text: impl Into<SharedString>,
        size: f32,
        weight: FontWeight,
        color: Hsla,
    ) -> Div {
        let text = text.into();
        crate::access::text(div(), &text, size >= type_size::HEADING)
            .block()
            .min_w_0()
            .truncate()
            .text_color(color)
            .text_size(dp(size))
            .line_height(dp(size * 1.45))
            .font_weight(weight)
            .child(text.clone())
            .hover_if_truncated(self, size, weight, text)
    }
    /// Whole-character maximum line width for prose (never narrower than 15 characters).
    pub fn prose_max_w(size: f32, chars: f32) -> Rems {
        dp(size * chars.max(15.).floor())
    }
    pub fn body(self, text: impl Into<SharedString>, size: f32, color: Hsla) -> Div {
        paragraph(text, size, color).font_family(self.fonts.body)
    }
    pub fn accent(self) -> Hsla {
        rgb(if self.dark { 0x3b82f6 } else { 0x2563eb }).into()
    }

    /// Quiet slate accent reserved for empty-state illustrations so the real
    /// brand accent stays dedicated to interactive buttons.
    pub fn empty_accent(self) -> Hsla {
        rgb(if self.dark { 0x9aa4b8 } else { 0x7a869d }).into()
    }

    pub fn line_strong(self) -> Hsla {
        rgb(if self.dark { 0x3f3f46 } else { 0xd4d4d8 }).into()
    }

    pub fn card(self) -> Div {
        self.tinted_group()
    }

    /// Crisp flat pressed background distinct from `hover` and selected `active` states.
    pub fn pressed_bg(self) -> Hsla {
        self.ink.opacity(if self.dark { 0.18 } else { 0.14 })
    }

    /// Renders tabular numbers locked to the exact width of `widest` (without duplicating
    /// accessible text nodes) so countdowns and live counters never shift adjacent controls.
    pub fn locked_numeric(
        self,
        text: impl Into<SharedString>,
        widest: impl Into<SharedString>,
        size: f32,
        color: Hsla,
    ) -> Div {
        let sizer = self
            .tabular(
                div()
                    .flex()
                    .whitespace_nowrap()
                    .font_family(self.fonts.numbers)
                    .text_size(dp(size))
                    .line_height(dp(size * 1.45))
                    .text_color(transparent_black())
                    .child(widest.into()),
            );
        div()
            .relative()
            .flex()
            .flex_shrink_0()
            .child(sizer)
            .child(self.numeric(text, size, color).justify_end().absolute().inset_0())
    }

    pub fn control(self, id: impl Into<ElementId>) -> Stateful<Div> {
        row()
            .id(id)
            .justify_center()
            .gap(dp(space::ITEM))
            .rounded(radius::md())
            .cursor_pointer()
            .flex_shrink_0()
            .whitespace_nowrap()
            .text_size(dp(type_size::CONTROL))
            .text_color(self.text)
            .font_weight(FontWeight::MEDIUM)
            .hover(move |s| s.bg(self.hover).text_color(self.ink))
            .active(move |s| s.bg(self.pressed_bg()))
    }

    pub fn button(self, id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
        self.secondary_on_card(id, label)
    }

    pub fn secondary_on_card(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
    ) -> Stateful<Div> {
        let label = label.into();
        self.secondary_control(id).named(label.clone()).child(label)
    }

    fn secondary_control(self, id: impl Into<ElementId>) -> Stateful<Div> {
        self.control(id)
            .px(dp(space::CONTROL))
            .h(dp(control_height::DEFAULT))
            .bg(self.secondary_fill())
            .border_1()
            .border_color(self.secondary_border())
    }

    pub fn solid(self, id: impl Into<ElementId>, color: Hsla) -> Stateful<Div> {
        row()
            .id(id)
            .justify_center()
            .gap(dp(space::ITEM))
            .rounded(radius::md())
            .cursor_pointer()
            .whitespace_nowrap()
            .flex_shrink_0()
            .text_size(dp(type_size::CONTROL))
            .font_weight(FontWeight::MEDIUM)
            .bg(color)
            .text_color(if color == self.ink { self.bg } else { white() })
            .hover(|s| s.opacity(0.86))
            .active(|s| s.opacity(0.66))
    }
    pub fn primary(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
    ) -> Stateful<Div> {
        let label = label.into();
        self.solid(id, self.ink)
            .named(label.clone())
            .px(dp(16.))
            .h(dp(control_height::DEFAULT))
            .child(label)
    }

    pub fn disabled_primary(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
    ) -> Stateful<Div> {
        let label = label.into();
        row()
            .id(id)
            .named(label.clone())
            .justify_center()
            .gap(dp(space::ITEM))
            .rounded(radius::md())
            .whitespace_nowrap()
            .flex_shrink_0()
            .px(dp(16.))
            .h(dp(control_height::DEFAULT))
            .text_size(dp(type_size::CONTROL))
            .font_weight(FontWeight::MEDIUM)
            .bg(self.disabled_fill())
            .text_color(self.disabled_text())
            .child(label)
    }

    pub fn tool(
        self,
        id: impl Into<ElementId>,
        glyph: &str,
        hint: impl Into<SharedString>,
    ) -> Stateful<Div> {
        let id = id.into();
        let hint = hint.into();
        let ico_key = SharedString::from(format!("tool-ico-{id}"));
        let sensor_key = SharedString::from(format!("tool-sensor-{id}"));
        self.control(id)
            .relative()
            .named(hint.clone())
            .size(dp(30.))
            .child(crate::ui::hover_sensor(ico_key.clone(), sensor_key))
            .child(crate::ui::AnimatedIcon::new(glyph.to_owned(), 15., self.text).key(ico_key))
            .hover_label(hint)
    }

    pub fn copy_icon(
        self,
        id: impl Into<ElementId>,
        glyph: &str,
        copied: bool,
        hint: impl Into<SharedString>,
    ) -> Stateful<Div> {
        let id = id.into();
        let hint = hint.into();
        let ico_key = SharedString::from(format!("copy-ico-{id}"));
        let sensor_key = SharedString::from(format!("copy-sensor-{id}"));
        self.control(id)
            .relative()
            .named(hint.clone())
            .size(dp(30.))
            .child(crate::ui::hover_sensor(ico_key.clone(), sensor_key))
            .child(
                crate::ui::AnimatedIcon::new(
                    if copied { "check" } else { glyph }.to_owned(),
                    15.,
                    if copied { self.green } else { self.text },
                )
                .key(ico_key),
            )
            .hover_label(hint)
    }

    pub fn copy_button(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        copied: bool,
    ) -> Stateful<Div> {
        let id = id.into();
        let label = label.into();
        let ico_key = SharedString::from(format!("copy-btn-ico-{id}"));
        let sensor_key = SharedString::from(format!("copy-btn-sensor-{id}"));
        self.secondary_control(id)
            .relative()
            .named(label.clone())
            .gap(dp(6.))
            .child(crate::ui::hover_sensor(ico_key.clone(), sensor_key))
            .child(
                row()
                    .size(dp(14.))
                    .justify_center()
                    .flex_shrink_0()
                    .child(
                        crate::ui::AnimatedIcon::new(
                            if copied { "check" } else { "copy" },
                            13.,
                            if copied { self.green } else { self.muted },
                        )
                        .key(ico_key),
                    ),
            )
            .child(label)
    }

    pub fn tool_in(
        self,
        id: impl Into<ElementId>,
        glyph: &str,
        hint: impl Into<SharedString>,
        group: impl Into<SharedString>,
        placement: Placement,
    ) -> Stateful<Div> {
        let id = id.into();
        let hint = hint.into();
        let ico_key = SharedString::from(format!("tool-in-ico-{id}"));
        let sensor_key = SharedString::from(format!("tool-in-sensor-{id}"));
        self.control(id)
            .relative()
            .named(hint.clone())
            .size(dp(30.))
            .child(crate::ui::hover_sensor(ico_key.clone(), sensor_key))
            .child(crate::ui::AnimatedIcon::new(glyph.to_owned(), 15., self.text).key(ico_key))
            .hover_label_in(group, placement, hint)
    }
    pub fn badge(self, label: impl Into<SharedString>) -> Div {
        let mut el = row()
            .whitespace_nowrap()
            .flex_shrink_0()
            .rounded(radius::sm())
            .px(dp(8.))
            .py(dp(4.))
            .text_size(dp(type_size::CAPTION))
            .text_color(self.text)
            .bg(self.bg)
            .child(label.into());
        el.text_style()
            .get_or_insert_with(Default::default)
            .font_features = Some(TABULAR.clone());
        el
    }
    pub fn numeric_badge(self, label: impl Into<SharedString>, min_w_dp: f32) -> Div {
        self.badge(label)
            .font_family(self.fonts.numbers)
            .min_w(dp(min_w_dp))
            .justify_center()
            .flex_shrink_0()
    }
    pub fn header(self, name: impl Into<SharedString>) -> Div {
        row().justify_between().gap(dp(12.)).flex_shrink_0().child(
            paragraph(name, type_size::TITLE, self.ink)
                .w_auto()
                .flex_1()
                .min_w_0()
                .text_wrap_balance()
                .font_family(self.fonts.title)
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(dp(33.)),
        )
    }
    pub fn segments(self) -> Segments {
        Segments {
            palette: self,
            selected: Default::default(),
        }
    }
}

/// Concentric 4px-grid corner radius tokens (`r = max(MICRO, R - p)`).
/// Pills and circles stay `.rounded_full()` and render with `corner-shape: round`.
pub mod radius {
    use super::dp;
    use gpui::Rems;

    pub const MICRO: f32 = 4.;
    pub const SM: f32 = 8.;
    pub const MD: f32 = 12.;
    pub const LG: f32 = 16.;
    pub const XL: f32 = 20.;
    pub const CARD_SM: f32 = 24.;
    pub const CARD: f32 = 28.;
    pub const DIALOG: f32 = 32.;

    #[inline]
    pub const fn inset(outer: f32, padding: f32) -> f32 {
        let r = outer - padding;
        if r < MICRO { MICRO } else { r }
    }

    #[inline]
    pub fn micro() -> Rems {
        dp(MICRO)
    }
    #[inline]
    pub fn sm() -> Rems {
        dp(SM)
    }
    #[inline]
    pub fn md() -> Rems {
        dp(MD)
    }
    #[inline]
    pub fn lg() -> Rems {
        dp(LG)
    }
    #[inline]
    pub fn xl() -> Rems {
        dp(XL)
    }
    #[inline]
    pub fn card_sm() -> Rems {
        dp(CARD_SM)
    }
    #[inline]
    pub fn card() -> Rems {
        dp(CARD)
    }
    #[inline]
    pub fn dialog() -> Rems {
        dp(DIALOG)
    }
    #[inline]
    pub fn inner(outer: f32, padding: f32) -> Rems {
        dp(inset(outer, padding))
    }
}

pub fn dp(value: f32) -> Rems {
    rems(value / 16.)
}
pub fn row() -> Div {
    div().flex().flex_row().items_center().min_w_0()
}
pub fn col() -> Div {
    div().flex().flex_col().min_w_0().min_h_0()
}
pub fn label(text: impl Into<SharedString>, size: f32, color: Hsla) -> Div {
    let text = text.into();
    crate::access::text(div(), &text, size >= type_size::HEADING)
        .flex()
        .whitespace_nowrap()
        .text_color(color)
        .text_size(dp(size))
        .line_height(dp(size * 1.45))
        .child(text)
}
pub fn icon(name: &str, size: f32, color: Hsla) -> Svg {
    let path = APP_ICON_PATHS
        .get(name)
        .cloned()
        .unwrap_or_else(|| SharedString::from(format!("app/{name}.svg")));
    svg()
        .path(path)
        .size(dp(size))
        .flex_shrink_0()
        .text_color(color)
}
pub fn duotone(name: &str, size: f32, color: Hsla) -> Svg {
    let path = DUOTONE_ICON_PATHS
        .get(name)
        .cloned()
        .unwrap_or_else(|| SharedString::from(format!("duotone/{name}.svg")));
    svg()
        .path(path)
        .size(dp(size))
        .flex_shrink_0()
        .text_color(color)
}
pub fn drag_bar() -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(dp(27.))
        .on_mouse_down(MouseButton::Left, |ev, window, _| {
            if ev.click_count == 2 {
                window.zoom_window()
            } else {
                window.start_window_move()
            }
        })
}

pub fn paragraph(text: impl Into<SharedString>, size: f32, color: Hsla) -> Div {
    let text = text.into();
    crate::access::text(div(), &text, size >= type_size::HEADING)
        .w_full()
        .min_w_0()
        .whitespace_normal()
        .text_wrap_pretty()
        .text_color(color)
        .text_size(dp(size))
        .line_height(dp(size * 1.55))
        .child(text)
}

impl Palette {
    pub fn heading(
        self,
        kicker: impl Into<SharedString>,
        title: impl Into<SharedString>,
        desc: impl Into<SharedString>,
    ) -> Div {
        let kicker = kicker.into();
        let desc = desc.into();
        col()
            .flex_auto()
            .min_w_0()
            .gap(dp(space::ITEM))
            .when(!kicker.is_empty(), |d| {
                d.child(label(kicker, 11., self.muted).font_weight(FontWeight::SEMIBOLD))
            })
            .child(
                paragraph(title, type_size::TITLE, self.ink)
                    .text_wrap_balance()
                    .font_family(self.fonts.title)
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(dp(33.)),
            )
            .when(!desc.is_empty(), |d| {
                d.child(self.body(desc, 13., self.secondary).max_w(Self::prose_max_w(13., 48.)))
            })
    }
    pub fn check(self, checked: bool) -> Div {
        row()
            .size(dp(16.))
            .flex_shrink_0()
            .rounded(radius::micro())
            .justify_center()
            .border_1()
            .when_else(
                checked,
                |d| {
                    d.bg(self.accent()).border_color(self.accent()).child(icon(
                        "check",
                        12.,
                        white(),
                    ))
                },
                |d| d.bg(self.bg).border_color(self.line),
            )
    }
}

type SelectedBounds = std::rc::Rc<std::cell::Cell<Option<(ElementId, Bounds<Pixels>)>>>;

pub struct Segments {
    palette: Palette,
    selected: SelectedBounds,
}

struct Indicator {
    id: ElementId,
    from: Bounds<Pixels>,
    target: Bounds<Pixels>,
    started: Option<std::time::Instant>,
}
impl Indicator {
    fn pose(&self, now: std::time::Instant) -> (Bounds<Pixels>, bool) {
        let Some(start) = self.started else {
            return (self.target, false);
        };
        let dur = crate::motion::config().scale_ms(crate::motion::DURATION_SM_MS);
        let t = now.duration_since(start).as_secs_f32() * 1000. / dur;
        if t >= 1. {
            return (self.target, false);
        }
        let f = crate::motion::EASE_OUT_STRONG.at(t);
        (
            Bounds::new(
                self.from.origin + (self.target.origin - self.from.origin) * f,
                size(
                    self.from.size.width + (self.target.size.width - self.from.size.width) * f,
                    self.from.size.height + (self.target.size.height - self.from.size.height) * f,
                ),
            ),
            true,
        )
    }
}

impl Segments {
    #[track_caller]
    pub fn track(&self) -> Div {
        let id = ElementId::CodeLocation(*std::panic::Location::caller());
        let target = self.selected.clone();
        let p = self.palette;
        row()
            .relative()
            .p(dp(space::INSET))
            .gap(dp(space::INSET))
            .bg(p.ink.opacity(if p.dark { 0.075 } else { 0.055 }))
            .rounded(radius::md())
            .flex_shrink_0()
            .max_w_full()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, _| {
                        let Some((selected, mut to)) = target.take() else {
                            return;
                        };
                        to.origin -= bounds.origin;
                        let now = std::time::Instant::now();
                        let mut pose = w.with_global_id(id, |id, w| {
                            w.with_element_state(id, |prior: Option<Indicator>, w| {
                                let mut next = match prior {
                                    Some(old)
                                        if old.id != selected
                                            && !crate::capsule::reduced_motion()
                                            && !crate::capsule::transitions_disabled() =>
                                    {
                                        Indicator {
                                            id: selected,
                                            from: old.pose(now).0,
                                            target: to,
                                            started: Some(now),
                                        }
                                    }
                                    Some(old) if old.id == selected && old.target == to => old,
                                    _ => Indicator {
                                        id: selected,
                                        from: to,
                                        target: to,
                                        started: None,
                                    },
                                };
                                let (pose, moving) = next.pose(now);
                                if moving {
                                    w.request_animation_frame();
                                } else {
                                    next.started = None;
                                }
                                (pose, next)
                            })
                        });
                        pose.origin += bounds.origin;
                        w.paint_quad(
                            fill(pose, if p.dark { p.line_strong() } else { p.bg }).corner_radii(
                                radius::inner(radius::MD, space::INSET).to_pixels(w.rem_size()),
                            ),
                        );
                    },
                )
                .absolute()
                .inset_0(),
            )
    }

    pub fn item(
        &self,
        id: impl Into<ElementId>,
        text: impl Into<SharedString>,
        selected: bool,
    ) -> Stateful<Div> {
        let text = text.into();
        self.option(id, text.clone(), selected).child(text)
    }

    #[track_caller]
    pub fn equal_track(&self) -> Div {
        let mut track = self.track();
        track.style().align_items = Some(AlignItems::Stretch);
        track
    }

    pub fn equal_item(
        &self,
        id: impl Into<ElementId>,
        text: SharedString,
        selected: bool,
    ) -> Stateful<Div> {
        let p = self.palette;
        self.option(id, text.clone(), selected)
            .flex_1()
            .min_w_0()
            .h_auto()
            .min_h(dp(26.))
            .px(dp(8.))
            .py(dp(4.))
            .child(
                paragraph(text, 12., if selected { p.ink } else { p.muted })
                    .line_height(dp(18.))
                    .flex_1()
                    .text_center(),
            )
    }

    pub fn option(
        &self,
        id: impl Into<ElementId>,
        text: SharedString,
        selected: bool,
    ) -> Stateful<Div> {
        let id = id.into();
        let p = self.palette;
        row()
            .id(id.clone())
            .tab(text, selected)
            .justify_center()
            .cursor_pointer()
            .flex_shrink_0()
            .whitespace_nowrap()
            .h(dp(26.))
            .gap(dp(4.))
            .px(dp(space::CONTROL))
            .text_size(dp(type_size::SMALL))
            .rounded(radius::inner(radius::MD, space::INSET))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if selected { p.ink } else { p.muted })
            .when_else(
                selected,
                |d| {
                    let target = self.selected.clone();
                    d.active(move |s| s.bg(p.pressed_bg()).opacity(0.86))
                        .child(
                            canvas(
                                move |bounds, _, _| target.set(Some((id, bounds))),
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        )
                },
                |d| {
                    d.hover(move |s| s.bg(p.hover).text_color(p.ink))
                        .active(move |s| s.bg(p.pressed_bg()))
                },
            )
    }
}

struct MorphState {
    label: SharedString,
    leading: Option<(&'static str, f32, Hsla)>,
    trailing: Option<(&'static str, f32, Hsla)>,
    from_label: Option<SharedString>,
    from_leading: Option<(&'static str, f32, Hsla)>,
    from_trailing: Option<(&'static str, f32, Hsla)>,
    width: crate::motion::Scalar,
    settled_width: f32,
    fade: crate::motion::Scalar,
    was_busy: bool,
}

#[derive(IntoElement)]
pub struct MorphButton {
    state_id: ElementId,
    palette: Palette,
    shell: Stateful<Div>,
    label: SharedString,
    busy: bool,
    fg: Hsla,
    px: f32,
    height: f32,
    min_w: f32,
    font_size: f32,
    font_weight: FontWeight,
    border_inset: f32,
    leading: Option<(&'static str, f32, Hsla)>,
    trailing: Option<(&'static str, f32, Hsla)>,
    lock_labels: Vec<SharedString>,
    compact: bool,
}

impl Palette {
    pub fn morph(
        self,
        state_id: impl Into<ElementId>,
        shell: Stateful<Div>,
        label: impl Into<SharedString>,
        fg: Hsla,
    ) -> MorphButton {
        MorphButton {
            state_id: state_id.into(),
            palette: self,
            shell,
            label: label.into(),
            busy: false,
            fg,
            px: 12.,
            height: control_height::DEFAULT,
            min_w: 0.,
            font_size: 13.,
            font_weight: FontWeight::MEDIUM,
            border_inset: 0.,
            leading: None,
            trailing: None,
            lock_labels: Vec::new(),
            compact: false,
        }
    }
}

impl MorphButton {
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }

    pub fn pad_x(mut self, px: f32) -> Self {
        self.px = px;
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub fn min_w(mut self, min_w: f32) -> Self {
        self.min_w = min_w;
        self
    }

    pub fn font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        self
    }

    pub fn font_weight(mut self, font_weight: FontWeight) -> Self {
        self.font_weight = font_weight;
        self
    }

    pub fn border_inset(mut self, border_inset: f32) -> Self {
        self.border_inset = border_inset;
        self
    }

    pub fn leading(mut self, glyph: &'static str, size: f32, color: Hsla) -> Self {
        self.leading = Some((glyph, size, color));
        self
    }

    pub fn trailing(mut self, glyph: &'static str, size: f32, color: Hsla) -> Self {
        self.trailing = Some((glyph, size, color));
        self
    }

    /// Reserves width for the widest candidate label across idle/active/countdown states
    /// so neighboring controls never shift when the button text changes.
    pub fn lock_labels(mut self, labels: impl IntoIterator<Item = SharedString>) -> Self {
        self.lock_labels = labels.into_iter().collect();
        self
    }

    #[cfg(not(target_os = "linux"))]
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }
}

impl RenderOnce for MorphButton {
    fn render(self, w: &mut Window, _: &mut App) -> impl IntoElement {
        use gpui_component::{Sizable, Size, spinner::Spinner};

        let Self {
            state_id,
            palette,
            shell,
            label: next_label,
            busy,
            fg,
            px: pad_x,
            height,
            min_w,
            font_size,
            font_weight,
            border_inset,
            leading,
            trailing,
            lock_labels,
            compact,
        } = self;

        w.with_global_id(state_id, |id, w| {
            w.with_element_state(id, |prior: Option<MorphState>, w| {
                let measure = |text: &SharedString,
                               lead: Option<(&'static str, f32, Hsla)>,
                               trail: Option<(&'static str, f32, Hsla)>| {
                    if compact {
                        let icon_w = lead.map_or(13., |(_, sz, _)| sz);
                        (icon_w + pad_x * 2. + border_inset)
                            .max(height)
                            .max(min_w)
                    } else {
                        let text_w =
                            palette.text_width(w, text.clone(), font_size, font_weight);
                        let lead_w = lead.map_or(0., |(_, sz, _)| sz + 6.);
                        let trail_w = trail.map_or(0., |(_, sz, _)| sz + 6.);
                        (text_w + lead_w + trail_w + pad_x * 2. + border_inset + 2.)
                            .max(height)
                            .max(min_w)
                    }
                };
                let measure_locked = |text: &SharedString,
                                      lead: Option<(&'static str, f32, Hsla)>,
                                      trail: Option<(&'static str, f32, Hsla)>| {
                    let mut width = measure(text, lead, trail);
                    if !compact {
                        for alt in &lock_labels {
                            width = width.max(measure(alt, lead, trail));
                        }
                    }
                    width
                };

                let mut state = prior.unwrap_or_else(|| {
                    let initial = measure_locked(&next_label, leading, trailing);
                    MorphState {
                        label: next_label.clone(),
                        leading,
                        trailing,
                        from_label: None,
                        from_leading: None,
                        from_trailing: None,
                        width: crate::motion::Scalar::at(initial),
                        settled_width: initial,
                        fade: crate::motion::Scalar::at(1.),
                        was_busy: busy,
                    }
                });

                let target_width = if busy {
                    state.from_label = None;
                    state.from_leading = None;
                    state.from_trailing = None;
                    state.fade = crate::motion::Scalar::at(1.);
                    state.was_busy = true;
                    state.settled_width.max(height).max(min_w)
                } else {
                    let measured = measure_locked(&next_label, leading, trailing);
                    if state.label != next_label
                        || state.leading != leading
                        || state.trailing != trailing
                    {
                        if !state.was_busy && !compact {
                            state.from_label = Some(state.label.clone());
                            state.from_leading = state.leading;
                            state.from_trailing = state.trailing;
                            state.fade = crate::motion::Scalar::at(0.);
                        }
                        state.label = next_label.clone();
                    }
                    state.leading = leading;
                    state.trailing = trailing;
                    state.settled_width = measured;
                    state.was_busy = false;
                    measured
                };

                let width_dp = state.width.value(
                    target_width,
                    crate::motion::MORPH_WIDTH_MS,
                    crate::motion::EASE_OUT,
                    w,
                );
                let fade = state.fade.value(
                    1.,
                    crate::motion::SM,
                    crate::motion::EASE_OUT_STRONG,
                    w,
                );
                if fade >= 1. {
                    state.from_label = None;
                    state.from_leading = None;
                    state.from_trailing = None;
                }

                let face = |text: SharedString,
                            lead: Option<(&'static str, f32, Hsla)>,
                            trail: Option<(&'static str, f32, Hsla)>| {
                    let mut el = row()
                        .justify_center()
                        .gap(dp(6.))
                        .whitespace_nowrap()
                        .text_size(dp(font_size))
                        .font_weight(font_weight)
                        .text_color(fg)
                        .when_some(lead, |d, (glyph, sz, color)| d.child(icon(glyph, sz, color)))
                        .when(!compact, |d| d.child(text))
                        .when_some(trail, |d, (glyph, sz, color)| {
                            d.child(icon(glyph, sz, color))
                        });
                    el.text_style()
                        .get_or_insert_with(Default::default)
                        .font_features = Some(TABULAR.clone());
                    el
                };

                let body = if busy {
                    if crate::capsule::reduced_motion() {
                        icon("refresh", 13., fg).into_any_element()
                    } else {
                        Spinner::new()
                            .with_size(Size::XSmall)
                            .color(fg)
                            .into_any_element()
                    }
                } else if let Some(old_label) = state.from_label.clone() {
                    let old_leading = state.from_leading;
                    let old_trailing = state.from_trailing;
                    div()
                        .relative()
                        .size_full()
                        .overflow_hidden()
                        .child(
                            face(old_label, old_leading, old_trailing)
                                .absolute()
                                .inset_0()
                                .opacity(1. - fade),
                        )
                        .child(
                            face(next_label, leading, trailing)
                                .absolute()
                                .inset_0()
                                .opacity(fade),
                        )
                        .into_any_element()
                } else {
                    face(next_label, leading, trailing).into_any_element()
                };

                let el = shell
                    .px_0()
                    .w(dp(width_dp))
                    .h(dp(height))
                    .justify_center()
                    .overflow_hidden()
                    .child(body);
                (el, state)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Palette, label, radius};

    #[test]
    fn component_fallback_icons_use_unified_stroke_width() {
        for name in [
            "asterisk",
            "case-sensitive",
            "chevron-down",
            "chevron-left",
            "chevron-right",
            "circle-check",
            "circle-x",
            "external-link",
            "eye-off",
            "loader",
            "minus",
            "replace",
            "triangle-alert",
        ] {
            let bytes = super::Artwork::component_icon(name).expect(name);
            let text = std::str::from_utf8(bytes).expect("utf8");
            let svg = roxmltree::Document::parse(text).expect("valid svg");
            assert_eq!(
                svg.root_element().attribute("stroke-width"),
                Some("1.75"),
                "component icon {name} must match icons.json stroke-width"
            );
        }
        for (name, raw) in super::GLYPHS.iter() {
            let svg = roxmltree::Document::parse(raw).expect("valid svg");
            assert_eq!(
                svg.root_element().attribute("stroke-width"),
                Some("1.75"),
                "glyph {name} must use 1.75 stroke-width"
            );
        }
    }

    #[test]
    fn restore_uses_an_undo_arrow_distinct_from_copy() {
        let glyphs = &*super::GLYPHS;
        assert_ne!(glyphs["restore"], glyphs["copy"]);
        let svg = roxmltree::Document::parse(&glyphs["restore"]).unwrap();
        let root = svg.root_element();
        assert_eq!(root.attribute("viewBox"), Some("0 0 24 24"));
        assert_eq!(root.attribute("stroke-width"), Some("1.75"));
        assert!(root.children().any(|node| node.has_tag_name("path")));
    }

    #[test]
    fn radius_tokens_follow_4px_grid_and_concentric_inset_rule() {
        let scale = [
            radius::MICRO,
            radius::SM,
            radius::MD,
            radius::LG,
            radius::XL,
            radius::CARD_SM,
            radius::CARD,
            radius::DIALOG,
        ];
        for r in scale {
            assert!(r >= 4.0, "radius {r} must never go below 4");
            assert_eq!(r % 4.0, 0.0, "radius {r} must lie on the 4px grid");
        }
        assert_eq!(radius::inset(radius::DIALOG, 16.), radius::LG);
        assert_eq!(radius::inset(radius::DIALOG, 20.), radius::MD);
        assert_eq!(radius::inset(radius::CARD, 16.), radius::MD);
        assert_eq!(radius::inset(radius::CARD, 12.), radius::LG);
        assert_eq!(radius::inset(radius::CARD, 8.), radius::XL);
        assert_eq!(radius::inset(radius::CARD_SM, 12.), radius::MD);
        assert_eq!(radius::inset(radius::CARD_SM, 8.), radius::LG);
        assert_eq!(radius::inset(radius::XL, 12.), radius::SM);
        assert_eq!(radius::inset(radius::XL, 8.), radius::MD);
        assert_eq!(radius::inset(radius::LG, 8.), radius::SM);
        assert_eq!(radius::inset(radius::LG, 4.), radius::MD);
        assert_eq!(radius::inset(radius::MD, 4.), radius::SM);
        assert_eq!(radius::inset(radius::SM, 12.), radius::MICRO);
    }

    #[test]
    fn superellipse_125_sdf_matches_css_curve_and_unit_gradient() {
        // Mirrors the exact shader formula in vendor/gpui/src/platform/*/shaders.*
        fn superellipse_unit_sdf(ux: f32, uy: f32) -> f32 {
            const N_MINUS_1: f32 = 1.378_414_3; // 2^1.25 - 1
            const ONE_MINUS_INV_N: f32 = 0.579_551_8; // 1 - 2^-1.25
            let m = ux.max(uy);
            let qx = (ux / m).max(1e-6);
            let qy = (uy / m).max(1e-6);
            let qx_nm1 = qx.powf(N_MINUS_1);
            let qy_nm1 = qy.powf(N_MINUS_1);
            let q_sum = qx_nm1 * qx + qy_nm1 * qy;
            let grad = (qx_nm1 * qx_nm1 + qy_nm1 * qy_nm1).sqrt();
            (m * q_sum - q_sum.powf(ONE_MINUS_INV_N)) / grad
        }

        let n = 2.0_f32.powf(1.25);
        // 1. Exact zero on 45-degree boundary point (2^(-1/n), 2^(-1/n))
        let p45 = 2.0_f32.powf(-1.0 / n);
        assert!(superellipse_unit_sdf(p45, p45).abs() < 1e-5);

        // 2. Unit normal gradient at 45-degree boundary (for uniform AA width)
        let eps = 1e-3_f32;
        let step = eps / 2.0_f32.sqrt();
        let d_out = superellipse_unit_sdf(p45 + step, p45 + step);
        let d_in = superellipse_unit_sdf(p45 - step, p45 - step);
        let slope = (d_out - d_in) / (2.0 * eps);
        assert!((slope - 1.0).abs() < 1e-3, "expected unit slope, got {slope}");

        // 3. C1 continuity with straight edge at (1 + delta, 0+)
        assert!((superellipse_unit_sdf(1.1, 1e-5) - 0.1).abs() < 1e-4);
        assert!((superellipse_unit_sdf(0.9, 1e-5) + 0.1).abs() < 1e-4);

        // 4. Numerically stable deep inside near corner center (0+, 0+)
        let d_center = superellipse_unit_sdf(1e-6, 1e-6);
        assert!(d_center.is_finite() && d_center < -1.0);
    }

    #[test]
    fn gpui_line_wrapping_enforces_kinsoku_nbsp_zwsp_balance_and_pretty() {
        use gpui::{FontId, GlyphId, LineLayout, ShapedGlyph, ShapedRun, TextWrap, point, px};

        fn synth_layout(text: &str) -> LineLayout {
            let mut glyphs = Vec::new();
            let mut x = 0.0f32;
            for (byte_ix, ch) in text.char_indices() {
                if matches!(ch, '\u{200B}' | '\u{2060}') {
                    continue;
                }
                let adv = if ch.is_ascii() || matches!(ch, '\u{00A0}' | '\u{202F}') {
                    8.0
                } else {
                    14.0
                };
                glyphs.push(ShapedGlyph {
                    id: GlyphId::default(),
                    position: point(px(x), px(0.)),
                    index: byte_ix,
                    is_emoji: false,
                });
                x += adv;
            }
            LineLayout {
                font_size: px(14.),
                width: px(x),
                ascent: px(12.),
                descent: px(3.),
                runs: vec![ShapedRun {
                    font_id: FontId(0),
                    glyphs,
                }],
                len: text.len(),
            }
        }

        fn wrapped_lines(text: &str, width: f32, wrap: TextWrap) -> Vec<String> {
            let layout = synth_layout(text);
            let boundaries = layout.compute_wrap_boundaries(text, px(width), None, wrap);
            let mut out = Vec::new();
            let mut start = 0usize;
            for b in boundaries {
                let end = layout.runs[b.run_ix].glyphs[b.glyph_ix].index;
                out.push(text[start..end].replace('\u{200B}', ""));
                start = end;
            }
            out.push(text[start..].replace('\u{200B}', ""));
            out
        }

        // Rule 10 (避头尾): closing punctuation never starts a line; opening bracket never ends one.
        let kinsoku_close = wrapped_lines("语音输入完成了。", 70.0, TextWrap::Normal);
        assert!(
            !kinsoku_close[1].starts_with('。'),
            "closing punctuation started line: {kinsoku_close:?}"
        );
        let kinsoku_open = wrapped_lines("请点击「开始」按钮", 56.0, TextWrap::Normal);
        assert!(
            !kinsoku_open[0].ends_with('「'),
            "opening bracket stranded at line end: {kinsoku_open:?}"
        );

        // Rule 2 (U+00A0 / U+202F): number+unit & French thin-NBSP never break.
        let nbsp = wrapped_lines("Latency is 500\u{00A0}ms now", 120.0, TextWrap::Normal);
        assert!(
            nbsp.iter().any(|l| l.contains("500\u{00A0}ms")),
            "U+00A0 split across lines: {nbsp:?}"
        );
        let nnbsp = wrapped_lines("Total 1\u{202F}234 mots", 90.0, TextWrap::Normal);
        assert!(
            nnbsp.iter().any(|l| l.contains("1\u{202F}234")),
            "U+202F split across lines: {nnbsp:?}"
        );

        // Rule 9 (ZWSP Chinese heading word breaks): breaks cleanly between phrases.
        let heading = wrapped_lines("首次\u{200B}设置：\u{200B}信任\u{200B}此电脑", 84.0, TextWrap::Balance);
        assert_eq!(heading, vec!["首次设置：", "信任此电脑"]);

        // Rule 1 (Balance): balances 2-line heading evenly.
        let greedy = wrapped_lines("Configure cloud sync keys", 170.0, TextWrap::Normal);
        let balanced = wrapped_lines("Configure cloud sync keys", 170.0, TextWrap::Balance);
        assert_eq!(greedy.len(), 2);
        assert_eq!(balanced.len(), 2);
        assert!(balanced[1].len() > greedy[1].len());

        // Rule 2 (Pretty): pulls down a word so no lonely word sits on the last line.
        let para = "Audio stays on this device unless you choose to sync it now.";
        let greedy_p = wrapped_lines(para, 445.0, TextWrap::Normal);
        let pretty_p = wrapped_lines(para, 445.0, TextWrap::Pretty);
        assert_eq!(greedy_p.len(), 2);
        assert_eq!(pretty_p.len(), 2);
        assert!(pretty_p[1].trim().len() > greedy_p[1].trim().len());

        // Rule 6 (whole-character prose measure, >= 15ch).
        assert_eq!(super::Palette::prose_max_w(13., 26.8), super::dp(13. * 26.));
        assert_eq!(super::Palette::prose_max_w(13., 10.), super::dp(13. * 15.));
    }

    #[test]
    fn truncated_uses_block_ellipsis_without_changing_label_flex_layout() {
        use gpui::{
            DefiniteLength, Display, FontWeight, Length, Overflow, SharedString, Styled,
            TextOverflow, WhiteSpace, px,
        };

        let p = Palette::new(false);
        let mut el = p.truncated("Appearance & language", 13.5, FontWeight::MEDIUM, p.ink);
        let style = el.style();
        assert_eq!(style.display, Some(Display::Block));
        assert_eq!(style.overflow.x, Some(Overflow::Hidden));
        assert_eq!(style.overflow.y, Some(Overflow::Hidden));
        let min_w_is_zero = match style.min_size.width {
            Some(Length::Definite(DefiniteLength::Absolute(len))) => {
                len.to_pixels(px(16.)) == px(0.)
            }
            Some(Length::Definite(DefiniteLength::Fraction(f))) => f == 0.,
            _ => false,
        };
        assert!(min_w_is_zero, "truncated label must allow shrinking to 0");
        assert_eq!(
            style.text.as_ref().and_then(|t| t.white_space),
            Some(WhiteSpace::Nowrap)
        );
        assert_eq!(
            style.text.as_ref().and_then(|t| t.text_overflow.as_ref()),
            Some(&TextOverflow::Truncate(SharedString::from("…")))
        );

        let mut lbl = label("Keep flex", 13., p.ink);
        assert_eq!(lbl.style().display, Some(Display::Flex));
        assert_eq!(
            lbl.style().text.as_ref().and_then(|t| t.white_space),
            Some(WhiteSpace::Nowrap)
        );
    }
}

use std::path::PathBuf;

use eframe::egui;

pub const BLUE: egui::Color32 = egui::Color32::from_rgb(37, 99, 235);
pub const BLUE_SOFT: egui::Color32 = egui::Color32::from_rgb(239, 245, 255);
pub const CANVAS: egui::Color32 = egui::Color32::from_rgb(250, 250, 250);
pub const SURFACE: egui::Color32 = egui::Color32::WHITE;
pub const SURFACE_2: egui::Color32 = egui::Color32::from_rgb(244, 244, 245);
pub const SIDEBAR: egui::Color32 = egui::Color32::from_rgb(240, 240, 241);
pub const TITLEBAR: egui::Color32 = SURFACE_2;
pub const BLUE_PILL_BORDER: egui::Color32 = egui::Color32::from_rgba_premultiplied(23, 40, 60, 61);
pub const SEGMENTED_TRACK: egui::Color32 = egui::Color32::from_rgba_premultiplied(10, 10, 10, 10);
pub const SEGMENTED_ACTIVE_BG: egui::Color32 = SURFACE;
pub const SEGMENTED_ACTIVE_RING: egui::Color32 = egui::Color32::from_black_alpha(15);
pub const SEGMENTED_ACTIVE_SHADOW: egui::Color32 = egui::Color32::from_black_alpha(10);
pub const LINE: egui::Color32 = egui::Color32::from_rgb(228, 228, 231);
pub const INK: egui::Color32 = egui::Color32::from_rgb(9, 9, 11);
pub const INK_2: egui::Color32 = egui::Color32::from_rgb(63, 63, 70);
pub const INK_3: egui::Color32 = egui::Color32::from_rgb(113, 113, 122);
pub const INK_4: egui::Color32 = egui::Color32::from_rgb(161, 161, 170);
pub const OK: egui::Color32 = egui::Color32::from_rgb(22, 163, 74);
pub const LINE_SOFT: egui::Color32 = egui::Color32::from_rgb(244, 244, 245);
pub const LINE_STRONG: egui::Color32 = egui::Color32::from_rgb(212, 212, 216);
pub const RAIL_BG: egui::Color32 = egui::Color32::from_rgb(240, 240, 241);
pub const CONTENT_BG: egui::Color32 = egui::Color32::from_rgb(247, 247, 248);
pub const STYLE_CARD_ICON_BG: egui::Color32 =
    egui::Color32::from_rgba_premultiplied(141, 141, 143, 158);
pub const STYLE_CARD_ICON_BG_ACTIVE: egui::Color32 = egui::Color32::from_rgb(212, 212, 216);
pub const NAV_HOVER: egui::Color32 = egui::Color32::from_rgba_premultiplied(0, 0, 0, 10);
pub const TOGGLE_OFF: egui::Color32 = egui::Color32::from_rgba_premultiplied(0, 0, 0, 38);
pub const OVERLAY: egui::Color32 = egui::Color32::from_rgba_premultiplied(5, 5, 7, 82);
pub const DANGER_SOFT: egui::Color32 = egui::Color32::from_rgba_premultiplied(37, 11, 11, 18);
pub const WARN_SOFT: egui::Color32 = egui::Color32::from_rgb(255, 247, 237);
pub const WARN: egui::Color32 = egui::Color32::from_rgb(217, 119, 6);
pub const CAPSULE_BADGE_BG: egui::Color32 = egui::Color32::from_rgb(250, 250, 250);
pub const CAPSULE_BADGE_BORDER: egui::Color32 =
    egui::Color32::from_rgba_premultiplied(9, 24, 58, 64);
pub const ERR: egui::Color32 = egui::Color32::from_rgb(220, 38, 38);
pub const BLUE_HOVER: egui::Color32 = egui::Color32::from_rgb(29, 78, 216);
pub const DANGER_FILL: egui::Color32 = egui::Color32::from_rgba_premultiplied(11, 2, 2, 13);
pub const DANGER_FILL_HOVER: egui::Color32 = egui::Color32::from_rgba_premultiplied(17, 3, 3, 26);
pub const DANGER_BORDER: egui::Color32 = egui::Color32::from_rgba_premultiplied(66, 11, 11, 77);

const MEDIUM_FACE: &str = "openless-medium";
pub const MEDIUM_FAMILY: &str = "openless-medium-family";

static MEDIUM_AVAILABLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Font for weight-500 labels, falling back to proportional when no Medium face exists.
pub fn medium_font(size: f32) -> egui::FontId {
    if MEDIUM_AVAILABLE.load(std::sync::atomic::Ordering::Relaxed) {
        egui::FontId::new(size, egui::FontFamily::Name(MEDIUM_FAMILY.into()))
    } else {
        egui::FontId::proportional(size)
    }
}

/// Resolves the font file path and face index from fontconfig for `query`.
fn fontconfig_match(query: &str) -> Option<(PathBuf, u32)> {
    let output = std::process::Command::new("fc-match")
        .args(["-f", "%{file}|%{index}", query])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let (file, index) = text.split_once('|')?;
    let file = file.trim();
    if file.is_empty() {
        return None;
    }
    Some((PathBuf::from(file), index.trim().parse().unwrap_or(0)))
}

/// Installs the Linux font stack resolved via fontconfig.
pub fn install(ctx: &egui::Context, chosen: openless_linux_egui::typography::UiFont) {
    enable_antialiasing(ctx);
    MEDIUM_AVAILABLE.store(false, std::sync::atomic::Ordering::Relaxed);
    // (font key, file, face index, proportional?, monospace?)
    let mut candidates: Vec<(String, PathBuf, u32, bool, bool)> = Vec::new();
    if let Some(path) = std::env::var_os("OPENLESS_IME_FONT").map(PathBuf::from) {
        candidates.push(("openless-primary".to_owned(), path, 0, true, true));
    }
    if chosen == openless_linux_egui::typography::UiFont::System {
        if let Some((path, index)) = fontconfig_match("sans-serif:lang=en") {
            candidates.push(("openless-ui-latin".to_owned(), path, index, true, false));
        }
    } else if let Some((path, index)) =
        fontconfig_match(&format!("{}:lang=en", chosen.fontconfig_query()))
    {
        candidates.push(("openless-ui-chosen".to_owned(), path, index, true, false));
    }
    if let Some((path, index)) = fontconfig_match("sans-serif") {
        candidates.push(("openless-ui-sans".to_owned(), path, index, true, false));
    }
    if let Some((path, index)) = fontconfig_match("monospace") {
        candidates.push(("openless-ui-mono".to_owned(), path, index, false, true));
    }
    for (name, query) in [
        ("openless-cjk", ":lang=zh-cn"),
        ("openless-arabic", "Noto Sans Arabic"),
        ("openless-thai", "Noto Looped Thai"),
        ("openless-devanagari", "Noto Sans Devanagari UI"),
    ] {
        if let Some((path, index)) = fontconfig_match(query) {
            candidates.push((name.to_owned(), path, index, true, true));
        }
    }
    for (name, path) in [
        (
            "openless-legacy-cjk",
            "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
        ),
        (
            "openless-legacy-latin",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        ),
    ] {
        candidates.push((name.to_owned(), PathBuf::from(path), 0, true, true));
    }

    let mut fonts = egui::FontDefinitions::default();
    let mut proportional: Vec<String> = Vec::new();
    let mut monospace: Vec<String> = Vec::new();
    let mut seen: Vec<(PathBuf, u32)> = Vec::new();
    for (name, path, index, is_proportional, is_monospace) in candidates {
        if seen
            .iter()
            .any(|(seen_path, seen_index)| seen_path == &path && *seen_index == index)
        {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        seen.push((path, index));
        fonts.font_data.insert(
            name.clone(),
            egui::FontData {
                font: std::sync::Arc::new(bytes),
                index,
                tweak: Default::default(),
            }
            .into(),
        );
        if is_proportional {
            proportional.push(name.clone());
        }
        if is_monospace {
            monospace.push(name);
        }
    }
    for name in proportional.iter().rev() {
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, name.clone());
    }
    for name in monospace.iter().rev() {
        fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default()
            .insert(0, name.clone());
    }

    let regular_face = fontconfig_match(chosen.fontconfig_query());
    let medium_face = fontconfig_match(&format!("{}:weight=medium", chosen.fontconfig_query()));
    if let Some((path, index)) = medium_face {
        if regular_face.as_ref() != Some(&(path.clone(), index)) {
            if let Ok(bytes) = std::fs::read(&path) {
                fonts.font_data.insert(
                    MEDIUM_FACE.to_owned(),
                    egui::FontData {
                        font: std::sync::Arc::new(bytes),
                        index,
                        tweak: Default::default(),
                    }
                    .into(),
                );
                let mut chain = vec![MEDIUM_FACE.to_owned()];
                chain.extend(
                    fonts
                        .families
                        .get(&egui::FontFamily::Proportional)
                        .cloned()
                        .unwrap_or_default(),
                );
                fonts
                    .families
                    .insert(egui::FontFamily::Name(MEDIUM_FAMILY.into()), chain);
                if let Some(chain) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                    chain.insert(0, MEDIUM_FACE.to_owned());
                }
                MEDIUM_AVAILABLE.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }

    ctx.set_fonts(fonts);

    apply_visuals(ctx, openless_core::shared_types::ThemeMode::System);

    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        ctx.style_mut_of(theme, |style| {
            style.spacing.item_spacing = egui::vec2(8.0, 8.0);
            style.spacing.button_padding = egui::vec2(10.0, 6.0);
        });
    }
}

/// Enables physical-pixel edge feathering on `ctx`.
pub fn enable_antialiasing(ctx: &egui::Context) {
    ctx.tessellation_options_mut(|options| {
        options.feathering = true;
        options.feathering_size_in_pixels = 1.0;
    });
}

pub fn apply_visuals(ctx: &egui::Context, mode: openless_core::shared_types::ThemeMode) {
    let dark = match mode {
        openless_core::shared_types::ThemeMode::System => {
            ctx.system_theme() == Some(egui::Theme::Dark)
        }
        openless_core::shared_types::ThemeMode::Light => false,
        openless_core::shared_types::ThemeMode::Dark => true,
    };
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    if !dark {
        visuals.panel_fill = CANVAS;
        visuals.window_fill = SURFACE;
        visuals.faint_bg_color = SURFACE_2;
        visuals.selection.bg_fill = BLUE_SOFT;
    }
    visuals.selection.stroke = egui::Stroke::new(1.0, BLUE);
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(7);
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(7);
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(7);
    let hairline = egui::Stroke::new(0.5, if dark { LINE } else { LINE_STRONG });
    for state in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        state.bg_stroke = hairline;
        state.expansion = 0.0;
    }
    ctx.set_visuals(visuals);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn antialiasing_is_enabled_even_if_tessellation_was_disabled() {
        let ctx = egui::Context::default();
        ctx.tessellation_options_mut(|options| {
            options.feathering = false;
            options.feathering_size_in_pixels = 0.0;
        });
        enable_antialiasing(&ctx);
        ctx.tessellation_options(|options| {
            assert!(options.feathering);
            assert_eq!(options.feathering_size_in_pixels, 1.0);
        });
    }
}

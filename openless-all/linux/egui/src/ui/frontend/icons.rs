use eframe::egui;
use resvg::{tiny_skia, usvg};

use super::theme;

#[derive(Clone, Copy, Debug)]
pub enum IconName {
    Overview,
    History,
    Vocab,
    Style,
    SelectionAsk,
    Settings,
    Mic,
    Sparkle,
    Flask,
    Hash,
    Clock,
    Bolt,
    Copy,
    Search,
    Trash,
    Refresh,
    Download,
    Upload,
    Plus,
    Play,
    Stop,
    Close,
    Check,
    Send,
    Pin,
    Chat,
    Github,
    More,
    ChevronRight,
    ChevronLeft,
    Feather,
    Layout,
    Doc,
    Pencil,
    Grip,
    Cloud,
    Shield,
    Info,
    Help,
    External,
    #[allow(dead_code)]
    Monitor,
}

fn lucide_svg(icon: IconName) -> Option<(&'static str, &'static str)> {
    Some(match icon {
        IconName::Overview => (
            "Overview",
            include_str!("../../../assets/lucide/Overview.svg"),
        ),
        IconName::History => (
            "History",
            include_str!("../../../assets/lucide/History.svg"),
        ),
        IconName::Vocab => ("Vocab", include_str!("../../../assets/lucide/Vocab.svg")),
        IconName::Style => ("Style", include_str!("../../../assets/lucide/Style.svg")),
        IconName::SelectionAsk => (
            "SelectionAsk",
            include_str!("../../../assets/lucide/SelectionAsk.svg"),
        ),
        IconName::Settings => (
            "Settings",
            include_str!("../../../assets/lucide/Settings.svg"),
        ),
        IconName::Mic => ("Mic", include_str!("../../../assets/lucide/Mic.svg")),
        IconName::Sparkle => (
            "Sparkle",
            include_str!("../../../assets/lucide/Sparkle.svg"),
        ),
        IconName::Flask => ("Flask", include_str!("../../../assets/lucide/Flask.svg")),
        IconName::Hash => ("Hash", include_str!("../../../assets/lucide/Hash.svg")),
        IconName::Clock => ("Clock", include_str!("../../../assets/lucide/Clock.svg")),
        IconName::Bolt => ("Bolt", include_str!("../../../assets/lucide/Bolt.svg")),
        IconName::Copy => ("Copy", include_str!("../../../assets/lucide/Copy.svg")),
        IconName::Search => ("Search", include_str!("../../../assets/lucide/Search.svg")),
        IconName::Trash => ("Trash", include_str!("../../../assets/lucide/Trash.svg")),
        IconName::Refresh => (
            "Refresh",
            include_str!("../../../assets/lucide/Refresh.svg"),
        ),
        IconName::Download => (
            "Download",
            include_str!("../../../assets/lucide/Download.svg"),
        ),
        IconName::Upload => ("Upload", include_str!("../../../assets/lucide/Upload.svg")),
        IconName::Plus => ("Plus", include_str!("../../../assets/lucide/Plus.svg")),
        IconName::Play => ("Play", include_str!("../../../assets/lucide/Play.svg")),
        IconName::Stop => ("Stop", include_str!("../../../assets/lucide/Stop.svg")),
        IconName::Close => ("Close", include_str!("../../../assets/lucide/Close.svg")),
        IconName::Check => ("Check", include_str!("../../../assets/lucide/Check.svg")),
        IconName::Send => ("Send", include_str!("../../../assets/lucide/Send.svg")),
        IconName::Pin => ("Pin", include_str!("../../../assets/lucide/Pin.svg")),
        IconName::Chat => ("Chat", include_str!("../../../assets/lucide/Chat.svg")),
        IconName::More => ("More", include_str!("../../../assets/lucide/More.svg")),
        IconName::ChevronRight => (
            "ChevronRight",
            include_str!("../../../assets/lucide/ChevronRight.svg"),
        ),
        IconName::ChevronLeft => (
            "ChevronLeft",
            include_str!("../../../assets/lucide/ChevronLeft.svg"),
        ),
        IconName::Feather => (
            "Feather",
            include_str!("../../../assets/lucide/Feather.svg"),
        ),
        IconName::Layout => ("Layout", include_str!("../../../assets/lucide/Layout.svg")),
        IconName::Doc => ("Doc", include_str!("../../../assets/lucide/Doc.svg")),
        IconName::Pencil => ("Pencil", include_str!("../../../assets/lucide/Pencil.svg")),
        IconName::Grip => ("Grip", include_str!("../../../assets/lucide/Grip.svg")),
        IconName::Cloud => ("Cloud", include_str!("../../../assets/lucide/Cloud.svg")),
        IconName::Shield => ("Shield", include_str!("../../../assets/lucide/Shield.svg")),
        IconName::Info => ("Info", include_str!("../../../assets/lucide/Info.svg")),
        IconName::Help => ("Help", include_str!("../../../assets/lucide/Help.svg")),
        IconName::External => (
            "External",
            include_str!("../../../assets/lucide/External.svg"),
        ),
        IconName::Monitor => (
            "Monitor",
            include_str!("../../../assets/lucide/Monitor.svg"),
        ),
        IconName::Github => return None,
    })
}

const ICON_PIXELS: usize = 48;
const ICON_SIZE: f32 = 16.0;

fn rasterize_mask(source: &str) -> Option<egui::ColorImage> {
    let tree = usvg::Tree::from_str(source, &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(ICON_PIXELS as u32, ICON_PIXELS as u32)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(ICON_PIXELS as f32 / 24.0, ICON_PIXELS as f32 / 24.0),
        &mut pixmap.as_mut(),
    );
    let mut pixels = Vec::with_capacity(ICON_PIXELS * ICON_PIXELS * 4);
    for pixel in pixmap.data().as_chunks::<4>().0 {
        let alpha = pixel[3] as f32 / 255.0;
        let lifted = (alpha.powf(0.75) * 255.0).round().clamp(0.0, 255.0) as u8;
        pixels.extend_from_slice(&[255, 255, 255, lifted]);
    }
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [ICON_PIXELS, ICON_PIXELS],
        &pixels,
    ))
}

/// Draw a Tauri SVG icon outline recolored for this surface.
pub fn draw_icon(ui: &egui::Ui, center: egui::Pos2, icon: IconName, color: egui::Color32) {
    draw_icon_sized(ui, center, icon, color, ICON_SIZE);
}

pub fn draw_icon_sized(
    ui: &egui::Ui,
    center: egui::Pos2,
    icon: IconName,
    color: egui::Color32,
    size: f32,
) {
    let Some((name, svg)) = lucide_svg(icon) else {
        let p = ui.painter();
        p.circle_filled(center, 7.0, color.gamma_multiply(0.75));
        p.circle_filled(center + egui::vec2(0.0, 3.0), 3.4, theme::SURFACE_2);
        return;
    };
    let ctx = ui.ctx();
    let id = egui::Id::unique(("lucide-icon", name));
    let texture = ctx
        .data(|data| data.get_temp::<egui::TextureHandle>(id))
        .or_else(|| {
            let image = rasterize_mask(svg)?;
            let texture = ctx.load_texture(
                format!("lucide-{name}"),
                image,
                egui::TextureOptions::LINEAR,
            );
            ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
            Some(texture)
        });
    if let Some(texture) = texture {
        ui.painter().image(
            texture.id(),
            egui::Rect::from_center_size(center, egui::vec2(size, size)),
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            color,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_lucide_icon_rasterizes_to_a_nonempty_mask() {
        let icons = [
            IconName::Overview,
            IconName::History,
            IconName::Vocab,
            IconName::Style,
            IconName::SelectionAsk,
            IconName::Settings,
            IconName::Mic,
            IconName::Sparkle,
            IconName::Flask,
            IconName::Hash,
            IconName::Clock,
            IconName::Bolt,
            IconName::Copy,
            IconName::Search,
            IconName::Trash,
            IconName::Refresh,
            IconName::Download,
            IconName::Upload,
            IconName::Plus,
            IconName::Play,
            IconName::Stop,
            IconName::Close,
            IconName::Check,
            IconName::Send,
            IconName::Pin,
            IconName::Chat,
            IconName::More,
            IconName::ChevronRight,
            IconName::ChevronLeft,
            IconName::Feather,
            IconName::Layout,
            IconName::Doc,
            IconName::Pencil,
            IconName::Cloud,
            IconName::Shield,
            IconName::Info,
            IconName::Help,
            IconName::External,
            IconName::Monitor,
        ];
        for icon in icons {
            let (name, svg) = lucide_svg(icon).unwrap();
            let image = rasterize_mask(svg).unwrap_or_else(|| panic!("invalid SVG: {name}"));
            assert!(
                image.pixels.iter().any(|pixel| pixel.a() != 0),
                "empty SVG: {name}"
            );
        }
    }
}

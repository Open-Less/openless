use resvg::{tiny_skia, usvg};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconName {
    Close,
    Check,
}

fn paths(icon: IconName) -> &'static str {
    match icon {
        IconName::Close => r#"<path d="M18 6 6 18"/><path d="m6 6 12 12"/>"#,
        IconName::Check => r#"<path d="M20 6 9 17l-5-5"/>"#,
    }
}

/// Rasterizes a white coverage mask for `size` points (24-unit stroke space).
pub fn texture(
    ctx: &egui::Context,
    icon: IconName,
    size: f32,
    stroke_width: f32,
) -> Option<egui::TextureHandle> {
    let pixels = (size * ctx.pixels_per_point()).round().max(1.0) as u32;
    let id = egui::Id::unique(("lucide-icon", icon, pixels, (stroke_width * 100.0) as u32));
    if let Some(texture) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id)) {
        return Some(texture);
    }
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="{stroke_width}" stroke-linecap="round" stroke-linejoin="round">{}</svg>"##,
        paths(icon)
    );
    rasterize(ctx, id, pixels, &svg)
}

pub fn svg_texture(
    ctx: &egui::Context,
    name: &str,
    svg: &str,
    size: f32,
) -> Option<egui::TextureHandle> {
    let pixels = (size * ctx.pixels_per_point()).round().clamp(1.0, 512.0) as u32;
    let id = egui::Id::unique(("desktop-svg", name, pixels));
    ctx.data(|data| data.get_temp::<egui::TextureHandle>(id))
        .or_else(|| rasterize(ctx, id, pixels, svg))
}

fn rasterize(
    ctx: &egui::Context,
    id: egui::Id,
    pixels: u32,
    svg: &str,
) -> Option<egui::TextureHandle> {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(pixels, pixels)?;
    let scale = pixels as f32 / 24.0;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    // tiny-skia returns premultiplied white; the mask is the alpha channel.
    let mut rgba = Vec::with_capacity(pixmap.data().len());
    for pixel in pixmap.data().as_chunks::<4>().0 {
        rgba.extend_from_slice(&[255, 255, 255, pixel[3]]);
    }
    let image = egui::ColorImage::from_rgba_unmultiplied([pixels as usize; 2], &rgba);
    let texture = ctx.load_texture(
        format!("svg-{id:?}-{pixels}"),
        image,
        egui::TextureOptions::LINEAR,
    );
    ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
    Some(texture)
}

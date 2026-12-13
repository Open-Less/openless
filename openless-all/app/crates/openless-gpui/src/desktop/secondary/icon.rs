use anyhow::{Context, Result, ensure};

const SIDE: u32 = 128;

// Match the style-pack importer: only self-contained artwork reaches the renderer.
pub(super) fn normalized_svg(bytes: &[u8]) -> Result<Vec<u8>> {
    let source = std::str::from_utf8(bytes)?;
    let document = roxmltree::Document::parse(source)?;
    let root = document.root_element();
    ensure!(root.has_tag_name("svg"));
    for node in root.descendants().filter(|node| node.is_element()) {
        ensure!(!matches!(
            node.tag_name().name(),
            "image"
                | "feImage"
                | "foreignObject"
                | "script"
                | "iframe"
                | "object"
                | "embed"
                | "animate"
                | "set"
                | "animateMotion"
                | "animateTransform"
        ));
        for attribute in node.attributes() {
            ensure!(attribute.name() != "href" || attribute.value().trim().starts_with('#'));
            ensure!(!attribute.name().starts_with("on"));
            local_references(attribute.value())?;
        }
        if node.has_tag_name("style") {
            local_references(node.text().unwrap_or_default())?;
        }
    }
    let mut svg = String::from(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"128\" height=\"128\" preserveAspectRatio=\"xMidYMid meet\" ",
    );
    if root.attribute("viewBox").is_none() {
        let length = |key| -> Result<f32> {
            let value = root
                .attribute(key)
                .unwrap_or("24")
                .trim()
                .trim_end_matches("px")
                .parse::<f32>()?;
            ensure!(value.is_finite() && value > 0.);
            Ok(value)
        };
        svg.push_str(&format!(
            "viewBox=\"0 0 {} {}\" ",
            length("width")?,
            length("height")?
        ));
    }
    for attribute in root.attributes() {
        if matches!(attribute.name(), "width" | "height" | "preserveAspectRatio") {
            continue;
        }
        svg.push_str(&source[attribute.range()]);
        svg.push(' ');
    }
    svg.push('>');
    for child in root.children() {
        svg.push_str(&source[child.range()]);
    }
    svg.push_str("</svg>");
    Ok(svg.into_bytes())
}

fn local_references(text: &str) -> Result<()> {
    let css = text.to_ascii_lowercase();
    ensure!(!css.contains("@import"));
    for reference in css.split("url(").skip(1) {
        ensure!(
            reference
                .trim_start()
                .trim_start_matches(['\'', '"'])
                .starts_with('#')
        );
    }
    Ok(())
}

pub(super) fn encode_icon(image: &gpui::RenderImage) -> Result<Vec<u8>> {
    let pixels = image.as_bytes(0).context("Empty icon")?;
    ensure!(pixels.len() == (SIDE * SIDE * 4) as usize);
    // GPUI's SVG path returns the premultiplied RGBA pixmap from resvg.
    #[cfg(target_os = "linux")]
    {
        let size = tiny_skia::IntSize::from_wh(SIDE, SIDE).context("Invalid icon dimensions")?;
        let pixmap =
            tiny_skia::Pixmap::from_vec(pixels.to_vec(), size).context("Invalid icon data")?;
        Ok(pixmap.encode_png()?)
    }
    #[cfg(not(target_os = "linux"))]
    {
        use image::ImageEncoder;
        let mut rgba = pixels.to_vec();
        for pixel in rgba.chunks_exact_mut(4) {
            let alpha = u32::from(pixel[3]);
            if alpha == 0 || alpha == 255 {
                continue;
            }
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png).write_image(
            &rgba,
            SIDE,
            SIDE,
            image::ExtendedColorType::Rgba8,
        )?;
        Ok(png)
    }
}

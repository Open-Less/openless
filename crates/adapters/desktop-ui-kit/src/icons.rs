extern crate resvg;
extern crate roxmltree;

use crate::std::{prelude::rust_2024::*, str};
use resvg::{tiny_skia, usvg};

/// Render an explicitly picked SVG into the portable 128pt icon format.
/// Decode on the host's blocking pool. No external resources are resolved.
pub fn style_icon_png(svg: &[u8]) -> Option<Vec<u8>> {
    if svg.len() > 256 * 1024 {
        return None;
    }
    let source = str::from_utf8(svg).ok()?;
    let doc = roxmltree::Document::parse(source).ok()?;
    if !doc.root_element().has_tag_name("svg") {
        return None;
    }
    for node in doc.descendants().filter(|item| item.is_element()) {
        if matches!(
            node.tag_name().name(),
            "script"
                | "image"
                | "foreignObject"
                | "feImage"
                | "iframe"
                | "object"
                | "embed"
                | "animate"
                | "animateMotion"
                | "animateTransform"
                | "set"
        ) || node.attributes().any(|a| {
            a.name().starts_with("on")
                || (a.name() == "href" && !a.value().trim_start().starts_with('#'))
        }) {
            return None;
        }
    }
    let options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(source, &options).ok()?;
    let width = tree.size().width();
    let height = tree.size().height();
    let scale = 128. / width.max(height);
    let t = tiny_skia::Transform::from_row(
        scale,
        0.,
        0.,
        scale,
        (128. - width * scale) * 0.5,
        (128. - height * scale) * 0.5,
    );
    let mut icon = tiny_skia::Pixmap::new(128, 128)?;
    resvg::render(&tree, t, &mut icon.as_mut());
    let bytes = icon.encode_png().ok()?;
    (bytes.len() <= 64 * 1024).then_some(bytes)
}

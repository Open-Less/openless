extern crate image;
extern crate serde_json;
use super::{HashMap, gpui};
use crate::std::{borrow::Cow, include_str, prelude::rust_2024::*};

pub(super) struct Resources {
    icons: HashMap<String, String>,
}

impl Resources {
    pub(super) fn new() -> Result<Self, String> {
        let mut icons = HashMap::new();
        for (prefix, source) in [
            ("", include_str!("../../assets/icons.json")),
            ("", include_str!("../../assets/component-icons.json")),
            ("duotone/", include_str!("../../assets/duotone-icons.json")),
        ] {
            let items: HashMap<String, String> =
                serde_json::from_str(source).map_err(|e| e.to_string())?;
            for (key, svg) in items {
                icons.insert(crate::std::format!("{prefix}{key}"), svg);
            }
        }
        Ok(Self { icons })
    }
}

impl gpui::AssetSource for Resources {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let id = path
            .strip_prefix("icons/")
            .unwrap_or(path)
            .trim_end_matches(".svg");
        Ok(self
            .icons
            .get(id)
            .map(|icon| Cow::Owned(icon.as_bytes().to_vec())))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<gpui::SharedString>> {
        Ok(self
            .icons
            .keys()
            .filter(|key| key.starts_with(path))
            .cloned()
            .map(Into::into)
            .collect())
    }
}

/// The guide must have its brand mark on first paint, even on a suspended display.
pub(super) fn logo() -> crate::std::sync::Arc<gpui::RenderImage> {
    use crate::std::{
        sync::{Arc, LazyLock},
        vec,
    };
    static LOGO: LazyLock<Arc<gpui::RenderImage>> = LazyLock::new(|| {
        let mut pixels = image::load_from_memory(crate::std::include_bytes!(
            "../../../../../shared/assets/desktop/128x128@2x.png"
        ))
        .expect("embedded OpenLess PNG")
        .into_rgba8();
        for pixel in pixels.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        Arc::new(gpui::RenderImage::new(vec![image::Frame::new(pixels)]))
    });
    LOGO.clone()
}

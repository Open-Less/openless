use gpui::{AssetSource, Image, ImageFormat, SharedString};
use gpui_component::Icon;
use std::borrow::Cow;
use std::sync::{Arc, LazyLock};

static APP_ICON: LazyLock<Arc<Image>> = LazyLock::new(|| {
    Arc::new(Image::from_bytes(
        ImageFormat::Png,
        include_bytes!("../../../public/AppIcon.png").to_vec(),
    ))
});

pub fn app_icon() -> Arc<Image> {
    APP_ICON.clone()
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let icon: Option<&'static [u8]> = include!(concat!(env!("OUT_DIR"), "/icons.rs"));
        match icon {
            Some(bytes) => Ok(Some(Cow::Borrowed(bytes))),
            None => gpui_component_assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        gpui_component_assets::Assets.list(path)
    }
}

pub fn icon(name: &'static str) -> Icon {
    Icon::default().path(format!("openless/{name}.svg"))
}

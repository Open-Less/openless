use crate::{shell::Workspace, widgets::*};
use gpui::{prelude::*, *};
use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    sync::Arc,
};

use openless_application::desktop_files::AvatarLogin;

enum AvatarEntry {
    Loading,
    Ready(Arc<Image>),
    Failed,
}

#[derive(Default)]
pub struct Avatars {
    entries: HashMap<AvatarLogin, AvatarEntry>,
}

fn decode_image(bytes: Vec<u8>) -> Option<Arc<Image>> {
    let fmt = match image::guess_format(&bytes).ok()? {
        image::ImageFormat::Png => ImageFormat::Png,
        image::ImageFormat::Jpeg => ImageFormat::Jpeg,
        image::ImageFormat::WebP => ImageFormat::Webp,
        image::ImageFormat::Gif => ImageFormat::Gif,
        _ => return None,
    };
    Some(Arc::new(Image::from_bytes(fmt, bytes)))
}

fn monogram_colors(login: &str, dark: bool) -> (Hsla, Hsla) {
    let mut hasher = DefaultHasher::new();
    login.to_ascii_lowercase().hash(&mut hasher);
    let hue = ((hasher.finish() % 360) as f32) / 360.;
    if dark {
        (hsla(hue, 0.42, 0.28, 0.92), hsla(hue, 0.72, 0.84, 1.))
    } else {
        (hsla(hue, 0.55, 0.92, 1.), hsla(hue, 0.58, 0.34, 1.))
    }
}

impl Workspace {
    pub(crate) fn prefetch_avatar(
        &mut self,
        login: &str,
        github_id: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = AvatarLogin::parse(login) else {
            return;
        };
        if self.avatars.entries.contains_key(&key) {
            return;
        }
        self.avatars
            .entries
            .insert(key.clone(), AvatarEntry::Loading);
        let core = self.desktop.core.clone();
        let request = key.clone();
        let github_id = github_id.map(str::to_owned);
        self.work(
            cx,
            async move { core.github_avatar(request, github_id, decode_image).await },
            move |s, result, cx| {
                let entry = match result {
                    Ok(Some(image)) => AvatarEntry::Ready(image),
                    _ => AvatarEntry::Failed,
                };
                s.avatars.entries.insert(key, entry);
                cx.notify();
            },
        );
    }

    pub(crate) fn github_avatar(&self, login: &str, size: f32) -> Div {
        let p = self.p;
        let sanitized = AvatarLogin::parse(login);
        let image = sanitized
            .as_ref()
            .and_then(|key| match self.avatars.entries.get(key) {
                Some(AvatarEntry::Ready(img)) => Some(img.clone()),
                _ => None,
            });
        let base = div()
            .flex_shrink_0()
            .size(dp(size))
            .rounded_full()
            .overflow_hidden()
            .border_1()
            .border_color(p.line.opacity(0.75))
            .flex()
            .items_center()
            .justify_center();
        if let Some(image) = image {
            base.bg(p.surface).child(
                img(image)
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .rounded_full(),
            )
        } else {
            let clean = sanitized
                .as_ref()
                .map(AvatarLogin::as_str)
                .unwrap_or(login.trim().trim_start_matches('@'));
            let initial = clean
                .chars()
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_else(|| "?".to_string());
            let (bg, fg) = monogram_colors(clean, p.dark);
            base.bg(bg).child(
                label(initial, (size * 0.48).clamp(9., 15.), fg).font_weight(FontWeight::SEMIBOLD),
            )
        }
    }
}

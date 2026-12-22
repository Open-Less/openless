use crate::{shell::Workspace, widgets::*};
use gpui::{prelude::*, *};
use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    sync::Arc,
    time::Duration,
};

use openless_application::desktop_files::{AvatarCache, MAX_AVATAR_BYTES};

enum AvatarEntry {
    Loading,
    Ready(Arc<Image>),
    Failed,
}

#[derive(Default)]
pub struct Avatars {
    entries: HashMap<String, AvatarEntry>,
}

fn sanitize_login(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches('@');
    if trimmed.is_empty() || trimmed.len() > 39 {
        return None;
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return None;
    }
    Some(trimmed.to_ascii_lowercase())
}

fn decode_image(bytes: Vec<u8>) -> Option<Arc<Image>> {
    if bytes.is_empty() || bytes.len() > MAX_AVATAR_BYTES {
        return None;
    }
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
        let Some(key) = sanitize_login(login) else {
            return;
        };
        if self.avatars.entries.contains_key(&key) {
            return;
        }
        self.avatars
            .entries
            .insert(key.clone(), AvatarEntry::Loading);
        let cache_dir = self.desktop.core.config().cache_dir.clone();
        let numeric_id = github_id
            .map(str::trim)
            .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
            .map(ToOwned::to_owned);
        let url = if let Some(id) = numeric_id {
            format!("https://avatars.githubusercontent.com/u/{id}?v=4&s=96")
        } else {
            format!("https://github.com/{key}.png?size=96")
        };
        let key_for_task = key.clone();
        self.work(
            cx,
            async move {
                let Some(cache) = AvatarCache::new(&cache_dir, &key_for_task) else {
                    return Ok(None);
                };
                let (cache, cached) = tokio::task::spawn_blocking(move || {
                    let image = cache.load().and_then(decode_image);
                    (cache, image)
                })
                .await?;
                if cached.is_some() {
                    return Ok(cached);
                }
                let response = openless_core::net::http()
                    .get(&url)
                    .header("User-Agent", "OpenLess")
                    .timeout(Duration::from_secs(8))
                    .send()
                    .await;
                let Ok(mut resp) = response else {
                    return Ok(None);
                };
                if !resp.status().is_success() {
                    return Ok(None);
                }
                let mut raw = Vec::new();
                while let Some(chunk) = resp.chunk().await? {
                    if chunk.len() > MAX_AVATAR_BYTES - raw.len() {
                        return Ok(None);
                    }
                    raw.extend_from_slice(&chunk);
                }
                let Some(decoded) = decode_image(raw.clone()) else {
                    return Ok(None);
                };
                let _ = tokio::task::spawn_blocking(move || cache.store(&raw)).await;
                Ok(Some(decoded))
            },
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
        let sanitized = sanitize_login(login);
        let image = sanitized
            .as_deref()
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
                .as_deref()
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

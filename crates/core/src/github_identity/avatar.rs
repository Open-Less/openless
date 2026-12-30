//! Resolve public avatar metadata and fetch bounded bytes. The caller supplies its image decoder.
use crate::OpenLessBackend;
use openless_application::desktop_files::{AvatarCache, AvatarLogin, MAX_AVATAR_BYTES};
use std::time::Duration;

fn endpoint(login: &AvatarLogin, github_id: Option<&str>) -> String {
    if let Some(id) = github_id
        .map(str::trim)
        .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
    {
        format!("https://avatars.githubusercontent.com/u/{id}?v=4&s=96")
    } else {
        format!("https://github.com/{}.png?size=96", login.as_str())
    }
}

impl OpenLessBackend {
    pub async fn github_avatar<T: Send + 'static>(
        &self,
        login: AvatarLogin,
        github_id: Option<String>,
        decode: fn(Vec<u8>) -> Option<T>,
    ) -> anyhow::Result<Option<T>> {
        let cache = AvatarCache::new(&self.config().cache_dir, &login);
        let (cache, cached) = tokio::task::spawn_blocking(move || {
            let image = cache.load().and_then(decode);
            (cache, image)
        })
        .await?;
        if cached.is_some() {
            return Ok(cached);
        }
        let response = crate::net::http()
            .get(endpoint(&login, github_id.as_deref()))
            .header("User-Agent", "OpenLess")
            .timeout(Duration::from_secs(8))
            .send()
            .await;
        let Ok(mut response) = response else {
            return Ok(None);
        };
        if !response.status().is_success() {
            return Ok(None);
        }
        let mut raw = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if chunk.len() > MAX_AVATAR_BYTES - raw.len() {
                return Ok(None);
            }
            raw.extend_from_slice(&chunk);
        }
        let Some(decoded) = decode(raw.clone()) else {
            return Ok(None);
        };
        let _ = tokio::task::spawn_blocking(move || cache.store(&raw)).await;
        Ok(Some(decoded))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_id_has_priority_and_invalid_ids_use_the_validated_login() {
        let login = AvatarLogin::parse("  @Open-Less ").unwrap();
        assert_eq!(
            endpoint(&login, Some(" 349 ")),
            "https://avatars.githubusercontent.com/u/349?v=4&s=96"
        );
        for id in [None, Some(""), Some("123?foo"), Some("/other")] {
            assert_eq!(
                endpoint(&login, id),
                "https://github.com/open-less.png?size=96"
            );
        }
    }

    #[tokio::test]
    async fn a_valid_cached_avatar_is_returned_without_a_request() {
        let dir = crate::testing::TestDataDir::new("cached-avatar");
        let root = dir.path();
        let core = OpenLessBackend::new(
            crate::BackendConfig {
                data_dir: root.to_owned(),
                cache_dir: root.join("cache"),
                ..Default::default()
            },
            crate::BackendDependencies::unsupported(),
        )
        .unwrap();
        let login = AvatarLogin::parse("example").unwrap();
        AvatarCache::new(&core.config().cache_dir, &login)
            .store(b"image")
            .unwrap();
        let data = core.github_avatar(login, None, Some).await.unwrap();
        assert_eq!(data.unwrap(), b"image");
    }
}

//! Concurrent CDN and GitHub release discovery with transport sampling.

use crate::types::UpdateChannel;
#[path = "update_source/artifact_fallback.rs"]
mod artifact_fallback;
#[path = "update_source/signature_index.rs"]
mod signature_index;
pub(crate) use artifact_fallback::{
    github_fallback_for_cdn_artifact, resolve_artifact_download_url,
};

pub(crate) const CDN_BASE: &str = "https://dl.aeoform.com";

/// Returns the updater manifest URL template with `{{target}}` / `{{arch}}` placeholders.
pub fn endpoint_template(channel: UpdateChannel) -> String {
    let (path, suffix) = match channel {
        UpdateChannel::Stable => ("stable", ""),
        UpdateChannel::Beta => ("beta", "-beta"),
    };
    format!("{CDN_BASE}/updates/{path}/latest-{{{{target}}}}-{{{{arch}}}}{suffix}.json")
}

/// Builds a concrete manifest URL for `channel`, `target`, and `arch`.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn manifest_url(channel: UpdateChannel, target: &str, arch: &str) -> String {
    endpoint_template(channel)
        .replace("{{target}}", target)
        .replace("{{arch}}", arch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_endpoint_has_no_beta_marker() {
        let url = endpoint_template(UpdateChannel::Stable);
        assert!(
            !url.ends_with('/'),
            "endpoint must not end with a slash: {url}"
        );
        assert!(url.starts_with("https://dl.aeoform.com/updates/stable/"));
        assert!(url.contains("{{target}}") && url.contains("{{arch}}"));
        assert!(!url.contains("beta"));
    }

    #[test]
    fn beta_endpoint_is_a_separate_path_with_suffix() {
        let url = endpoint_template(UpdateChannel::Beta);
        assert!(url.starts_with("https://dl.aeoform.com/updates/beta/"));
        assert!(url.ends_with("-{{target}}-{{arch}}-beta.json"));
    }

    #[test]
    fn manifest_url_substitutes_every_token() {
        for (channel, expected) in [
            (
                UpdateChannel::Stable,
                "https://dl.aeoform.com/updates/stable/latest-darwin-aarch64.json",
            ),
            (
                UpdateChannel::Beta,
                "https://dl.aeoform.com/updates/beta/latest-darwin-aarch64-beta.json",
            ),
        ] {
            let url = manifest_url(channel, "darwin", "aarch64");
            assert_eq!(url, expected);
            assert!(!url.contains("{{"), "unsubstituted token in {url}");
        }
    }

    #[test]
    fn manifest_url_covers_every_published_target() {
        for (target, arch, expected) in [
            ("darwin", "aarch64", "latest-darwin-aarch64.json"),
            ("darwin", "x86_64", "latest-darwin-x86_64.json"),
            ("windows", "x86_64", "latest-windows-x86_64.json"),
            ("android", "aarch64", "latest-android-aarch64.json"),
            ("android", "armv7", "latest-android-armv7.json"),
            ("android", "x86_64", "latest-android-x86_64.json"),
            ("android", "i686", "latest-android-i686.json"),
        ] {
            assert!(
                manifest_url(UpdateChannel::Stable, target, arch).ends_with(expected),
                "{target}/{arch} should resolve to {expected}"
            );
            assert!(
                manifest_url(UpdateChannel::Beta, target, arch)
                    .ends_with(&expected.replace(".json", "-beta.json")),
                "{target}/{arch} beta should carry the -beta suffix"
            );
        }
    }

    #[test]
    fn cdn_base_has_no_trailing_slash() {
        assert!(!CDN_BASE.ends_with('/'));
        assert!(endpoint_template(UpdateChannel::Stable).starts_with(CDN_BASE));
    }
}

fn github_feed_tag(feed: &str, channel: UpdateChannel) -> Option<&str> {
    github_feed_tags(feed, channel).into_iter().next()
}

fn github_feed_tags(feed: &str, channel: UpdateChannel) -> Vec<&str> {
    let mut tags: Vec<_> = feed
        .split("<entry>")
        .skip(1)
        .filter_map(|entry| {
            let entry = entry.split("</entry>").next()?;
            let tag = entry
                .split("href=\"https://github.com/Open-Less/openless/releases/tag/")
                .nth(1)?
                .split('"')
                .next()?;
            let version = semver::Version::parse(
                tag.strip_prefix('v')
                    .unwrap_or(tag)
                    .strip_suffix("-tauri")?,
            )
            .ok()?;
            let matches = match channel {
                UpdateChannel::Stable => version.pre.is_empty(),
                UpdateChannel::Beta => version
                    .pre
                    .as_str()
                    .to_ascii_lowercase()
                    .starts_with("beta."),
            };
            matches.then_some((version, tag))
        })
        .collect();
    tags.sort_by(|a, b| b.0.cmp_precedence(&a.0));
    tags.dedup_by(|a, b| a.1 == b.1);
    tags.into_iter().map(|(_, tag)| tag).collect()
}

#[path = "update_source/android.rs"]
#[cfg_attr(not(any(target_os = "android", test)), allow(dead_code))]
mod android;
#[allow(unused_imports)]
pub(crate) use android::*;

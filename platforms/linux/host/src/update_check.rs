pub const RELEASES_URL: &str = "https://github.com/Open-Less/openless/releases";
const RELEASES_ATOM: &str = "https://github.com/Open-Less/openless/releases.atom";
const CHECK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateChannel {
    Stable,
    Beta,
}

impl UpdateChannel {
    pub fn is_beta(self) -> bool {
        matches!(self, Self::Beta)
    }
}

pub fn app_version() -> &'static str {
    env!("OPENLESS_APP_VERSION")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub version: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateCheck {
    pub current: String,
    pub latest: Release,
    pub newer: bool,
}

pub fn parse_releases(atom: &str) -> Vec<Release> {
    let mut releases = Vec::new();
    for entry in atom.split("<entry>").skip(1) {
        let entry = entry.split("</entry>").next().unwrap_or(entry);
        let Some(tag) = text_of(entry, "id")
            .and_then(|id| id.rsplit('/').next().map(str::to_string))
            .filter(|tag| tag.starts_with('v'))
        else {
            continue;
        };
        let Some(url) = tag_link_href(entry) else {
            continue;
        };
        let Some(version) = release_version(&tag) else {
            continue;
        };
        releases.push(Release { tag, version, url });
    }
    releases
}

pub fn release_version(tag: &str) -> Option<String> {
    let tag = tag.trim();
    let tag = tag.strip_prefix('v')?;
    let tag = tag.strip_suffix("-tauri")?;
    (!tag.is_empty() && tag.starts_with(|c: char| c.is_ascii_digit())).then(|| tag.to_string())
}

pub fn select(channel: UpdateChannel, releases: &[Release]) -> Option<&Release> {
    releases
        .iter()
        .find(|release| channel.is_beta() || !is_prerelease(&release.version))
}

fn is_prerelease(version: &str) -> bool {
    version.contains('-')
}

pub fn is_newer(current: &str, candidate: &str) -> bool {
    match (parse_version(current), parse_version(candidate)) {
        (Some(current), Some(candidate)) => candidate > current,
        _ => trimmed(current) != trimmed(candidate),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedVersion(Vec<u64>, Option<(String, u64)>);

impl Ord for ParsedVersion {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        let digits = self.0.len().max(other.0.len());
        for index in 0..digits {
            let left = self.0.get(index).copied().unwrap_or(0);
            let right = other.0.get(index).copied().unwrap_or(0);
            match left.cmp(&right) {
                Ordering::Equal => {}
                order => return order,
            }
        }
        match (&self.1, &other.1) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(left), Some(right)) => left.cmp(right),
        }
    }
}

impl PartialOrd for ParsedVersion {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

fn parse_version(raw: &str) -> Option<ParsedVersion> {
    let trimmed = trimmed(raw);
    let (base, pre) = match trimmed.split_once('-') {
        Some((base, pre)) => (base, Some(pre)),
        None => (trimmed.as_str(), None),
    };
    let numbers = base
        .split('.')
        .map(|part| part.parse::<u64>().ok())
        .collect::<Option<Vec<u64>>>()?;
    let pre = pre.and_then(|pre| {
        let (name, index) = pre.rsplit_once('.')?;
        let index = index.parse::<u64>().ok()?;
        Some((name.to_ascii_lowercase(), index))
    });
    Some(ParsedVersion(numbers, pre))
}

fn trimmed(raw: &str) -> String {
    let raw = raw.trim();
    if let Some((head, tail)) = raw.rsplit_once('-') {
        if !head.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) {
            return head.to_string();
        }
    }
    raw.to_string()
}

pub async fn check(channel: UpdateChannel) -> Result<Option<UpdateCheck>, String> {
    let response = openless_core::net::send_with_retry(|| {
        openless_core::net::http()
            .get(RELEASES_ATOM)
            .timeout(CHECK_TIMEOUT)
    })
    .await
    .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!("releases.atom: HTTP {}", response.status()));
    }
    let body = response.text().await.map_err(|error| error.to_string())?;
    let releases = parse_releases(&body);
    let Some(latest) = select(channel, &releases).cloned() else {
        return Ok(None);
    };
    let current = env!("OPENLESS_APP_VERSION").to_string();
    Ok(Some(UpdateCheck {
        newer: is_newer(&current, &latest.version),
        current,
        latest,
    }))
}

fn text_of(entry: &str, tag: &str) -> Option<String> {
    let start = entry.find(&format!("<{tag}>"))? + tag.len() + 2;
    let end = entry[start..].find(&format!("</{tag}>"))? + start;
    let value = entry[start..end].trim();
    (!value.is_empty()).then(|| unescape(value))
}

fn tag_link_href(entry: &str) -> Option<String> {
    let mut rest = entry;
    while let Some(start) = rest.find("<link") {
        rest = &rest[start..];
        let tag_end = rest.find('>')?;
        let element = &rest[..tag_end];
        if let Some(href_start) = element.find("href=\"") {
            let href = &element[href_start + "href=\"".len()..];
            if let Some(href_end) = href.find('"') {
                let value = &href[..href_end];
                if value.contains("/releases/tag/") {
                    return Some(value.to_string());
                }
            }
        }
        rest = &rest[tag_end..];
    }
    None
}

fn unescape(value: &str) -> String {
    value
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}

#[cfg(test)]
mod tests {
    use super::*;

    const ATOM: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <entry>
    <id>tag:github.com,2008:Repository/1222252809/v2.0.2-Beta.4-tauri</id>
    <link rel="alternate" type="text/html" href="https://github.com/Open-Less/openless/releases/tag/v2.0.2-Beta.4-tauri"/>
    <title>OpenLess v2.0.2-Beta.4-tauri</title>
  </entry>
  <entry>
    <id>tag:github.com,2008:Repository/1222252809/v2.0.2-Beta.3-tauri</id>
    <link rel="alternate" type="text/html" href="https://github.com/Open-Less/openless/releases/tag/v2.0.2-Beta.3-tauri"/>
    <title>OpenLess v2.0.2-Beta.3-tauri</title>
  </entry>
  <entry>
    <id>tag:github.com,2008:Repository/1222252809/v2.0.1-tauri</id>
    <link rel="alternate" type="text/html" href="https://github.com/Open-Less/openless/releases/tag/v2.0.1-tauri"/>
    <title>OpenLess v2.0.1-tauri</title>
  </entry>
  <entry>
    <id>tag:github.com,2008:Repository/1222252809/nightly-scratch</id>
    <link rel="alternate" type="text/html" href="https://example.invalid/x"/>
    <title>nightly-scratch</title>
  </entry>
</feed>"#;

    #[test]
    fn releases_parse_in_feed_order_and_skip_unrelated_tags() {
        let releases = parse_releases(ATOM);
        let versions: Vec<_> = releases.iter().map(|r| r.version.as_str()).collect();
        assert_eq!(versions, ["2.0.2-Beta.4", "2.0.2-Beta.3", "2.0.1"]);
        assert_eq!(
            releases[0].url,
            "https://github.com/Open-Less/openless/releases/tag/v2.0.2-Beta.4-tauri"
        );
    }

    #[test]
    fn stable_channel_skips_beta_tags() {
        let releases = parse_releases(ATOM);
        let stable = select(UpdateChannel::Stable, &releases).expect("stable release");
        assert_eq!(stable.version, "2.0.1");
        let beta = select(UpdateChannel::Beta, &releases).expect("beta release");
        assert_eq!(beta.version, "2.0.2-Beta.4");
    }

    #[test]
    fn version_comparison_ignores_the_build_revision() {
        assert!(!is_newer("2.0.2-Beta.3-149", "2.0.2-Beta.3"));
        assert!(is_newer("2.0.2-Beta.3-149", "2.0.2-Beta.4"));
        assert!(is_newer("2.0.2-Beta.3-149", "2.0.2"));
        assert!(!is_newer("2.0.2-Beta.3-149", "2.0.1"));
        assert!(is_newer("2.0.2-Beta.9", "2.0.2-Beta.10"));
        assert!(!is_newer("2.0.2", "2.0.2-Beta.4"));
    }

    #[tokio::test]
    #[ignore = "requires network access to github.com"]
    async fn live_atom_yields_a_comparable_release() {
        let check = check(UpdateChannel::Beta).await.expect("live check");
        let check = check.expect("at least one published release");
        assert!(check.latest.version.starts_with("2."), "{check:?}");
        assert!(check.latest.url.contains("/releases/tag/"), "{check:?}");
        assert_eq!(check.current, env!("OPENLESS_APP_VERSION"));
    }

    #[test]
    fn missing_channel_release_is_not_an_error() {
        let empty = parse_releases("<feed></feed>");
        assert!(select(UpdateChannel::Stable, &empty).is_none());
    }
}

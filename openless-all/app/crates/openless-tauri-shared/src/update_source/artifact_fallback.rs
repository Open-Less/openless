//! Adapted from PR #1399: prefer the Aliyun binary, retain the same signed bytes on GitHub.
use futures_util::StreamExt;
use std::time::Duration;
use url::Url;
const PROBE_BUDGET: Duration = Duration::from_secs(4);
const BUDGET: Duration = Duration::from_secs(8);

fn decode(encoded: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(encoded.len());
    let mut chars = encoded.as_bytes().iter().copied();
    while let Some(ch) = chars.next() {
        bytes.push(if ch == b'%' {
            let high = (chars.next()? as char).to_digit(16)?;
            let low = (chars.next()? as char).to_digit(16)?;
            (high * 16 + low) as u8
        } else {
            ch
        });
    }
    let result = String::from_utf8(bytes).ok()?;
    (!result.contains(['/', '\\', '\0'])).then_some(result)
}

fn segment(value: &str) -> bool {
    !value.is_empty() && !value.contains("..") && !value.contains(['/', '\\', '\0'])
}
fn encode(value: &str) -> String {
    let mut output = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            output.push(byte as char);
        } else {
            output.push_str(&format!("%{byte:02X}"));
        }
    }
    output
}
fn parts(raw: &str, github: bool) -> Option<(String, String)> {
    let url = url::Url::parse(raw).ok()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let prefix = if github {
        if url.host_str()? != "github.com" {
            return None;
        }
        "/Open-Less/openless/releases/download/"
    } else {
        if url.host_str()? != "dl.aeoform.com" {
            return None;
        }
        "/releases/"
    };
    let mut path = url.path().strip_prefix(prefix)?.split('/');
    let tag = decode(path.next()?)?;
    let asset = decode(path.next()?)?;
    if path.next().is_some() || !segment(&tag) || !segment(&asset) {
        return None;
    }
    Some((tag, asset))
}
pub fn github_fallback_for_cdn_artifact(raw: &str) -> Option<String> {
    let (tag, asset) = parts(raw, false)?;
    Some(format!(
        "https://github.com/Open-Less/openless/releases/download/{}/{}",
        encode(&tag),
        encode(&asset)
    ))
}
fn aliyun_for_github(raw: &str) -> Option<String> {
    let (tag, asset) = parts(raw, true)?;
    Some(format!(
        "https://dl.aeoform.com/releases/{}/{}",
        encode(&tag),
        encode(&asset)
    ))
}
fn legacy_github_mirror_url(url: &Url) -> bool {
    url.host_str() == Some("fastgit.cc")
        && url
            .path()
            .starts_with("/https://github.com/Open-Less/openless/releases/")
}

fn allowed_update_download_url(url: &Url) -> bool {
    safe_https(url)
        && (url.host_str() == Some("github.com")
            && url.path().starts_with("/Open-Less/openless/releases/")
            || legacy_github_mirror_url(url)
            || url.host_str() == Some("dl.aeoform.com") && url.path().starts_with("/releases/"))
}

fn safe_https(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port_or_known_default() == Some(443)
}

fn allowed_request(url: &Url, redirected: bool) -> bool {
    if !safe_https(url) {
        return false;
    }
    match url.host_str() {
        Some("github.com") => url.path().starts_with("/Open-Less/openless/releases"),
        Some("api.github.com") => url.path().starts_with("/repos/Open-Less/openless/releases"),
        Some("fastgit.cc") => legacy_github_mirror_url(url),
        Some("dl.aeoform.com") => {
            url.path().starts_with("/releases/") || url.path().starts_with("/updates/")
        }
        Some("release-assets.githubusercontent.com" | "objects.githubusercontent.com") => {
            redirected
        }
        _ => false,
    }
}

/// Preserve the shared proxy/TLS policy while checking every redirect before sending it.
async fn update_get(
    mut url: Url,
    budget: Duration,
    range: bool,
) -> Result<reqwest::Response, String> {
    tokio::time::timeout(budget, async {
        for hop in 0..=5 {
            if !allowed_request(&url, hop > 0) {
                return Err("update URL is not an allowed HTTPS origin".into());
            }
            let mut request = openless_core::net::anonymous_no_redirect_http()
                .get(url.clone())
                .header(reqwest::header::USER_AGENT, "OpenLess-Updater")
                .timeout(budget);
            if range {
                request = request.header(reqwest::header::RANGE, "bytes=0-65535");
            }
            let response = request.send().await.map_err(|e| e.to_string())?;
            if response.status().is_redirection() {
                let next = response
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or("redirect missing location")?;
                url = url.join(next).map_err(|e| e.to_string())?;
            } else {
                return if response.status().is_success() {
                    Ok(response)
                } else {
                    Err(format!("update HTTP status {}", response.status().as_u16()))
                };
            }
        }
        Err("too many update redirects".into())
    })
    .await
    .map_err(|_| "update request timed out".to_string())?
}

async fn probe_download(url: &str) -> Option<(f64, f64)> {
    let url = Url::parse(url).ok()?;
    if !allowed_update_download_url(&url) {
        return None;
    }
    tokio::time::timeout(PROBE_BUDGET, async {
        let started = std::time::Instant::now();
        let response = update_get(url, PROBE_BUDGET, true).await.ok()?;
        let transfer = std::time::Instant::now();
        let mut stream = response.bytes_stream();
        let first = stream.next().await?.ok()?;
        let latency = started.elapsed().as_secs_f64();
        let mut bytes = first.len().min(65536);
        while bytes < 65536 {
            match stream.next().await {
                Some(Ok(chunk)) => bytes = bytes.saturating_add(chunk.len()).min(65536),
                Some(Err(_)) => return None,
                None => break,
            }
        }
        (bytes > 0).then(|| {
            (
                latency,
                bytes as f64 / transfer.elapsed().as_secs_f64().max(0.001),
            )
        })
    })
    .await
    .ok()
    .flatten()
}

/// A failed/forbidden HEAD is confirmed with a bounded range request. Redirects
/// use the updater's existing origin allowlist; neither probe buffers the payload.
async fn available(raw: &str) -> bool {
    let Ok(url) = url::Url::parse(raw) else {
        return false;
    };
    let client = openless_core::net::anonymous_no_redirect_http();
    let status = match client.head(url.clone()).timeout(BUDGET).send().await {
        Ok(response) => response.status(),
        Err(_) => return false,
    };
    if status.is_success() {
        return true;
    }
    if !status.is_redirection()
        && status != reqwest::StatusCode::FORBIDDEN
        && status != reqwest::StatusCode::METHOD_NOT_ALLOWED
    {
        return false;
    }
    tokio::time::timeout(BUDGET, probe_download(raw))
        .await
        .ok()
        .flatten()
        .is_some()
}
pub async fn resolve_artifact_download_url(raw: &str) -> String {
    let cdn = if parts(raw, false).is_some() {
        raw.to_string()
    } else if let Some(cdn) = aliyun_for_github(raw) {
        cdn
    } else {
        return raw.to_string();
    };
    if available(&cdn).await {
        cdn
    } else {
        github_fallback_for_cdn_artifact(&cdn).unwrap_or_else(|| raw.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_asset_mapping_and_rejection() {
        let cdn =
            "https://dl.aeoform.com/releases/v2-Beta.1-tauri/OpenLess_2%2Bbuild_x64-setup.exe";
        let github = github_fallback_for_cdn_artifact(cdn).unwrap();
        assert_eq!(aliyun_for_github(&github).unwrap(), cdn);
        assert_eq!(
            github_fallback_for_cdn_artifact(&cdn.replace("%2B", "+")).unwrap(),
            github
        );
        for invalid in [
            "http://dl.aeoform.com/releases/v2/a",
            "https://dl.aeoform.com.attacker.invalid/releases/v2/a",
            "https://u@dl.aeoform.com/releases/v2/a",
            "https://dl.aeoform.com/releases/v2/a%2Fb",
            "https://dl.aeoform.com/releases/v2/a?x=1",
            "https://dl.aeoform.com/releases/v2/a/b",
            "https://dl.aeoform.com/releases/v2/%2e%2e",
            "https://dl.aeoform.com/updates/beta/latest.json",
        ] {
            assert!(
                github_fallback_for_cdn_artifact(invalid).is_none(),
                "{invalid}"
            );
        }
    }
}

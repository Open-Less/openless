//! Shared connection-pooled HTTP clients and connection-layer retry helper.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use once_cell::sync::Lazy;
use parking_lot::Mutex;

pub use reqwest::Client as HttpClient;

/// Global toggle controlling whether shared HTTP clients follow the system proxy.
static USE_SYSTEM_PROXY: AtomicBool = AtomicBool::new(true);

/// Shared reqwest::Client cache keyed by (discriminator, no_proxy).
static CACHE: Lazy<Mutex<HashMap<(u64, bool), reqwest::Client>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

pub fn use_system_proxy() -> bool {
    USE_SYSTEM_PROXY.load(Ordering::Relaxed)
}

/// Updates the system-proxy toggle and invalidates cached HTTP clients.
pub fn set_use_system_proxy(enabled: bool) {
    USE_SYSTEM_PROXY.store(enabled, Ordering::Relaxed);
    CACHE.lock().clear();
}

/// Returns true if requests to base_url should bypass the system proxy.
pub fn should_bypass_proxy(base_url: &str, use_system_proxy: bool) -> bool {
    !use_system_proxy || is_loopback_url(base_url)
}

fn is_loopback_url(base_url: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(base_url.trim()) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Base reqwest::ClientBuilder with connect timeout, pooling, and proxy policy.
fn base_client_builder(no_proxy: bool) -> reqwest::ClientBuilder {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(8))
        .pool_idle_timeout(Duration::from_secs(90))
        .pool_max_idle_per_host(8)
        .tcp_keepalive(Duration::from_secs(30))
        .user_agent(concat!("OpenLess/", env!("CARGO_PKG_VERSION")));
    if no_proxy {
        builder = builder.no_proxy();
    }
    builder
}

/// Returns the process-wide shared HTTP client.
pub fn http() -> reqwest::Client {
    let no_proxy = !use_system_proxy();
    cached_client((0, no_proxy), || {
        base_client_builder(no_proxy)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

/// Warm HTTP response latency, not DNS/TLS setup or a marketplace listing download.
#[cfg(target_os = "linux")]
pub async fn linux_network_latency() -> Option<u64> {
    let url = format!("{}/packs?limit=1", crate::MARKETPLACE_BASE_URL);
    warm_latency(anonymous_no_redirect_http(), &url).await
}

#[cfg(target_os = "linux")]
async fn warm_latency(client: HttpClient, url: &str) -> Option<u64> {
    tokio::time::timeout(Duration::from_secs(8), async {
        // HEAD has no response body, so the pool can immediately reuse the connection.
        let probe = || async {
            let response = client.head(url).send().await.ok()?;
            // A GET-only endpoint can reject HEAD even though the host is reachable.
            (response.status().is_success() || response.status() == reqwest::StatusCode::METHOD_NOT_ALLOWED)
                .then_some(())
        };
        probe().await?;
        let start = std::time::Instant::now();
        probe().await?;
        Some(start.elapsed().as_millis() as u64)
    })
    .await
    .ok()?
}

/// No-redirect HTTP client for credential-bearing requests.
pub fn credential_http() -> reqwest::Client {
    credential_http_for_url("")
}

/// No-redirect HTTP client respecting per-URL loopback proxy bypass.
pub fn credential_http_for_url(base_url: &str) -> reqwest::Client {
    let no_proxy = should_bypass_proxy(base_url, use_system_proxy());
    cached_client((1, no_proxy), || {
        base_client_builder(no_proxy)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("build no-redirect credential HTTP client")
    })
}

/// Anonymous HTTP client for public endpoints that must fail closed on redirects.
pub fn anonymous_no_redirect_http() -> reqwest::Client {
    let no_proxy = !use_system_proxy();
    cached_client((2, no_proxy), || {
        base_client_builder(no_proxy)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("build anonymous no-redirect HTTP client")
    })
}

/// Shared HTTP client for model metadata and ranged downloads.
pub fn model_http() -> reqwest::Client {
    let no_proxy = !use_system_proxy();
    cached_client((3, no_proxy), || {
        base_client_builder(no_proxy)
            .redirect(reqwest::redirect::Policy::limited(5))
            .timeout(Duration::from_secs(120))
            .build()
            .expect("build model HTTP client")
    })
}

/// Returns a cached reqwest::Client for (timeout_secs, no_proxy), building on miss.
pub fn cached_client<F>(key: (u64, bool), build: F) -> reqwest::Client
where
    F: FnOnce() -> reqwest::Client,
{
    CACHE.lock().entry(key).or_insert_with(build).clone()
}

/// Uses the same pool for prewarming and provider requests.
pub(crate) fn provider_http(base_url: &str, timeout_secs: u64) -> HttpClient {
    let no_proxy = should_bypass_proxy(base_url, use_system_proxy());
    cached_client((timeout_secs, no_proxy), || {
        crate::polish::http_client_builder(base_url, timeout_secs)
            .build()
            .unwrap_or_else(|_| HttpClient::new())
    })
}

/// Best-effort connection prewarm for text polish and translation.
pub async fn prewarm_llm_origin(base_url: &str) {
    prewarm_provider_origin(base_url, crate::polish::POLISH_CLIENT_HARD_CAP_SECS).await;
}

/// Best-effort connection prewarm for the Omni dictation pipeline.
pub async fn prewarm_omni_origin(base_url: &str) {
    prewarm_provider_origin(base_url, crate::omni::OMNI_DEFAULT_REQUEST_TIMEOUT_SECS).await;
}

async fn prewarm_provider_origin(base_url: &str, timeout_secs: u64) {
    let base_url = base_url.trim();
    let Ok(url) = reqwest::Url::parse(base_url) else {
        return;
    };
    if !matches!(url.scheme(), "http" | "https") || is_loopback_url(base_url) {
        return;
    }
    let client = provider_http(base_url, timeout_secs);
    let origin = url.origin().ascii_serialization();
    let _ = tokio::time::timeout(Duration::from_secs(3), client.head(origin).send()).await;
}

/// Render a user-configured URL for logs without credentials or secret-bearing components.
pub fn sanitized_url_for_logs(raw_url: &str) -> String {
    let Ok(mut url) = reqwest::Url::parse(raw_url.trim()) else {
        return "<invalid-url>".to_string();
    };
    if !matches!(url.scheme(), "http" | "https")
        || url.set_username("").is_err()
        || url.set_password(None).is_err()
    {
        return "<invalid-url>".to_string();
    }
    url.set_query(None);
    url.set_fragment(None);
    url.to_string()
}

/// Stable diagnostic category for a reqwest failure. Unlike `Display`, this never embeds its URL.
pub fn request_error_kind(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "timeout"
    } else if error.is_connect() {
        "connection"
    } else if error.is_body() || error.is_decode() {
        "response-body"
    } else {
        "request"
    }
}

const MAX_ATTEMPTS: u32 = 10;

/// Retries connection-layer (is_connect) failures with exponential backoff.
pub async fn send_with_retry<F>(make: F) -> reqwest::Result<reqwest::Response>
where
    F: Fn() -> reqwest::RequestBuilder,
{
    let mut attempt: u32 = 0;
    loop {
        attempt += 1;
        match make().send().await {
            Ok(resp) => return Ok(resp),
            Err(err) => {
                let retryable = err.is_connect();
                if !retryable || attempt >= MAX_ATTEMPTS {
                    return Err(err);
                }
                let backoff = (150u64 * 2u64.pow((attempt - 1).min(3))).min(900);
                let failure = request_error_kind(&err);
                log::warn!(
                    "[net] transient {failure} failure (attempt {attempt}/{MAX_ATTEMPTS}), retry in {backoff}ms"
                );
                tokio::time::sleep(Duration::from_millis(backoff)).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{credential_http, sanitized_url_for_logs};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn linux_latency_uses_second_head_on_same_connection() {
        for (status, ready) in [("200 OK", true), ("503 Unavailable", false)] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/packs", listener.local_addr().unwrap());
            let server = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                for code in ["200 OK", status] {
                    let mut request = Vec::new();
                    while !request.ends_with(b"\r\n\r\n") {
                        request.push(socket.read_u8().await.unwrap());
                    }
                    assert!(request.starts_with(b"HEAD /packs "));
                    let reply = format!("HTTP/1.1 {code}\r\nContent-Length: 0\r\n\r\n");
                    socket.write_all(reply.as_bytes()).await.unwrap();
                }
            });
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            assert_eq!(super::warm_latency(client, &url).await.is_some(), ready);
            server.await.unwrap();
        }
    }

    #[test]
    fn proxy_bypass_decision_is_pure() {
        use super::should_bypass_proxy;
        for url in [
            "http://localhost:9000/v1",
            "http://127.0.0.1:8080",
            "http://[::1]:8080",
        ] {
            assert!(
                should_bypass_proxy(url, true),
                "{url} should bypass when system proxy is on"
            );
            assert!(
                should_bypass_proxy(url, false),
                "{url} should bypass when system proxy is off"
            );
        }
        assert!(!should_bypass_proxy("https://api.example.com/v1", true));
        assert!(should_bypass_proxy("https://api.example.com/v1", false));
        assert!(!should_bypass_proxy("not a url", true));
        assert!(should_bypass_proxy("not a url", false));
    }

    #[test]
    fn system_proxy_toggle_updates_flag_and_rebuilds_shared_client() {
        use super::{http, model_http, set_use_system_proxy, use_system_proxy, CACHE};
        set_use_system_proxy(true);
        CACHE.lock().clear();
        let _ = http();
        let _ = model_http();
        assert!(!CACHE.lock().is_empty());
        set_use_system_proxy(false);
        assert!(!use_system_proxy());
        let _ = http();
        let _ = model_http();
        assert!(CACHE.lock().contains_key(&(0, true)));
        assert!(CACHE.lock().contains_key(&(3, true)));
        set_use_system_proxy(true);
        assert!(use_system_proxy());
    }

    #[tokio::test]
    async fn credential_client_never_follows_redirects_or_forwards_bearer() {
        let redirect_target = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_url = format!("http://{}", redirect_target.local_addr().unwrap());
        let source = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let source_url = format!("http://{}", source.local_addr().unwrap());
        let source_task = tokio::spawn(async move {
            let (mut stream, _) = source.accept().await.unwrap();
            let mut request = [0u8; 2048];
            let read = stream.read(&mut request).await.unwrap();
            assert!(String::from_utf8_lossy(&request[..read])
                .to_ascii_lowercase()
                .contains("authorization: bearer gho_redirect_test"));
            let response = format!(
                "HTTP/1.1 302 Found\r\nLocation: {target_url}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        });

        let response = credential_http()
            .get(source_url)
            .bearer_auth("gho_redirect_test")
            .send()
            .await
            .unwrap();

        assert_eq!(response.status(), reqwest::StatusCode::FOUND);
        assert!(
            tokio::time::timeout(Duration::from_millis(150), redirect_target.accept())
                .await
                .is_err()
        );
        source_task.await.unwrap();
    }

    #[test]
    fn log_url_removes_userinfo_query_and_fragment() {
        let rendered = sanitized_url_for_logs(
            "https://alice:password@example.com:8443/v1/models?token=secret#private",
        );
        assert_eq!(rendered, "https://example.com:8443/v1/models");
        for secret in ["alice", "password", "token", "secret", "private"] {
            assert!(!rendered.contains(secret), "log URL leaked {secret}");
        }
    }

    #[test]
    fn log_url_never_echoes_malformed_input() {
        assert_eq!(
            sanitized_url_for_logs("not a URL?token=secret#private"),
            "<invalid-url>"
        );
    }
}

//! A shared proxy decision for local and remote service origins.
use std::net::IpAddr;

pub fn should_bypass_proxy(base_url: &str, use_system_proxy: bool) -> bool {
    !use_system_proxy || is_loopback_url(base_url)
}

pub fn is_loopback_url(base_url: &str) -> bool {
    let Ok(url) = url::Url::parse(base_url.trim()) else {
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

#[cfg(test)]
mod tests {
    #[test]
    fn proxy_selection_uses_the_parsed_host_and_the_user_preference() {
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
        for url in [
            "https://api.example.com/v1",
            "http://localhost.example.com",
            "https://localhost@api.example.com",
            "https://api.example.com/?next=127.0.0.1",
        ] {
            assert!(!should_bypass_proxy(url, true), "{url}");
        }
        assert!(should_bypass_proxy("https://api.example.com/v1", false));
        assert!(!should_bypass_proxy("not a url", true));
        assert!(should_bypass_proxy("not a url", false));
    }
}

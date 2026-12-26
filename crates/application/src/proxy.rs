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

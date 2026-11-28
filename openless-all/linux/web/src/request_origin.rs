//! The command bridge contains credentials and mutating operations. A website
//! must not use loopback CORS as an unauthenticated privileged API.
pub(crate) fn allowed(origin: Option<&str>, fetch_site: Option<&str>, local: std::net::SocketAddr) -> bool {
    match origin {
        Some(origin) => origin == format!("http://{local}"),
        // CLI/native clients have no browser Origin. Cross-site browser requests
        // are still rejected when Fetch Metadata identifies their provenance.
        None => !matches!(fetch_site, Some("cross-site" | "same-site")),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_this_backend_origin_or_non_browser_clients_can_invoke() {
        let local = "127.0.0.1:34821".parse().unwrap();
        assert!(allowed(Some("http://127.0.0.1:34821"), Some("same-origin"), local));
        assert!(allowed(None, None, local));
        for origin in ["null", "https://evil.example", "http://127.0.0.1:1234", "http://127.0.0.1:34821.evil.example"] {
            assert!(!allowed(Some(origin), None, local));
        }
        assert!(!allowed(None, Some("cross-site"), local));
        assert!(!allowed(None, Some("same-site"), local));
    }
}

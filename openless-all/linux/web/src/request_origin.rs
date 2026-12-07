//! The loopback bridge is privileged: origin checks prevent browser attacks,
//! while a per-launch bearer secret also excludes other local users/processes.
#[derive(Clone)]
pub(crate) struct SessionToken(String);

impl SessionToken {
    pub(crate) fn generate() -> Self {
        // UUID v4 uses OS cryptographic randomness (122 random bits each).
        Self(format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple()))
    }

    pub(crate) fn as_str(&self) -> &str { &self.0 }

    pub(crate) fn authenticated(&self, header: Option<&str>, target: &str) -> bool {
        // EventSource cannot set headers. Limit the query alternative to SSE.
        let query_token = target.split_once('?').and_then(|(path, query)| {
            (path == "/api/events").then(|| query.split('&').find_map(|field| field.strip_prefix("token="))).flatten()
        });
        let Some(candidate) = header.or(query_token) else { return false; };
        candidate.len() == self.0.len() && candidate.bytes().zip(self.0.bytes()).fold(0, |diff, (a, b)| diff | (a ^ b)) == 0
    }
}

pub(crate) fn allowed(origin: Option<&str>, referer: Option<&str>, fetch_site: Option<&str>, local: std::net::SocketAddr) -> bool {
    let expected = format!("http://{local}");
    if matches!(fetch_site, Some("cross-site" | "same-site")) { return false; }
    if origin.is_some_and(|origin| origin != expected) { return false; }
    if referer.is_some_and(|referer| !referer.starts_with(&format!("{expected}/"))) { return false; }
    // Native Qt SSE has neither header. It still needs the bearer secret.
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_is_required_independently_of_origin() {
        let token = SessionToken::generate();
        assert_ne!(token.as_str(), SessionToken::generate().as_str());
        for target in ["/api/invoke", "/api/events", "/api/ping"] {
            assert!(!token.authenticated(None, target));
            assert!(!token.authenticated(Some("wrong"), target));
            assert!(token.authenticated(Some(token.as_str()), target));
        }
        assert!(token.authenticated(None, &format!("/api/events?token={}", token.as_str())));
        assert!(!token.authenticated(None, &format!("/api/invoke?token={}", token.as_str())));
    }

    #[test]
    fn rejects_foreign_origins_and_referrers_even_with_a_token() {
        let local = "127.0.0.1:34821".parse().unwrap();
        assert!(allowed(Some("http://127.0.0.1:34821"), None, Some("same-origin"), local));
        assert!(allowed(None, Some("http://127.0.0.1:34821/index.html"), None, local));
        assert!(allowed(None, None, None, local));
        for origin in ["null", "https://evil.example", "http://127.0.0.1:1234", "http://127.0.0.1:34821.evil.example"] {
            assert!(!allowed(Some(origin), None, None, local));
            assert!(!allowed(None, Some(origin), None, local));
        }
        assert!(!allowed(None, None, Some("cross-site"), local));
        assert!(!allowed(None, None, Some("same-site"), local));
    }
}

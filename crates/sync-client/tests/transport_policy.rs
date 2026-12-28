//! Integration tests compile the dependency without cfg(test), including in the default build.
use openless_sync_client::{auth::AuthSession, HttpWebDavDirectory};

#[test]
fn plaintext_loopback_is_feature_gated() {
    for host in [
        "127.0.0.1",
        "[::1]",
        "localhost",
        "127.1",
        "elsewhere.invalid",
    ] {
        let base = format!("http://{host}:8012");
        let enabled = cfg!(feature = "test-loopback") && matches!(host, "127.0.0.1" | "[::1]");
        assert_eq!(
            HttpWebDavDirectory::basic(&base, "v", "user", "password").is_ok(),
            enabled
        );
        assert_eq!(
            HttpWebDavDirectory::custom_bearer(&base, "v", "fixture").is_ok(),
            enabled
        );
        let grant = serde_json::json!({"session_id":"session","tenantId":"tenant","expiresAt":4102444800i64,"davRootUrl":format!("{base}/dav/tenant/"),"accessToken":"fixture"});
        let session = AuthSession::from_broker_response(grant.to_string().as_bytes());
        assert_eq!(session.and_then(|s| s.directory("v")).is_ok(), enabled);
    }
}

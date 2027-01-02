use super::*;
use openless_adapter_credentials::Vault;
use reqwest::Request;
use serde_json::json;
use std::{
    collections::HashMap,
    sync::atomic::{AtomicUsize, Ordering},
};

#[derive(Default)]
struct Items(std::sync::Mutex<HashMap<String, Box<[u8]>>>);
impl SecureItems for Items {
    fn read(&self, key: ItemKey) -> VaultResult<'_, ProtectedValue> {
        Box::pin(async move {
            self.0
                .lock()
                .unwrap()
                .get(&key.account)
                .cloned()
                .map(ProtectedValue)
                .ok_or(CredentialError::Missing)
        })
    }
    fn write(&self, key: ItemKey, bytes: ProtectedValue) -> VaultResult<'_, ()> {
        Box::pin(async move {
            self.0.lock().unwrap().insert(key.account, bytes.0);
            Ok(())
        })
    }
    fn remove(&self, key: ItemKey) -> VaultResult<'_, ()> {
        Box::pin(async move {
            self.0.lock().unwrap().remove(&key.account);
            Ok(())
        })
    }
}
#[derive(Default)]
struct OfficialFixture {
    requests: AtomicUsize,
    grants: AtomicUsize,
    logout: AtomicUsize,
    block: tokio::sync::Notify,
    entered: tokio::sync::Notify,
}
impl github::Provider for OfficialFixture {
    fn app_id(&self) -> BoxFuture<'_, Result<String, SyncError>> {
        Box::pin(async { Ok("test-client".to_owned()) })
    }
    fn request(&self, request: Request) -> BoxFuture<'_, Result<Zeroizing<Vec<u8>>, SyncError>> {
        Box::pin(async move {
            self.requests.fetch_add(1, Ordering::SeqCst);
            let body = request
                .body()
                .and_then(|b| b.as_bytes())
                .unwrap_or_default();
            let response = match request.url().as_str() {
                "https://github.com/login/device/code" => {
                    assert_eq!(body, b"client_id=test-client&scope=read%3Auser");
                    assert!(!request.headers().contains_key("authorization"));
                    json!({"verification_uri":"https://github.com/login/device","user_code":"USER-ONLY","device_code":"server-code","interval":1,"expires_in":900})
                }
                "https://github.com/login/oauth/access_token" => {
                    assert_eq!(body,b"client_id=test-client&device_code=server-code&grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code");
                    assert!(!request.headers().contains_key("authorization"));
                    json!({"access_token":"synthetic-auth"})
                }
                "https://api.github.com/user" => {
                    assert_eq!(request.headers()["authorization"], "Bearer synthetic-auth");
                    json!({"login":"Ada"})
                }
                _ => panic!("Unexpected provider request"),
            };
            Ok(Zeroizing::new(response.to_string().into_bytes()))
        })
    }
    fn exchange(&self, token: Zeroizing<String>) -> BoxFuture<'_, Result<AuthSession, SyncError>> {
        Box::pin(async move {
            assert!(token.as_str() == "synthetic-auth");
            if self.grants.fetch_add(1, Ordering::SeqCst) == 0 {
                self.entered.notify_one();
                self.block.notified().await;
            }
            let body = json!({
                "sessionId":"session-42","accessToken":"test-broker-grant","tenantId":"tenant",
                "davRootUrl":"https://apic.openless.top/dav/tenant/",
                "expiresAt":details::now().unwrap().0/1000+900
            });
            AuthSession::from_broker_response(body.to_string().as_bytes()).map_err(error)
        })
    }
    fn logout(&self, s: AuthSession) -> BoxFuture<'_, Result<(), SyncError>> {
        assert_eq!(s.session_id(), "session-42");
        self.logout.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn cancelling_a_delayed_or_staged_sync_grant_never_replaces_another_identity() {
    use SyncSignIn::*;
    let items = Arc::new(Items::default());
    let vault = Arc::new(Vault::new("synthetic.sync", items.clone()));
    let unrelated = vault
        .store(
            SecretPurpose::Marketplace,
            ProtectedInput(b"independent-market".as_slice().into()),
        )
        .await
        .unwrap();
    let account = vault.reference(SecretPurpose::SyncAccount);
    let service = Arc::new(OfficialFixture::default());
    let create = || Login::with_provider(vault.clone(), account.clone(), service.clone()).unwrap();
    let login = create();
    let start = || async {
        let SyncSignInStatus::Verification(code) = login.act(Begin).await.unwrap() else {
            panic!("missing user code")
        };
        assert_eq!(code.user_code, "USER-ONLY");
        let before = service.requests.load(Ordering::SeqCst);
        assert!(matches!(
            login.act(Poll(code.flow)).await,
            Ok(SyncSignInStatus::Pending { .. })
        ));
        assert_eq!(service.requests.load(Ordering::SeqCst), before);
        tokio::time::sleep(code.poll_after).await;
        code.flow
    };
    let first = start().await;
    let (out, ()) = tokio::join!(login.act(Poll(first)), async {
        service.entered.notified().await;
        assert!(matches!(
            login.act(Cancel(first)).await,
            Ok(SyncSignInStatus::Cancelled)
        ));
        service.block.notify_one();
    });
    assert_eq!(out.err(), Some(SyncError::Cancelled));
    assert_eq!(login.confirm(first, None).await, Err(SyncError::Cancelled));
    assert!(login.account().await.unwrap().is_none());
    let second = start().await;
    assert!(
        matches!(login.act(Poll(second)).await,Ok(SyncSignInStatus::Authorized(user))if user.username=="Ada")
    );
    assert!(login.account().await.unwrap().is_none());
    login.act(Cancel(second)).await.unwrap();
    assert!(create().session().await.is_err());
    let third = start().await;
    assert!(matches!(
        login.act(Poll(third)).await,
        Ok(SyncSignInStatus::Authorized(_))
    ));
    assert!(login.act(Cancel(second)).await.is_err());
    assert_eq!(
        login
            .confirm(third, Some("official/another-tenant".into()))
            .await,
        Err(SyncError::Authentication)
    );
    assert!(login.account().await.unwrap().is_none());
    login
        .confirm(third, Some("official/tenant".into()))
        .await
        .unwrap();
    assert!(login.confirm(third, None).await.is_err());
    let reopened = create();
    assert_eq!(reopened.account().await.unwrap().unwrap().username, "Ada");
    assert_eq!(reopened.session().await.unwrap().tenant_id(), "tenant");
    let raw = vault.resolve(account.clone()).await.unwrap();
    assert!(!raw.0.windows(14).any(|b| b == b"synthetic-auth"));
    assert!(AuthSession::from_broker_response(&raw.0).is_ok());
    assert!(matches!(
        reopened.act(SignOut).await,
        Ok(SyncSignInStatus::SignedOut)
    ));
    assert!(vault.resolve(account).await.is_err());
    assert_eq!(
        &*vault.resolve(unrelated.clone()).await.unwrap().0,
        b"independent-market"
    );
    assert_eq!(service.logout.load(Ordering::SeqCst), 3);
    assert!(WebDav::new(vault, unrelated).is_err());
}

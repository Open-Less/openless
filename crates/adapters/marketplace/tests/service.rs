use http_body_util::BodyExt;
use openless_adapter_marketplace::{Client, Http, Response};
use openless_credentials_contract::*;
use openless_knowledge_contract::{StyleDocument, StyleExchange, StyleExchangeError};
use openless_marketplace_contract::*;
use openless_values::*;
use reqwest::{Request, header};
use serde_json::json;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

const ID: &str = "a66e36cb-150a-4ebf-84a7-c355a4c88432";
const URL: &str = "https://apic.openless.top";
fn listing() -> ListingId {
    ListingId(ID.into())
}
fn reference() -> CredentialRef {
    CredentialRef("account".into())
}
fn style() -> StyleDocument {
    StyleDocument {
        name: "Prose".into(),
        description: "Plain text".into(),
        instruction: "Use plain text".into(),
        examples: vec![],
        output_language: None,
    }
}
fn detail() -> serde_json::Value {
    json!({"id":ID,"slug":"prose","name":"Prose","description":"Plain text","authorLogin":"Alice","version":"1","baseMode":"clean","tags":["text"],"likeCount":12,"downloadCount":41,"publishedAt":"2025-01-01T00:00:00Z","updatedAt":"2025-01-02T00:00:00Z","prompt":"Use plain text","state":"published"})
}
#[derive(Default)]
struct Vault(Mutex<Option<Vec<u8>>>);
impl CredentialVault for Vault {
    fn store(&self, purpose: SecretPurpose, v: ProtectedInput) -> VaultResult<'_, CredentialRef> {
        Box::pin(async move {
            assert_eq!(purpose, SecretPurpose::Marketplace);
            *self.0.lock().unwrap() = Some(v.0.into());
            Ok(reference())
        })
    }
    fn resolve(&self, key: CredentialRef) -> VaultResult<'_, ProtectedValue> {
        Box::pin(async move {
            assert_eq!(key, reference());
            self.0
                .lock()
                .unwrap()
                .clone()
                .map(|v| ProtectedValue(v.into()))
                .ok_or(CredentialError::Missing)
        })
    }
    fn remove(&self, key: CredentialRef) -> VaultResult<'_, ()> {
        Box::pin(async move {
            assert_eq!(key, reference());
            self.0.lock().unwrap().take();
            Ok(())
        })
    }
}
struct Exchange;
impl StyleExchange for Exchange {
    fn encode(&self, doc: &StyleDocument) -> Result<Vec<u8>, StyleExchangeError> {
        assert_eq!(doc, &style());
        Ok(b"fixture zip".to_vec())
    }
    fn decode(&self, bytes: &[u8]) -> Result<StyleDocument, StyleExchangeError> {
        if bytes == b"fixture zip" {
            Ok(style())
        } else {
            Err(StyleExchangeError::InvalidDocument)
        }
    }
}
#[derive(Default)]
struct Service {
    queue: Mutex<VecDeque<Response>>,
    requests: Mutex<Vec<Request>>,
}
impl Http for Service {
    fn send(&self, req: Request, _: usize) -> BoxFuture<'_, Result<Response, MarketplaceError>> {
        Box::pin(async move {
            self.requests.lock().unwrap().push(req);
            Ok(self
                .queue
                .lock()
                .unwrap()
                .pop_front()
                .expect("unexpected HTTP exchange"))
        })
    }
}
impl Service {
    fn reply(&self, status: u16, body: impl Into<Vec<u8>>) {
        self.queue.lock().unwrap().push_back(Response {
            status,
            retry_after: None,
            bytes: body.into(),
        })
    }
    fn json(&self, value: serde_json::Value) {
        self.reply(200, value.to_string())
    }
    fn take(&self) -> Vec<Request> {
        std::mem::take(&mut *self.requests.lock().unwrap())
    }
}
fn query(scope: ListingScope) -> MarketplaceQuery {
    MarketplaceQuery {
        scope,
        search: Some("Prose".into()),
        sort: ListingSort::Popular,
        page: PageRequest {
            after: None,
            limit: 50.try_into().unwrap(),
        },
    }
}
#[tokio::test]
async fn github_device_login_checks_poll_cadence_identity_cancellation_and_logout() {
    let http = Arc::new(Service::default());
    let vault = Arc::new(Vault::default());
    let client = Client::new(
        http.clone(),
        vault.clone(),
        reference(),
        Arc::new(Exchange),
        |doc, _| Exchange.encode(doc),
    )
    .unwrap();
    let code = json!({"verification_uri":"https://github.com/login/device","device_code":"server-secret","user_code":"UI-123","interval":1,"expires_in":900});
    http.json(code.clone());
    let first = client.begin_sign_in().await.unwrap();
    client.cancel_sign_in(first.flow).await.unwrap();
    assert_eq!(
        client.poll_sign_in(first.flow).await,
        Err(MarketplaceAuthError::InvalidFlow)
    );
    http.json(code);
    let flow = client.begin_sign_in().await.unwrap();
    assert_eq!(flow.user_code, "UI-123");
    assert!(matches!(
        client.poll_sign_in(flow.flow).await.unwrap(),
        DeviceAuthorizationStatus::Pending { .. }
    ));
    let start = http.take();
    assert_eq!(start.len(), 2);
    assert_eq!(
        start[1].url().as_str(),
        "https://github.com/login/device/code"
    );
    let body = start[1].body().unwrap().as_bytes().unwrap();
    assert_eq!(body, b"client_id=Ov23liyv3nEucG7oMHNE&scope=read%3Auser");
    http.json(json!({"access_token":"granted"}));
    http.json(json!({"id":12,"login":"Alice"}));
    tokio::time::sleep(flow.poll_after).await;
    let DeviceAuthorizationStatus::Authorized(session) =
        client.poll_sign_in(flow.flow).await.unwrap()
    else {
        panic!("authorization failed")
    };
    assert_eq!(session.account.username, "Alice");
    assert_eq!(session.credential, reference());
    assert_eq!(
        vault.0.lock().unwrap().as_deref(),
        Some(b"granted".as_slice())
    );
    let req = http.take();
    assert_eq!(req.len(), 2);
    assert_eq!(
        req[0].url().as_str(),
        "https://github.com/login/oauth/access_token"
    );
    assert!(
        std::str::from_utf8(req[0].body().unwrap().as_bytes().unwrap())
            .unwrap()
            .contains("device_code=server-secret")
    );
    assert_eq!(req[1].url().as_str(), "https://api.github.com/user");
    assert_eq!(req[1].headers()[header::AUTHORIZATION], "Bearer granted");
    assert_eq!(client.session().await.unwrap(), Some(session.clone()));
    let reopened = Client::new(
        http.clone(),
        vault.clone(),
        reference(),
        Arc::new(Exchange),
        |doc, _| Exchange.encode(doc),
    )
    .unwrap();
    http.json(json!({"id":12,"login":"Alice"}));
    assert_eq!(reopened.session().await.unwrap(), Some(session));
    client.sign_out().await.unwrap();
    assert!(vault.0.lock().unwrap().is_none());
    assert_eq!(client.session().await.unwrap(), None);
}
#[tokio::test]
async fn browse_detail_like_once_install_upload_and_manage() {
    let http = Arc::new(Service::default());
    let vault = Arc::new(Vault(Mutex::new(Some(b"granted".to_vec()))));
    let client = Client::new(
        http.clone(),
        vault,
        reference(),
        Arc::new(Exchange),
        |doc, tags| {
            assert_eq!(tags, &["text"]);
            Exchange.encode(doc)
        },
    )
    .unwrap();
    http.json(json!([detail()]));
    let page = client.browse(query(ListingScope::All), None).await.unwrap();
    assert_eq!(page.items[0].updated_at, WallTimestamp(1735776000000));
    assert_eq!(page.items[0].author.username, "Alice");
    let req = http.take();
    assert_eq!(
        req[0].url().as_str(),
        format!("{URL}/packs?q=Prose&sort=popular&limit=50")
    );
    assert!(req[0].headers().get(header::AUTHORIZATION).is_none());
    http.json(detail());
    assert_eq!(client.detail(listing()).await.unwrap().1, "Use plain text");
    http.json(detail());
    http.json(json!([]));
    http.json(json!({"alreadyLiked":true,"likeCount":13}));
    let liked = client
        .set_liked(listing(), true, reference())
        .await
        .unwrap();
    assert!(liked.liked_by_viewer);
    assert_eq!(liked.like_count, 13);
    http.json(detail());
    http.json(json!([ID]));
    assert!(
        client
            .set_liked(listing(), true, reference())
            .await
            .unwrap()
            .liked_by_viewer
    );
    let req = http.take();
    let toggles = req
        .iter()
        .filter(|r| r.method() == "POST")
        .collect::<Vec<_>>();
    assert_eq!(toggles.len(), 1);
    assert_eq!(toggles[0].url().path(), format!("/packs/{ID}/like"));
    assert_eq!(
        toggles[0].headers()[header::AUTHORIZATION],
        "Bearer granted"
    );
    http.reply(200, "fixture zip");
    assert_eq!(
        client.download(listing(), Some(reference())).await.unwrap(),
        style()
    );
    let req = http.take();
    assert_eq!(req[0].url().path(), format!("/packs/{ID}/download"));
    assert!(req[0].headers().get(header::AUTHORIZATION).is_none());
    http.json(json!({"id":ID,"state":"pending","message":"queued"}));
    http.json(json!([detail()]));
    let request = PublishStyle {
        listing: Some(listing()),
        document: style(),
        metadata: ListingMetadata {
            summary: "Plain text".into(),
            tags: vec!["text".into()],
        },
    };
    assert_eq!(
        client.publish(request, reference()).await.unwrap().id,
        listing()
    );
    let mut req = http.take();
    assert_eq!(req[0].url().as_str(), format!("{URL}/packs"));
    assert_eq!(req[0].method(), "POST");
    assert!(
        req[0].headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("multipart/form-data; boundary=")
    );
    assert_eq!(req[1].url().path(), "/me/packs");
    let body = req[0]
        .body_mut()
        .take()
        .unwrap()
        .collect()
        .await
        .unwrap()
        .to_bytes();
    let body = std::str::from_utf8(&body).unwrap();
    assert!(body.contains("name=\"file\"; filename=\"style.zip\""));
    assert!(
        body.to_ascii_lowercase()
            .contains("content-type: application/zip\r\n\r\nfixture zip")
    );
    assert!(body.contains(&format!("name=\"origin_pack_id\"\r\n\r\n{ID}")));
    http.json(json!([detail()]));
    http.json(json!([ID]));
    let mine = client
        .browse(query(ListingScope::PublishedByAccount), Some(reference()))
        .await
        .unwrap();
    assert!(mine.items[0].liked_by_viewer);
    http.reply(204, "");
    client.delete(listing(), reference()).await.unwrap();
    let req = http.take();
    let last = req.last().unwrap();
    assert_eq!(last.method(), "DELETE");
    assert_eq!(last.url().path(), format!("/packs/{ID}"));
}
#[tokio::test]
async fn malformed_responses_untrusted_references_and_redirects_fail_closed() {
    let http = Arc::new(Service::default());
    let client = Client::new(
        http.clone(),
        Arc::new(Vault::default()),
        reference(),
        Arc::new(Exchange),
        |doc, _| Exchange.encode(doc),
    )
    .unwrap();
    assert_eq!(
        client.delete(ListingId("../me".into()), reference()).await,
        Err(MarketplaceError::InvalidQuery)
    );
    assert_eq!(
        client
            .delete(listing(), CredentialRef("provider".into()))
            .await,
        Err(MarketplaceError::AuthenticationRequired)
    );
    assert!(http.take().is_empty());
    http.reply(302, "");
    assert_eq!(
        client.download(listing(), None).await,
        Err(MarketplaceError::InvalidResponse)
    );
    http.reply(200, "corrupt");
    assert_eq!(
        client.download(listing(), None).await,
        Err(MarketplaceError::InvalidStyle)
    );
    http.json(json!({"verification_uri":"https://example.com","user_code":"display","device_code":"private","interval":5,"expires_in":30}));
    assert_eq!(
        client.begin_sign_in().await,
        Err(MarketplaceAuthError::InvalidResponse)
    );
}

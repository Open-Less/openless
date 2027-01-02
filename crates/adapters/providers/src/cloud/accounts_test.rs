use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use openless_credentials_contract::*;
use openless_values::ChannelId;
use rsa::{PrivateKey, pkcs1::EncodeRsaPrivateKey, traits::PublicKeyParts};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, future::poll_fn, sync::Mutex};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use url::Url;

#[derive(Default)]
struct Keychain(Mutex<HashMap<String, Box<[u8]>>>);

impl SecureItems for Keychain {
    fn write(&self, key: ItemKey, value: ProtectedValue) -> VaultResult<'_, ()> {
        Box::pin(async move {
            self.0.lock().unwrap().insert(key.account, value.0);
            Ok(())
        })
    }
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
    fn remove(&self, key: ItemKey) -> VaultResult<'_, ()> {
        Box::pin(async move {
            self.0.lock().unwrap().remove(&key.account);
            Ok(())
        })
    }
}

impl CredentialVault for Keychain {
    fn store(&self, _: SecretPurpose, _: ProtectedInput) -> VaultResult<'_, CredentialRef> {
        panic!("OAuth grants cannot be exported as provider API keys")
    }
    fn resolve(&self, _: CredentialRef) -> VaultResult<'_, ProtectedValue> {
        panic!("wrong credential kind")
    }
    fn remove(&self, _: CredentialRef) -> VaultResult<'_, ()> {
        unreachable!()
    }
}

async fn callback(link: &Url, state: &str) -> Response {
    let fields: HashMap<_, _> = link.query_pairs().collect();
    let mut callback = Url::parse(&fields["redirect_uri"]).unwrap();
    assert_eq!(callback.host_str(), Some("127.0.0.1"));
    callback.query_pairs_mut().extend_pairs([
        ("state", state),
        ("client_id", "oaiapp_synthetic"),
        ("code", "approved"),
    ]);
    Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .get(callback)
        .send()
        .await
        .unwrap()
}

enum Listing {
    Success,
    StageOnly,
    Failure,
    Pending(tokio::sync::oneshot::Sender<()>),
}
async fn mock_issuer(server: TcpListener, link: Url, mut listing: Listing) -> TcpListener {
    let stage = matches!(listing, Listing::StageOnly);
    let key = PrivateKey::new(&mut rand::rng(), 2048).unwrap();
    let der = key.to_pkcs1_der().unwrap();
    let signing = EncodingKey::from_rsa_der(der.as_bytes());
    let jwks = json!({"keys":[{"kid":"synthetic","kty":"RSA","alg":"RS256","use":"sig","n":URL_SAFE_NO_PAD.encode(key.n_bytes()),"e":URL_SAFE_NO_PAD.encode(key.e_bytes())}]});
    let issuer = format!("http://{}", server.local_addr().unwrap());
    let fields: HashMap<_, _> = link.query_pairs().collect();
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some("synthetic".into());
    let id_token=jsonwebtoken::encode(&header,&json!({"iss":issuer,"sub":"user","email":"user@example.invalid","exp":jsonwebtoken::get_current_timestamp()+1800,"aud":"oaiapp_synthetic","nonce":fields["nonce"]}),&signing).unwrap();
    let refresh = format!("rotated-{}", fields["state"]);
    let mut calls = 0;
    loop {
        let (mut stream, _) = server.accept().await.unwrap();
        let mut request = Vec::new();
        let end = loop {
            let mut bytes = [0; 8192];
            let n = stream.read(&mut bytes).await.unwrap();
            assert_ne!(n, 0);
            request.extend_from_slice(&bytes[..n]);
            if let Some(i) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                let h = String::from_utf8_lossy(&request[..i]);
                let length = h
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length: "))
                    .unwrap_or("0")
                    .parse::<usize>()
                    .unwrap();
                if request.len() >= i + 4 + length {
                    break i;
                }
            }
        };
        let headers = std::str::from_utf8(&request[..end]).unwrap();
        let params: HashMap<_, _> = url::form_urlencoded::parse(&request[end + 4..]).collect();
        let path = headers.split_ascii_whitespace().nth(1).unwrap();
        let payload = match path {
            "/.well-known/openid-configuration" => {
                json!({"issuer":issuer,"jwks_uri":format!("{issuer}/keys"),"revocation_endpoint":format!("{issuer}/revoke")})
            }
            "/keys" => jwks.clone(),
            "/api/accounts/oauth/token" => {
                assert_eq!(params["client_id"], "oaiapp_synthetic");
                assert_eq!(params["resource"], "https://api.openai.com/v1");
                if params["grant_type"] == "authorization_code" {
                    assert_eq!(
                        URL_SAFE_NO_PAD.encode(Sha256::digest(params["code_verifier"].as_bytes())),
                        fields["code_challenge"]
                    );
                    assert_eq!(params["redirect_uri"], fields["redirect_uri"]);
                    assert_eq!(params["code"], "approved");
                    json!({"access_token":"short","refresh_token":"initial","id_token":id_token,"token_type":"Bearer","scope":"openid profile email resource.invoke chatgpt.tokens.use.direct offline_access","expires_in":10})
                } else {
                    calls += 1;
                    assert_eq!(params["grant_type"], "refresh_token");
                    assert_eq!(params["refresh_token"], "initial");
                    json!({"access_token":"fresh","refresh_token":refresh,"token_type":"Bearer","expires_in":3600})
                }
            }
            "/v1/models" => {
                match std::mem::replace(&mut listing, Listing::Success) {
                    Listing::Success | Listing::StageOnly => (),
                    Listing::Failure => {
                        stream.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
                        continue;
                    }
                    Listing::Pending(tx) => {
                        tx.send(()).unwrap();
                        let mut wait = [0; 1];
                        let _ = stream.read(&mut wait).await;
                        continue;
                    }
                }
                assert!(
                    headers.contains("authorization: Bearer fresh")
                        || headers.contains("authorization: Bearer short")
                );
                json!({"models":[{"visibility":"list","slug":"allowed","display_name":"Available"},{"visibility":"hide","slug":"hidden"}]})
            }
            "/v1/responses" => {
                assert!(headers.contains("authorization: Bearer fresh"));
                let body: Value = serde_json::from_slice(&request[end + 4..]).unwrap();
                assert_eq!(body["store"], false);
                assert_eq!(body["stream"], true);
                json!({"type":"response.completed","response":{"status":"completed","output":[{"content":[{"type":"output_text","text":"ready"}]}]}})
            }
            "/revoke" => {
                assert_eq!(params["token"], refresh);
                assert_eq!(calls, 1);
                json!({})
            }
            _ => panic!("unexpected endpoint {path}"),
        };
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            payload.to_string().len(),
            payload
        );
        stream.write_all(response.as_bytes()).await.unwrap();
        if path == "/revoke" || stage && path == "/v1/models" {
            assert_eq!(calls, 1);
            return server;
        }
    }
}

#[tokio::test]
async fn account_requires_matching_callback_and_validated_grant_then_rotates_and_revokes() {
    let store = Arc::new(Keychain::default());
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", server.local_addr().unwrap());
    let mut cloud = Cloud::new(store.clone())
        .unwrap()
        .with_accounts("synthetic", store);
    cloud.test_issuer(origin);
    let id = ChannelId(12);
    let begin = async || {
        let AccountResult::Browser(url) = cloud.account(id, AccountAction::Begin).await.unwrap()
        else {
            panic!()
        };
        Url::parse(&url).unwrap()
    };
    let first = begin().await;
    let (response, result) = tokio::join!(
        callback(&first, "incorrect-state"),
        cloud.account(id, AccountAction::Finish)
    );
    assert!(response.status().is_client_error());
    assert!(matches!(result, Err(Authentication)));
    let link = begin().await;
    let first: HashMap<_, _> = first.query_pairs().collect();
    let fields: HashMap<_, _> = link.query_pairs().collect();
    assert_eq!(fields["client_id"], "dynamic_agent_client");
    assert_eq!(fields["ext_agent_host_id"], first["ext_agent_host_id"]);
    assert_ne!(fields["state"], first["state"]);
    let issuer = tokio::spawn(mock_issuer(server, link.clone(), Listing::Success));
    let (response, result) = tokio::join!(
        callback(&link, &fields["state"]),
        cloud.account(id, AccountAction::Finish)
    );
    assert!(response.status().is_success());
    let AccountResult::SignedIn {
        credential,
        email,
        models,
    } = result.unwrap()
    else {
        panic!()
    };
    assert_eq!(email, "user@example.invalid");
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].id.0, "allowed");
    assert_eq!(credential.account_channel(), Some(id));
    assert_ne!(credential, CredentialRef::provider_account(id));
    // Refresh sees only a saved account. Starting another login and cancelling
    // at the loopback prompt must leave the editor's selected grant usable.
    let second = begin().await;
    assert_ne!(link, second);
    let mut finish = cloud.account(id, AccountAction::Finish);
    assert!(futures_util::poll!(finish.as_mut()).is_pending());
    drop(finish);
    assert!(matches!(
        cloud
            .account(id, AccountAction::InspectSaved(credential.clone()))
            .await,
        Ok(AccountResult::SignedOut { .. })
    ));
    cloud.seal_account(credential.clone()).await.unwrap();
    for service in ["chatgpt_siwc", "codex_oauth"] {
        let request = ProviderRequest {
            connection: ProviderConnection {
                role: ProviderRole::LanguageModel,
                channel: CloudChannel {
                    advanced: Default::default(),
                    service: ServiceId(service.into()),
                    credential: Some(credential.clone()),
                    endpoint: None,
                    model: Some(models[0].id.clone()),
                },
            },
            work: ProviderWork::Generate {
                messages: vec![ProviderMessage {
                    role: MessageRole::User,
                    content: vec![ProviderContent::Text("hello".into())],
                }],
                output_language: None,
            },
        };
        let mut updates = cloud.start(request).await.unwrap();
        let first = poll_fn(|cx| updates.as_mut().poll_next(cx))
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(first,ProviderEvent::Text(t) if t.status==TextStatus::Final && t.text=="ready")
        );
    }
    assert!(matches!(
        cloud
            .account(id, AccountAction::SignOutSaved(credential.clone()))
            .await
            .unwrap(),
        AccountResult::SignedOut { revoked: true }
    ));
    issuer.await.unwrap();
    assert!(matches!(
        cloud
            .account(id, AccountAction::InspectSaved(credential.clone()))
            .await
            .unwrap(),
        AccountResult::SignedOut { .. }
    ));
    let AccountResult::Browser(link) = cloud
        .account(id, AccountAction::BeginSaved(credential))
        .await
        .unwrap()
    else {
        panic!()
    };
    let repeat = Url::parse(&link).unwrap();
    assert_eq!(
        repeat
            .query_pairs()
            .find(|(k, _)| k == "client_id")
            .unwrap()
            .1,
        "oaiapp_synthetic"
    );
}

#[tokio::test]
async fn incomplete_oauth_never_survives_a_failed_or_cancelled_model_listing() {
    for cancel in [false, true] {
        let store = Arc::new(Keychain::default());
        let id = ChannelId(72);
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", server.local_addr().unwrap());
        let restart = || {
            let mut cloud = Cloud::new(store.clone())
                .unwrap()
                .with_accounts("synthetic", store.clone());
            cloud.test_issuer(origin.clone());
            cloud
        };
        let cloud = restart();
        let AccountResult::Browser(url) = cloud.account(id, AccountAction::Begin).await.unwrap()
        else {
            panic!()
        };
        let link = Url::parse(&url).unwrap();
        let fields: HashMap<_, _> = link.query_pairs().collect();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let behavior = if cancel {
            Listing::Pending(tx)
        } else {
            Listing::Failure
        };
        let issuer = tokio::spawn(mock_issuer(server, link.clone(), behavior));
        {
            let finish = async {
                let (response, result) = tokio::join!(
                    callback(&link, &fields["state"]),
                    cloud.account(id, AccountAction::Finish)
                );
                assert!(response.status().is_success());
                result
            };
            if cancel {
                tokio::select! {
                    result=rx=>result.unwrap(),
                    _=finish=>panic!("blocked model listing finished"),
                    _=tokio::time::sleep(Duration::from_secs(20))=>panic!("model list deadline"),
                }
            } else {
                assert!(matches!(
                    finish.await,
                    Err(ProviderError::ServiceUnavailable)
                ));
            }
        }
        let reopened = restart();
        assert!(matches!(
            reopened.account(id, AccountAction::Inspect).await,
            Ok(AccountResult::SignedOut { .. })
        ));
        tokio::time::timeout(Duration::from_secs(5), issuer)
            .await
            .expect("abandoned grant revoked")
            .unwrap();
    }
}

#[tokio::test]
async fn late_finished_reauthorization_can_be_discarded_without_retiring_the_editor_grant() {
    let store = Arc::new(Keychain::default());
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", server.local_addr().unwrap());
    let mut cloud = Cloud::new(store.clone())
        .unwrap()
        .with_accounts("synthetic", store);
    cloud.test_issuer(origin);
    let id = ChannelId(81);
    let begin = async || {
        let AccountResult::Browser(url) = cloud.account(id, AccountAction::Begin).await.unwrap()
        else {
            panic!()
        };
        Url::parse(&url).unwrap()
    };
    let finish = async |link: &Url| {
        let fields: HashMap<_, _> = link.query_pairs().collect();
        let (response, result) = tokio::join!(
            callback(link, &fields["state"]),
            cloud.account(id, AccountAction::Finish)
        );
        assert!(response.status().is_success());
        let AccountResult::SignedIn { credential, .. } = result.unwrap() else {
            panic!()
        };
        credential
    };
    let first = begin().await;
    let (server, selected) = tokio::join!(
        mock_issuer(server, first.clone(), Listing::StageOnly),
        finish(&first)
    );
    let second = begin().await;
    let issuer = tokio::spawn(mock_issuer(server, second.clone(), Listing::Success));
    let late = finish(&second).await;
    assert_ne!(late, selected);
    // The editor cancelled while the second completion was in transit.
    assert!(matches!(
        cloud
            .account(id, AccountAction::Discard(late.clone()))
            .await,
        Ok(AccountResult::SignedOut { revoked: true })
    ));
    issuer.await.unwrap();
    assert!(matches!(
        cloud.seal_account(late).await,
        Err(Authentication)
    ));
    cloud.seal_account(selected).await.unwrap();
}

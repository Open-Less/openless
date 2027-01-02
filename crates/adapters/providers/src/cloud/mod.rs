mod chat;
mod search;
mod speech;
mod tts;
mod volcengine;
use crate::stream::produce;
use openless_credentials_contract::{CredentialError, CredentialVault};
use openless_domain_providers::{Resolved, evaluate, models, resolve};
use openless_providers_contract::{ProviderError::*, ProviderRole::*, *};
use openless_values::{BoxFuture, BoxStream};
use reqwest::{
    Client, RequestBuilder, Response,
    header::{AUTHORIZATION, HeaderValue, RETRY_AFTER},
};
pub use search::WebSearch;
use std::{sync::Arc, time::Duration};
use tokio::sync::mpsc::Sender;

const LIMIT: usize = 4 << 20;
type Events = Sender<ProviderEvent>;
pub struct Cloud {
    client: Client,
    vault: Arc<dyn CredentialVault>,
}
struct Session {
    client: Client,
    service: String,
    role: ProviderRole,
    headers: reqwest::header::HeaderMap,
    target: Resolved,
}

fn sensitive(raw: &[u8]) -> Result<HeaderValue, ProviderError> {
    if raw.is_empty() || !raw.iter().all(u8::is_ascii_graphic) {
        return Err(Authentication);
    }
    let mut value = HeaderValue::from_bytes(raw).map_err(|_| Authentication)?;
    value.set_sensitive(true);
    Ok(value)
}
fn socket_error(error: tokio_tungstenite::tungstenite::Error) -> ProviderError {
    if let tokio_tungstenite::tungstenite::Error::Http(response) = error {
        evaluate(
            response.status().as_u16(),
            response.body().as_deref().unwrap_or_default(),
            None,
        )
        .err()
        .unwrap_or(InvalidResponse)
    } else {
        ServiceUnavailable
    }
}

fn network(e: reqwest::Error) -> ProviderError {
    if e.is_timeout() {
        Timeout
    } else if e.is_connect() {
        Offline
    } else if e.is_builder() {
        InvalidConfiguration
    } else {
        ServiceUnavailable
    }
}
fn client() -> Result<Client, ProviderError> {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(network)
}
async fn body(mut response: Response) -> Result<Vec<u8>, ProviderError> {
    let status = response.status().as_u16();
    let retry = response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|h| h.to_str().ok()?.parse().ok())
        .map(Duration::from_secs);
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network)? {
        if bytes.len() + chunk.len() > LIMIT {
            return Err(InvalidResponse);
        }
        bytes.extend_from_slice(&chunk);
    }
    evaluate(status, &bytes, retry)?;
    Ok(bytes)
}
impl Cloud {
    pub fn new(vault: Arc<dyn CredentialVault>) -> Result<Self, ProviderError> {
        Ok(Self {
            client: client()?,
            vault,
        })
    }
    async fn prepare(&self, c: ProviderConnection) -> Result<Session, ProviderError> {
        let target = resolve(&c)?;
        let service = c.channel.service.0;
        let mut headers = reqwest::header::HeaderMap::new();
        if let Some(reference) = c.channel.credential {
            let secret = self.vault.resolve(reference).await.map_err(|e| match e {
                CredentialError::Unavailable => ServiceUnavailable,
                _ => Authentication,
            })?;
            if service == "volcengine" {
                headers = volcengine::credentials(&secret.0)?;
            } else if service == "elevenlabs" {
                headers.insert("xi-api-key", sensitive(&secret.0)?);
            } else {
                let key = sensitive(&secret.0)?;
                let mut bearer =
                    HeaderValue::from_bytes(&[b"Bearer ".as_slice(), key.as_bytes()].concat())
                        .map_err(|_| Authentication)?;
                bearer.set_sensitive(true);
                headers.insert(AUTHORIZATION, bearer);
            }
        }
        Ok(Session {
            client: self.client.clone(),
            service,
            role: c.role,
            headers,
            target,
        })
    }
}
impl Session {
    fn authorize(&self, request: RequestBuilder) -> RequestBuilder {
        request.headers(self.headers.clone())
    }
    fn url(&self, resource: &str) -> String {
        let base = &self.target.endpoint;
        if base.ends_with(resource) {
            base.clone()
        } else {
            format!("{base}{resource}")
        }
    }
    fn json(&self, url: String, value: serde_json::Value) -> RequestBuilder {
        self.authorize(
            self.client
                .post(url)
                .header("content-type", "application/json")
                .body(value.to_string()),
        )
    }
    fn model(&self) -> Result<&str, ProviderError> {
        self.target.model.as_deref().ok_or(InvalidConfiguration)
    }
    async fn list(&self) -> Result<Vec<ProviderModel>, ProviderError> {
        if matches!(
            self.service.as_str(),
            "volcengine" | "bailian" | "bailian-fun-asr-flash"
        ) {
            let id = self.model()?.to_owned();
            return Ok(vec![ProviderModel {
                id: ProviderModelId(id.clone()),
                name: id,
                roles: vec![self.role],
            }]);
        }
        let response = self
            .authorize(self.client.get(self.url("/models")))
            .send()
            .await
            .map_err(network)?;
        models(self.role, &body(response).await?)
    }
    async fn run(self, work: ProviderWork, events: Events) -> Result<(), ProviderError> {
        match work {
            ProviderWork::Recognize(r) => self.recognize(r, &events).await,
            ProviderWork::Generate {
                messages,
                output_language,
            } => self.generate(messages, output_language, &events).await,
            ProviderWork::Synthesize { text, voice, .. } => {
                self.synthesize(text, voice, &events).await
            }
        }
    }
}

impl ProviderTransport for Cloud {
    fn probe(&self, c: ProviderConnection) -> BoxFuture<'_, Result<(), ProviderError>> {
        Box::pin(async move {
            let session = self.prepare(c).await?;
            if session.service == "volcengine" {
                let probe = RecognitionRequest {
                    audio: RecognitionAudio::Complete(openless_values::NormalizedPcm(vec![
                        0;
                        8000
                    ])),
                    language: None,
                    vocabulary: vec![],
                };
                session.volcengine(probe, None).await?;
            } else if session.role == Asr && session.service != "gemini" {
                session.transcribe(&[0; 8000], None, &[]).await?;
            } else {
                session.list().await?;
            }
            Ok(())
        })
    }
    fn list_models(
        &self,
        c: ProviderConnection,
    ) -> BoxFuture<'_, Result<Vec<ProviderModel>, ProviderError>> {
        Box::pin(async move { self.prepare(c).await?.list().await })
    }
    fn start(
        &self,
        request: ProviderRequest,
    ) -> BoxFuture<
        '_,
        Result<BoxStream<'static, Result<ProviderEvent, ProviderError>>, ProviderError>,
    > {
        Box::pin(async move {
            openless_domain_providers::validate_work(request.connection.role, &request.work)?;
            let session = self.prepare(request.connection).await?;
            Ok(produce(move |events| session.run(request.work, events)))
        })
    }
}

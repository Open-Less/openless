mod accounts;
#[cfg(test)]
mod accounts_test;
mod chat;
mod dashscope;
mod realtime;
mod search;
mod signing;
mod speech;
mod trace;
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
    trace: trace::Capture,
    accounts: Option<Arc<accounts::Accounts>>,
    client: Client,
    vault: Arc<dyn CredentialVault>,
}
struct Session {
    trace: trace::Capture,
    client: Client,
    service: String,
    role: ProviderRole,
    headers: reqwest::header::HeaderMap,
    target: Resolved,
    options: ProviderOptions,
    signature: Option<signing::Identity>,
}

fn sensitive(raw: &[u8]) -> Result<HeaderValue, ProviderError> {
    if raw.is_empty() || !raw.iter().all(u8::is_ascii_graphic) {
        return Err(Authentication);
    }
    let mut value = HeaderValue::from_bytes(raw).map_err(|_| Authentication)?;
    value.set_sensitive(true);
    Ok(value)
}
fn bearer(raw: &[u8]) -> Result<HeaderValue, ProviderError> {
    let key = sensitive(raw)?;
    let mut bearer = HeaderValue::from_bytes(&[b"Bearer ".as_slice(), key.as_bytes()].concat())
        .map_err(|_| Authentication)?;
    bearer.set_sensitive(true);
    Ok(bearer)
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
async fn body(response: Response) -> Result<Vec<u8>, ProviderError> {
    let status = response.status().as_u16();
    let retry = response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|h| h.to_str().ok()?.parse().ok())
        .map(Duration::from_secs);
    let bytes = bounded_body(response).await?;
    evaluate(status, &bytes, retry)?;
    Ok(bytes)
}

async fn bounded_body(mut response: Response) -> Result<Vec<u8>, ProviderError> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network)? {
        if bytes.len() + chunk.len() > LIMIT {
            return Err(InvalidResponse);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}
impl Cloud {
    pub fn new(vault: Arc<dyn CredentialVault>) -> Result<Self, ProviderError> {
        Ok(Self {
            accounts: None,
            trace: Default::default(),
            client: client()?,
            vault,
        })
    }
    async fn prepare(&self, c: ProviderConnection) -> Result<Session, ProviderError> {
        let mut target = resolve(&c)?;
        let oauth = c.channel.service.is_oauth();
        let messages = c.channel.controls(c.role).messages;
        let protocol = c.channel.bailian_protocol();
        let mut options = c.channel.advanced;
        options.bailian_protocol = protocol;
        let service = c.channel.service.0;
        let mut headers = reqwest::header::HeaderMap::new();
        let mut signature = None;
        for (name, value) in &options.headers {
            headers.insert(
                reqwest::header::HeaderName::from_bytes(name.as_bytes())
                    .map_err(|_| InvalidConfiguration)?,
                HeaderValue::from_str(value).map_err(|_| InvalidConfiguration)?,
            );
        }
        if messages {
            headers.insert("anthropic-version", HeaderValue::from_static("2023-06-01"));
        }
        if oauth {
            let reference = c.channel.credential.ok_or(Authentication)?;
            let accounts = self.accounts.as_ref().ok_or(Authentication)?;
            let (resource, token) = accounts.authorize(reference).await?;
            target.endpoint = resource;
            headers.insert(AUTHORIZATION, token);
        } else if let Some(reference) = c.channel.credential {
            if reference.account_channel().is_some() {
                return Err(Authentication);
            }
            let secret = self.vault.resolve(reference).await.map_err(|e| match e {
                CredentialError::Unavailable => ServiceUnavailable,
                _ => Authentication,
            })?;
            let secret = zeroize::Zeroizing::new(secret.0);
            if matches!(service.as_str(), "iflytek" | "xfyun" | "tencent-cloud") {
                signature = Some(signing::Identity::parse(&service, &secret)?);
            } else if messages {
                headers.insert("x-api-key", sensitive(&secret)?);
            } else if service == "volcengine" {
                headers.extend(volcengine::credentials(&secret)?);
                if options.volc_agent_plan && !headers.contains_key("x-api-key") {
                    return Err(Authentication);
                }
                if let Some(id) = &options.volc_resource_id {
                    headers.insert("x-api-resource-id", sensitive(id.as_bytes())?);
                }
            } else if service == "elevenlabs" {
                headers.insert("xi-api-key", sensitive(&secret)?);
            } else if options.realtime.auth_mode == RealtimeAuthMode::ApiKey {
                headers.insert("api-key", sensitive(&secret)?);
            } else if options.realtime.auth_mode == RealtimeAuthMode::Headers {
                headers.extend(signing::private_headers(&secret)?);
            } else {
                headers.insert(AUTHORIZATION, bearer(&secret)?);
            }
        }
        Ok(Session {
            trace: self.trace.clone(),
            client: self.client.clone(),
            service,
            role: c.role,
            headers,
            target,
            options,
            signature,
        })
    }
}
impl Session {
    fn realtime_profile(&self) -> Option<realtime::Profile> {
        if self.options.bailian_protocol == BailianProtocol::QwenRealtime {
            Some(realtime::Profile::QwenAsr)
        } else {
            realtime::Profile::for_service(&self.service)
        }
    }
    fn authorize(&self, request: RequestBuilder) -> RequestBuilder {
        request.headers(self.headers.clone())
    }
    fn url(&self, resource: &str) -> String {
        let mut base = self.target.endpoint.as_str();
        for suffix in ["/messages", "/responses", "/chat/completions", "/models"] {
            if let Some(prefix) = base.strip_suffix(suffix) {
                base = prefix;
                break;
            }
        }
        if base.ends_with(resource) {
            base.to_owned()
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
        if realtime::Profile::for_service(&self.service).is_some()
            || matches!(
                self.service.as_str(),
                "volcengine" | "bailian" | "bailian-fun-asr-flash"
            )
        {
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
        let bytes = body(response).await?;
        if matches!(self.service.as_str(), "codex_oauth" | "chatgpt_siwc") {
            accounts::account_models(&bytes)
        } else {
            models(self.role, &bytes)
        }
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
    fn hotword_trace(&self, action: TraceControl) -> Result<Option<HotwordTrace>, ProviderError> {
        self.trace.control(action)
    }
    fn seal_account(
        &self,
        reference: openless_credentials_contract::CredentialRef,
    ) -> BoxFuture<'_, Result<(), ProviderError>> {
        Box::pin(async move {
            self.accounts
                .as_ref()
                .ok_or(Authentication)?
                .seal(reference)
                .await
        })
    }
    fn encode_secret(
        &self,
        secret: ProviderSecret,
    ) -> Result<openless_credentials_contract::ProtectedInput, ProviderError> {
        Cloud::credentials(secret)
    }
    fn account(
        &self,
        channel: openless_values::ChannelId,
        action: AccountAction,
    ) -> BoxFuture<'_, Result<AccountResult, ProviderError>> {
        Box::pin(async move {
            self.accounts
                .as_ref()
                .ok_or(Authentication)?
                .apply(channel, action)
                .await
        })
    }
    fn probe(&self, c: ProviderConnection) -> BoxFuture<'_, Result<(), ProviderError>> {
        Box::pin(async move {
            let session = self.prepare(c).await?;
            if session.options.bailian_protocol == BailianProtocol::DashscopeRealtime {
                return session.paraformer(None).await;
            }
            if let Some(profile) = session.realtime_profile() {
                return profile.probe(&session).await;
            }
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
                session
                    .transcribe(&[0; 8000], None, &[], speech::Purpose::Probe)
                    .await?;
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

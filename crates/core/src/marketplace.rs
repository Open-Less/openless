//! Marketplace catalog and authenticated publishing.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use futures_util::StreamExt;

use crate::domains::{
    MarketplaceApi, MarketplaceAuthStatus, MarketplaceDetail, MarketplaceLikeResult,
    MarketplaceListItem, MarketplaceMyPackItem, MarketplaceQuery, MarketplaceUploadResult,
    OAuthDeviceFlow, OAuthPollResult,
};
use crate::errors::{BackendError, BackendErrorCode};
use crate::events::{BackendEventKind, BackendEventPublisher};
use crate::github_identity::GithubIdentity;
use crate::types::StylePackChange;
use crate::{PreferencesStore, StylePack, StylePackStore};

pub use crate::github_identity::MARKETPLACE_GITHUB_TOKEN_ACCOUNT;
pub const MARKETPLACE_BASE_URL: &str = "https://apic.openless.top";

#[derive(Debug, Clone)]
pub struct MarketplaceConfig {
    pub base_url: reqwest::Url,
}

impl MarketplaceConfig {
    pub fn new(base_url: impl AsRef<str>) -> Result<Self, BackendError> {
        let parse = |value: &str, name: &str| {
            reqwest::Url::parse(value).map_err(|_| {
                BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    format!("invalid {name} URL"),
                )
            })
        };
        Ok(Self {
            base_url: parse(base_url.as_ref(), "marketplace")?,
        })
    }

    pub fn production() -> Self {
        Self::new(MARKETPLACE_BASE_URL).expect("built-in Marketplace URLs are valid")
    }
}
#[derive(Clone)]
pub(crate) struct MarketplaceService {
    config: MarketplaceConfig,
    identity: Arc<GithubIdentity>,
    #[allow(dead_code)]
    preferences: Arc<PreferencesStore>,
    #[allow(dead_code)]
    style_packs: Arc<StylePackStore>,
    #[allow(dead_code)]
    events: BackendEventPublisher,
    #[allow(dead_code)]
    style_pack_revision: Arc<AtomicU64>,
    #[allow(dead_code)]
    install_lock: Arc<tokio::sync::Mutex<()>>,
}

impl MarketplaceService {
    pub(crate) fn new(
        config: MarketplaceConfig,
        identity: Arc<GithubIdentity>,
        preferences: Arc<PreferencesStore>,
        style_packs: Arc<StylePackStore>,
        events: BackendEventPublisher,
        style_pack_revision: Arc<AtomicU64>,
    ) -> Result<Self, BackendError> {
        Ok(Self {
            config,
            identity,
            preferences,
            style_packs,
            events,
            style_pack_revision,
            install_lock: Arc::new(tokio::sync::Mutex::new(())),
        })
    }

    pub(crate) fn public_url(&self, path: &str) -> Result<reqwest::Url, BackendError> {
        self.config.base_url.join(path).map_err(|_| {
            BackendError::new(
                BackendErrorCode::InvalidArgument,
                "invalid Marketplace request URL",
            )
        })
    }

    async fn send_with_retry<F>(&self, make: F) -> Result<reqwest::Response, BackendError>
    where
        F: Fn() -> reqwest::RequestBuilder,
    {
        const MAX_ATTEMPTS: u32 = 10;
        let mut attempt = 0;
        loop {
            attempt += 1;
            match make().send().await {
                Ok(response) => return Ok(response),
                Err(error) if error.is_connect() && attempt < MAX_ATTEMPTS => {
                    let backoff = (150u64 * 2u64.pow((attempt - 1).min(3))).min(900);
                    tokio::time::sleep(Duration::from_millis(backoff)).await;
                }
                Err(_) => {
                    return Err(BackendError::new(
                        BackendErrorCode::Provider,
                        "Marketplace request failed",
                    ))
                }
            }
        }
    }

    async fn public_get(
        &self,
        url: reqwest::Url,
        timeout: Duration,
    ) -> Result<reqwest::Response, BackendError> {
        let response = self
            .send_with_retry(|| {
                crate::net::credential_http_for_url(url.as_str())
                    .get(url.clone())
                    .timeout(timeout)
            })
            .await?;
        if response.status().is_redirection() {
            return Err(BackendError::new(
                BackendErrorCode::Provider,
                "marketplace_public_redirect_rejected",
            ));
        }
        if !response.status().is_success() {
            return Err(BackendError::new(
                BackendErrorCode::Provider,
                format!("Marketplace request HTTP {}", response.status()),
            ));
        }
        Ok(response)
    }

    async fn download_archive_impl(&self, pack_id: &str) -> Result<Vec<u8>, BackendError> {
        if !is_remote_pack_id(pack_id) {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "invalid Marketplace pack id",
            ));
        }
        let url = self.public_url(&format!("packs/{pack_id}/download"))?;
        let response = self.public_get(url, Duration::from_secs(30)).await?;
        let limit = crate::style_pack_archive::STYLE_PACK_ARCHIVE_MAX_COMPRESSED_BYTES;
        if response
            .content_length()
            .is_some_and(|length| length > limit as u64)
        {
            return Err(BackendError::new(
                BackendErrorCode::Provider,
                format!("Marketplace archive exceeds {limit} compressed bytes"),
            ));
        }
        let capacity = response
            .content_length()
            .and_then(|length| usize::try_from(length).ok())
            .unwrap_or(0)
            .min(limit);
        let mut bytes = Vec::with_capacity(capacity);
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|_| {
                BackendError::new(
                    BackendErrorCode::Provider,
                    "read Marketplace archive failed",
                )
            })?;
            if bytes.len().saturating_add(chunk.len()) > limit {
                return Err(BackendError::new(
                    BackendErrorCode::Provider,
                    format!("Marketplace archive exceeds {limit} streamed compressed bytes"),
                ));
            }
            bytes.extend_from_slice(&chunk);
        }
        crate::style_pack_archive::validate_style_pack_archive_bytes(&bytes).map_err(|_| {
            BackendError::new(
                BackendErrorCode::Provider,
                "Marketplace returned an invalid style pack archive",
            )
        })?;
        Ok(bytes)
    }

    async fn install_impl(&self, pack_id: String) -> Result<StylePack, BackendError> {
        if !is_remote_pack_id(&pack_id) {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "invalid Marketplace pack id",
            ));
        }
        let _guard = self.install_lock.try_lock().map_err(|_| {
            BackendError::new(
                BackendErrorCode::Busy,
                "another Marketplace installation is already running",
            )
        })?;
        let detail = MarketplaceApi::detail(self, pack_id.clone()).await?;
        let archive = self.download_archive_impl(&pack_id).await?;
        let pack = self.style_packs.import_from_zip_bytes_with_origin(
            &archive,
            pack_id,
            Some(detail.summary.author_login),
        )?;
        let revision = self.style_pack_revision.fetch_add(1, Ordering::AcqRel) + 1;
        self.events.publish(
            None,
            BackendEventKind::StylePacksChanged(StylePackChange { revision }),
        );
        Ok(pack)
    }

    async fn authenticated_response(
        &self,
        method: reqwest::Method,
        path: &str,
        timeout: Duration,
    ) -> Result<reqwest::Response, BackendError> {
        let token = self.identity.read_access_token().await?;
        let url = self.public_url(path)?;
        let response = self
            .send_with_retry(|| {
                crate::net::credential_http_for_url(url.as_str())
                    .request(method.clone(), url.clone())
                    .bearer_auth(token.expose_secret())
                    .timeout(timeout)
            })
            .await?;
        self.validate_authenticated_response(response).await
    }

    async fn validate_authenticated_response(
        &self,
        response: reqwest::Response,
    ) -> Result<reqwest::Response, BackendError> {
        let status = response.status();
        if status.is_redirection() {
            return Err(BackendError::new(
                BackendErrorCode::Provider,
                "marketplace_authenticated_redirect_rejected",
            ));
        }
        if status == reqwest::StatusCode::UNAUTHORIZED {
            let _ = self.identity.clear_authentication().await;
            return Err(GithubIdentity::authentication_required());
        }
        if !status.is_success() {
            return Err(BackendError::new(
                BackendErrorCode::Provider,
                format!("authenticated Marketplace request HTTP {status}"),
            ));
        }
        Ok(response)
    }

    async fn upload_impl(
        &self,
        pack_id: String,
        requested_origin: Option<String>,
    ) -> Result<MarketplaceUploadResult, BackendError> {
        if !is_local_pack_id(&pack_id) {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "invalid local style pack id",
            ));
        }
        if requested_origin
            .as_deref()
            .is_some_and(|origin| !is_remote_pack_id(origin))
        {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "invalid Marketplace origin pack id",
            ));
        }
        let local_pack = self.style_packs.get(&pack_id)?;
        let origin_pack_id = requested_origin.or_else(|| local_pack.origin_pack_id.clone());
        let archive = self.style_packs.export_zip_bytes(&pack_id)?;
        let token = self.identity.read_access_token().await?;
        let url = self.public_url("packs")?;
        let upload_pack_id = pack_id.clone();
        let upload_origin = origin_pack_id.clone();
        let response = self
            .send_with_retry(|| {
                let part = reqwest::multipart::Part::bytes(archive.clone())
                    .file_name(format!("{upload_pack_id}.zip"))
                    .mime_str("application/zip")
                    .expect("static ZIP MIME type is valid");
                let mut form = reqwest::multipart::Form::new().part("file", part);
                if let Some(origin) = &upload_origin {
                    form = form.text("origin_pack_id", origin.clone());
                }
                crate::net::credential_http_for_url(url.as_str())
                    .post(url.clone())
                    .bearer_auth(token.expose_secret())
                    .timeout(Duration::from_secs(30))
                    .multipart(form)
            })
            .await?;
        let response = self.validate_authenticated_response(response).await?;
        let result: MarketplaceUploadResult = response.json().await.map_err(|_| {
            BackendError::new(
                BackendErrorCode::Provider,
                "parse Marketplace upload result failed",
            )
        })?;
        if !is_remote_pack_id(&result.id) {
            return Err(BackendError::new(
                BackendErrorCode::Provider,
                "Marketplace upload returned an invalid pack id",
            ));
        }
        if origin_pack_id.is_none() {
            let author_login = self.preferences.get().marketplace_dev_login;
            if self
                .style_packs
                .set_origin(&pack_id, Some(result.id.clone()), Some(author_login))
                .is_ok()
            {
                let revision = self.style_pack_revision.fetch_add(1, Ordering::AcqRel) + 1;
                self.events.publish(
                    None,
                    BackendEventKind::StylePacksChanged(StylePackChange { revision }),
                );
            }
        }
        Ok(result)
    }
}
fn is_remote_pack_id(value: &str) -> bool {
    if value.len() != 36 {
        return false;
    }
    value.bytes().enumerate().all(|(index, byte)| {
        if matches!(index, 8 | 13 | 18 | 23) {
            byte == b'-'
        } else {
            byte.is_ascii_hexdigit()
        }
    })
}

fn is_local_pack_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

impl MarketplaceApi for MarketplaceService {
    fn list(
        &self,
        query: MarketplaceQuery,
    ) -> BoxFuture<'static, Result<Vec<MarketplaceListItem>, BackendError>> {
        let mut url = match self.public_url("packs") {
            Ok(url) => url,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        {
            let mut pairs = url.query_pairs_mut();
            if let Some(query) = query
                .query
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
            {
                pairs.append_pair("q", query);
            }
            if let Some(sort) = query
                .sort
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
            {
                pairs.append_pair("sort", sort);
            }
            if let Some(limit) = query.limit {
                pairs.append_pair("limit", &limit.to_string());
            }
        }
        let this = self.clone();
        Box::pin(async move {
            let response = this.public_get(url, Duration::from_secs(15)).await?;
            read_bounded_json(response, 2 * 1024 * 1024, "parse Marketplace list failed").await
        })
    }

    fn detail(
        &self,
        pack_id: String,
    ) -> BoxFuture<'static, Result<MarketplaceDetail, BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            if !is_remote_pack_id(&pack_id) {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "invalid Marketplace pack id",
                ));
            }
            let url = this.public_url(&format!("packs/{pack_id}"))?;
            let response = this.public_get(url, Duration::from_secs(15)).await?;
            read_bounded_json(response, 2 * 1024 * 1024, "parse Marketplace detail failed").await
        })
    }

    fn install(&self, pack_id: String) -> BoxFuture<'static, Result<StylePack, BackendError>> {
        let this = self.clone();
        Box::pin(async move { this.install_impl(pack_id).await })
    }

    fn download_archive(
        &self,
        pack_id: String,
    ) -> BoxFuture<'static, Result<Vec<u8>, BackendError>> {
        let this = self.clone();
        Box::pin(async move { this.download_archive_impl(&pack_id).await })
    }

    fn upload(
        &self,
        pack_id: String,
        origin_pack_id: Option<String>,
    ) -> BoxFuture<'static, Result<MarketplaceUploadResult, BackendError>> {
        let this = self.clone();
        Box::pin(async move { this.upload_impl(pack_id, origin_pack_id).await })
    }

    fn toggle_like(
        &self,
        pack_id: String,
    ) -> BoxFuture<'static, Result<MarketplaceLikeResult, BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            if !is_remote_pack_id(&pack_id) {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "invalid Marketplace pack id",
                ));
            }
            let response = this
                .authenticated_response(
                    reqwest::Method::POST,
                    &format!("packs/{pack_id}/like"),
                    Duration::from_secs(10),
                )
                .await?;
            response.json().await.map_err(|_| {
                BackendError::new(
                    BackendErrorCode::Provider,
                    "parse Marketplace like result failed",
                )
            })
        })
    }

    fn delete(&self, pack_id: String) -> BoxFuture<'static, Result<(), BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            if !is_remote_pack_id(&pack_id) {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "invalid Marketplace pack id",
                ));
            }
            this.authenticated_response(
                reqwest::Method::DELETE,
                &format!("packs/{pack_id}"),
                Duration::from_secs(15),
            )
            .await?;
            Ok(())
        })
    }

    fn my_likes(&self) -> BoxFuture<'static, Result<Vec<String>, BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            let response = this
                .authenticated_response(reqwest::Method::GET, "me/likes", Duration::from_secs(10))
                .await?;
            response.json().await.map_err(|_| {
                BackendError::new(
                    BackendErrorCode::Provider,
                    "parse Marketplace liked packs failed",
                )
            })
        })
    }

    fn my_packs(&self) -> BoxFuture<'static, Result<Vec<MarketplaceMyPackItem>, BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            let response = this
                .authenticated_response(reqwest::Method::GET, "me/packs", Duration::from_secs(10))
                .await?;
            response.json().await.map_err(|_| {
                BackendError::new(
                    BackendErrorCode::Provider,
                    "parse Marketplace published packs failed",
                )
            })
        })
    }

    fn auth_status(&self) -> BoxFuture<'static, Result<MarketplaceAuthStatus, BackendError>> {
        self.identity.auth_status()
    }
    fn start_device_flow(&self) -> BoxFuture<'static, Result<OAuthDeviceFlow, BackendError>> {
        self.identity.start_device_flow()
    }
    fn poll_device_flow(
        &self,
        flow_id: String,
    ) -> BoxFuture<'static, Result<OAuthPollResult, BackendError>> {
        self.identity.poll_device_flow(flow_id)
    }
    fn cancel_device_flow(
        &self,
        flow_id: Option<String>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        self.identity.cancel_device_flow(flow_id)
    }
    fn logout(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.identity.logout()
    }
    fn verify_github_identity(
        &self,
    ) -> BoxFuture<'static, Result<crate::domains::VerifiedGithubIdentity, BackendError>> {
        self.identity.verify_github_identity()
    }
}
async fn read_bounded_json<T: serde::de::DeserializeOwned>(
    mut response: reqwest::Response,
    max_bytes: usize,
    parse_error: &'static str,
) -> Result<T, BackendError> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| {
        BackendError::new(
            BackendErrorCode::Provider,
            "Marketplace response read failed",
        )
    })? {
        if body.len().saturating_add(chunk.len()) > max_bytes {
            return Err(BackendError::new(
                BackendErrorCode::Provider,
                "Marketplace response exceeded size limit",
            ));
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body)
        .map_err(|_| BackendError::new(BackendErrorCode::Provider, parse_error))
}

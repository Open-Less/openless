//! Opaque ciphertext transport. The caller authenticates envelopes before use.
use reqwest::{header, Client, RequestBuilder, Response, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Duration;
use zeroize::Zeroize;
use StoreError::*;

mod github;
mod s3;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) use tests::open_loopback;

const LIMIT: usize = 32 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    WebDav,
    S3,
    GitHub,
    Azure,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Config {
    pub provider: Provider,
    pub endpoint: String,
    pub username: String,
    pub secret: String,
    pub region: String,
    pub branch: String,
    pub session_token: String,
}

impl Drop for Config {
    fn drop(&mut self) {
        self.username.zeroize();
        self.secret.zeroize();
        self.session_token.zeroize();
        self.endpoint.zeroize();
    }
}

use super::objects::{Objects, Read, StoreError};
use futures_util::future::BoxFuture;

pub(super) fn open_target(config: &Config) -> Result<Box<dyn Objects>, StoreError> {
    Ok(Box::new(Store::new(
        config,
        crate::net::use_system_proxy(),
    )?))
}

impl Objects for Store {
    fn identity(&self) -> &str {
        Store::identity(self)
    }
    fn read<'a>(&'a self, known: Option<&'a str>) -> BoxFuture<'a, Result<Read, StoreError>> {
        Box::pin(Store::read(self, known))
    }
    fn write<'a>(
        &'a self,
        expected: Option<&'a str>,
        body: &'a [u8],
        permit: &'a (dyn Fn() -> bool + Sync),
    ) -> BoxFuture<'a, Result<(), StoreError>> {
        Box::pin(Store::write(self, expected, body, permit))
    }
}

struct Store {
    config: Config,
    client: Client,
    target: Url,
    identity: String,
}

impl Store {
    pub fn new(config: &Config, use_system_proxy: bool) -> Result<Self, StoreError> {
        if config.secret.trim().is_empty()
            || config.endpoint.len() > 8192
            || config.endpoint.contains(['\\', '?', '#'])
            || config.endpoint.chars().any(char::is_control)
        {
            return Err(Invalid);
        }
        let target = if config.provider == Provider::GitHub {
            github::target(config)?
        } else {
            let raw = config.endpoint.split_once("://").ok_or(Invalid)?.1;
            let (authority, path) = raw.split_once('/').ok_or(Invalid)?;
            if authority.is_empty()
                || authority.contains('@')
                || path.split('/').any(|part| {
                    matches!(
                        part.to_ascii_lowercase().as_str(),
                        "." | ".." | "%2e" | "%2e." | ".%2e" | "%2e%2e"
                    )
                })
            {
                return Err(Unsafe);
            }
            let url = Url::parse(&config.endpoint).map_err(|_| Invalid)?;
            if url.scheme() != "https"
                || !url.has_host()
                || !url.username().is_empty()
                || url.password().is_some()
                || url.path().ends_with('/')
                || config.endpoint.trim() != config.endpoint
            {
                return Err(Unsafe);
            }
            match config.provider {
                Provider::WebDav if config.username.is_empty() || config.username.contains(':') => {
                    return Err(Invalid)
                }
                Provider::S3 => s3::target(config, url)?,
                Provider::Azure => {
                    let sas = config.secret.strip_prefix('?').unwrap_or(&config.secret);
                    if !sas.is_ascii()
                        || sas.contains('#')
                        || sas.bytes().any(|b| b <= 32 || b == 127)
                        || !sas.split('&').any(|s| s.starts_with("sig=") && s.len() > 4)
                        || sas.split('&').any(|s| {
                            !matches!(
                                s.split('=').next(),
                                Some(
                                    "sv" | "ss"
                                        | "srt"
                                        | "sp"
                                        | "st"
                                        | "se"
                                        | "sip"
                                        | "spr"
                                        | "sig"
                                        | "sr"
                                        | "si"
                                        | "skoid"
                                        | "sktid"
                                        | "skt"
                                        | "ske"
                                        | "sks"
                                        | "skv"
                                        | "saoid"
                                        | "suoid"
                                        | "scid"
                                        | "ses"
                                )
                            )
                        })
                    {
                        return Err(Invalid);
                    }
                    url
                }
                _ => url,
            }
        };
        let branch = if config.provider == Provider::GitHub {
            config.branch.as_str()
        } else {
            ""
        };
        let namespace = match config.provider {
            Provider::WebDav => "WebDav",
            Provider::S3 => "S3",
            Provider::GitHub => "GitHub",
            Provider::Azure => "Azure",
        };
        // Some DAV servers resolve the same URL relative to the authenticated user's home.
        let principal = if config.provider == Provider::WebDav {
            config.username.as_str()
        } else {
            ""
        };
        let identity = hex::encode(Sha256::digest(format!(
            "{namespace}\n{target}\n{branch}\n{principal}"
        )));
        let mut builder = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .referer(false)
            .user_agent("OpenLess-Sync")
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(90));
        if !use_system_proxy {
            builder = builder.no_proxy();
        }
        Ok(Self {
            config: config.clone(),
            client: builder.build().map_err(|_| Unavailable)?,
            target,
            identity,
        })
    }

    pub fn identity(&self) -> &str {
        &self.identity
    }

    fn request(
        &self,
        body: Option<&[u8]>,
        version: Option<&str>,
    ) -> Result<RequestBuilder, StoreError> {
        let mut url = self.target.clone();
        let cfg = &self.config;
        if cfg.provider == Provider::Azure {
            url.set_query(Some(cfg.secret.strip_prefix('?').unwrap_or(&cfg.secret)));
        }
        let mut req = match body {
            Some(bytes) => self
                .client
                .put(url)
                .header(header::CONTENT_TYPE, "application/octet-stream")
                .body(bytes.to_vec()),
            None => self
                .client
                .get(url)
                .header(header::CACHE_CONTROL, "no-cache"),
        };
        if let Some(tag) = version {
            validate_tag(tag)?;
            req = req.header(
                if body.is_some() {
                    header::IF_MATCH
                } else {
                    header::IF_NONE_MATCH
                },
                tag,
            );
        } else if body.is_some() {
            req = req.header(header::IF_NONE_MATCH, "*");
        }
        match cfg.provider {
            Provider::WebDav => Ok(req.basic_auth(&cfg.username, Some(&cfg.secret))),
            Provider::S3 => s3::sign(cfg, &self.target, req, body, version),
            Provider::Azure => {
                req = req.header("x-ms-version", "2023-11-03");
                if body.is_some() {
                    req = req.header("x-ms-blob-type", "BlockBlob");
                }
                Ok(req)
            }
            Provider::GitHub => Err(Invalid),
        }
    }

    pub async fn read(&self, known_version: Option<&str>) -> Result<Read, StoreError> {
        if self.config.provider == Provider::GitHub {
            return self.github_read(known_version).await;
        }
        let mut response = get(self.request(None, known_version)?).await?;
        // Apache can publish a weak validator during the first second after
        // a write. A weak comparison cannot authorize a replacement. Discard
        // the entire response and take one independent, unconditional snapshot.
        let weak_dav = self.config.provider == Provider::WebDav
            && matches!(response.status().as_u16(), 200 | 304)
            && response
                .headers()
                .get(header::ETAG)
                .is_some_and(|v| v.as_bytes().starts_with(b"W/"));
        if weak_dav {
            drop(response);
            tokio::time::sleep(Duration::from_millis(1_100)).await;
            response = get(self.request(None, None)?).await?;
            if matches!(response.status().as_u16(), 304 | 404) {
                return Err(Unsafe);
            }
        }
        #[cfg(test)]
        if std::env::var_os("OL_DAV_HOST").is_some() {
            eprintln!(
                "portable {:?} read status={} refreshed_weak={weak_dav} has_etag={}",
                self.config.provider,
                response.status().as_u16(),
                response.headers().contains_key(header::ETAG)
            );
        }
        match response.status().as_u16() {
            304 if known_version.is_some() => Ok(Read::Unchanged),
            404 => self.missing(response).await,
            200 => {
                let tag = response
                    .headers()
                    .get(header::ETAG)
                    .and_then(|v| v.to_str().ok())
                    .ok_or(Unsafe)?
                    .to_owned();
                validate_tag(&tag).map_err(|_| Unsafe)?;
                let bytes = bounded(response, LIMIT).await?;
                if bytes.is_empty() {
                    return Err(Unsafe);
                }
                Ok(Read::Found {
                    version: tag,
                    bytes,
                })
            }
            _ => Err(status(&response, false)),
        }
    }

    async fn missing(&self, response: Response) -> Result<Read, StoreError> {
        match self.config.provider {
            Provider::Azure
                if response
                    .headers()
                    .get("x-ms-error-code")
                    .is_some_and(|v| v == "BlobNotFound") =>
            {
                Ok(Read::Missing)
            }
            Provider::S3 => {
                let body = bounded(response, 65536).await?;
                let xml = std::str::from_utf8(&body).map_err(|_| Unsafe)?;
                if xml.contains("<Error>") && xml.contains("<Code>NoSuchKey</Code>") {
                    Ok(Read::Missing)
                } else {
                    Err(Unavailable)
                }
            }
            Provider::WebDav => {
                let parent = self.target.join(".").map_err(|_| Invalid)?;
                let probe = get(self
                    .client
                    .request(
                        reqwest::Method::from_bytes(b"PROPFIND").map_err(|_| Invalid)?,
                        parent,
                    )
                    .basic_auth(&self.config.username, Some(&self.config.secret))
                    .header("Depth", "0"))
                .await?;
                if probe.status().as_u16() == 207 {
                    Ok(Read::Missing)
                } else {
                    Err(status(&probe, false))
                }
            }
            _ => Err(Unavailable),
        }
    }

    pub async fn write(
        &self,
        expected_version: Option<&str>,
        bytes: &[u8],
        permit: &(dyn Fn() -> bool + Sync),
    ) -> Result<(), StoreError> {
        if bytes.is_empty() {
            return Err(Invalid);
        }
        if bytes.len() > LIMIT {
            return Err(TooLarge);
        }
        if self.config.provider == Provider::GitHub {
            return self.github_write(expected_version, bytes, permit).await;
        }
        put(self.request(Some(bytes), expected_version)?, false, permit).await
    }
}

fn validate_tag(tag: &str) -> Result<(), StoreError> {
    if !(2..=1024).contains(&tag.len())
        || !tag.starts_with('"')
        || !tag.ends_with('"')
        || !tag.as_bytes()[1..tag.len() - 1]
            .iter()
            .all(|&b| b == 33 || (35..=126).contains(&b))
    {
        return Err(Invalid);
    }
    Ok(())
}

async fn get(req: RequestBuilder) -> Result<Response, StoreError> {
    req.send()
        .await
        .map_err(|e| if e.is_builder() { Invalid } else { Unavailable })
}

async fn put(
    req: RequestBuilder,
    github: bool,
    permit: &(dyn Fn() -> bool + Sync),
) -> Result<(), StoreError> {
    // GitHub's privacy probe can finish after a pause or disconnect request.
    // A refusal here is known unsent, unlike cancellation after send().
    if !permit() {
        return Err(Cancelled);
    }
    let res = req.send().await.map_err(|e| {
        if e.is_builder() {
            Invalid
        } else {
            OutcomeUnknown
        }
    })?;
    #[cfg(test)]
    if std::env::var_os("OL_DAV_HOST").is_some() {
        eprintln!("portable write status={}", res.status().as_u16());
    }
    match res.status().as_u16() {
        200 | 201 => Ok(()),
        204 if !github => Ok(()),
        422 if github => Err(Conflict),
        _ => Err(status(&res, true)),
    }
}

fn status(res: &Response, write: bool) -> StoreError {
    match res.status().as_u16() {
        401 | 407 => Unauthorized,
        403 if res
            .headers()
            .get("x-ratelimit-remaining")
            .is_some_and(|v| v == "0")
            || res.headers().contains_key(header::RETRY_AFTER) =>
        {
            Unavailable
        }
        403 => Unauthorized,
        409 | 412 => Conflict,
        413 => TooLarge,
        // A redirect can be the receipt for a completed PUT (e.g. 303).
        // Never follow it. Re-read only the original object.
        300..=399 if write => OutcomeUnknown,
        300..=399 => Unsafe,
        400 | 405 | 422 => Invalid,
        408 if write => OutcomeUnknown,
        400..=499 => Unavailable,
        _ if write => OutcomeUnknown,
        _ => Unavailable,
    }
}

async fn bounded(mut res: Response, limit: usize) -> Result<Vec<u8>, StoreError> {
    if res.content_length().is_some_and(|n| n > limit as u64) {
        return Err(TooLarge);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|_| Unavailable)? {
        if chunk.len() > limit - bytes.len() {
            return Err(TooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

//! A single, fixed DAV collection shared by hosted and user-provided storage.
//! Run [HttpWebDavDirectory::probe_capabilities] before enabling automatic sync.
#[cfg(all(test, target_os = "macos"))]
mod apache;
mod collection;
#[cfg(any(test, feature = "test-loopback"))]
pub(crate) use collection::loopback_origin;
mod probe;
#[cfg(test)]
mod tests;
mod throttle;

use crate::{Directory, Fault, Read, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::{header, Client, Method, RequestBuilder, Response, Url};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use zeroize::Zeroizing;

// A per-response bound, independent of the total size of the vault.
const MAX_OBJECT: usize = 9 * 1024 * 1024;
const VALIDATOR_DELAY: Duration = Duration::from_millis(1100);

#[derive(Clone)]
pub struct HttpWebDavDirectory {
    client: Client,
    collection: Url,
    authorization: header::HeaderValue,
    writes_disabled: Arc<AtomicBool>,
    cooldown: Arc<std::sync::Mutex<Option<std::time::Instant>>>,
}

fn strong(tag: &str) -> bool {
    (2..=256).contains(&tag.len())
        && tag.starts_with('"')
        && tag.ends_with('"')
        && tag.as_bytes()[1..tag.len() - 1]
            .iter()
            .all(|b| matches!(b, 33 | 35..=126))
}

fn validator(response: &Response) -> Result<Option<String>> {
    let mut tags = response.headers().get_all(header::ETAG).iter();
    let Some(raw) = tags.next() else {
        return Ok(None);
    };
    if tags.next().is_some() {
        return Err(Fault::Weak);
    }
    let value = raw.to_str().map_err(|_| Fault::Weak)?;
    if strong(value) {
        Ok(Some(value.to_owned()))
    } else if value.starts_with("W/") {
        // A weak validator can only trigger a fresh read. Never promote it to If-Match.
        Ok(None)
    } else {
        Err(Fault::Weak)
    }
}

async fn body(mut response: Response, limit: usize) -> Result<Vec<u8>> {
    if response
        .content_length()
        .is_some_and(|size| size > limit as u64)
    {
        return Err(Fault::Limit);
    }
    let mut bytes = vec![];
    while let Some(chunk) = response.chunk().await.map_err(|_| Fault::Offline)? {
        if chunk.len() > limit - bytes.len() {
            return Err(Fault::Limit);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

impl HttpWebDavDirectory {
    /// Bind a BYO parent folder to the recovery-derived vault name.
    pub fn basic(base: &str, vault: &str, user: &str, password: &str) -> Result<Self> {
        if user.is_empty()
            || user.contains(':')
            || password.is_empty()
            || user.chars().chain(password.chars()).any(char::is_control)
        {
            return Err(Fault::Format);
        }
        let pair = Zeroizing::new(format!("{user}:{password}"));
        let mut credential = Zeroizing::new(String::from("Basic "));
        STANDARD.encode_string(pair.as_bytes(), &mut credential);
        Self::new(base, vault, credential)
    }

    /// Use a credential issued by this BYO server only. Never pass an OAuth login token.
    pub fn custom_bearer(base: &str, vault: &str, token: &str) -> Result<Self> {
        if ["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_"]
            .iter()
            .any(|prefix| token.starts_with(prefix))
        {
            return Err(Fault::Format);
        }
        Self::with_bearer(base, vault, token)
    }

    pub(crate) fn bearer(base: &str, vault: &str, token: &str) -> Result<Self> {
        let (origin, rest) = base.split_once("/dav/").ok_or(Fault::Format)?;
        if !crate::auth::valid_broker_origin(origin)
            || !rest.strip_suffix('/').is_some_and(collection::object_name)
        {
            return Err(Fault::Format);
        }
        Self::with_bearer(base, vault, token)
    }

    fn with_bearer(base: &str, vault: &str, token: &str) -> Result<Self> {
        if token.is_empty() || !token.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(Fault::Format);
        }
        Self::new(base, vault, Zeroizing::new(format!("Bearer {token}")))
    }

    fn new(base: &str, vault: &str, credential: Zeroizing<String>) -> Result<Self> {
        let collection = collection::endpoint(base, vault)?;
        let mut authorization =
            header::HeaderValue::from_str(&credential).map_err(|_| Fault::Format)?;
        authorization.set_sensitive(true);
        let client = Client::builder();
        let client = if collection.scheme() == "http" {
            // Test-only loopback traffic must never enter the system proxy.
            client.no_proxy()
        } else {
            client
        };
        let client = client
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|_| Fault::Offline)?;
        Ok(Self {
            client,
            collection,
            authorization,
            writes_disabled: Arc::default(),
            cooldown: Arc::default(),
        })
    }

    fn check_validator<T>(&self, result: Result<T>) -> Result<T> {
        if matches!(result, Err(Fault::Weak)) {
            self.writes_disabled.store(true, Ordering::Release);
        }
        result
    }

    fn request(&self, method: Method, path: Option<&str>) -> Result<RequestBuilder> {
        if (method == Method::PUT || method == Method::DELETE || method.as_str() == "MKCOL")
            && self.writes_disabled.load(Ordering::Acquire)
        {
            return Err(Fault::Weak);
        }
        let url = match path {
            None => self.collection.clone(),
            Some(path) if collection::object_name(path) => {
                self.collection.join(path).map_err(|_| Fault::Format)?
            }
            _ => return Err(Fault::Format),
        };
        Ok(self
            .client
            .request(method, url)
            .header(header::AUTHORIZATION, self.authorization.clone())
            .header(header::ACCEPT_ENCODING, "identity")
            .header(header::CACHE_CONTROL, "no-cache, no-transform"))
    }

    async fn read(&self, path: &str, mut known: Option<&str>, retry: bool) -> Result<Read> {
        let mut can_retry = retry;
        loop {
            let mut request = self.request(Method::GET, Some(path))?;
            if let Some(tag) = known {
                if !strong(tag) {
                    return Err(Fault::Weak);
                }
                request = request.header(header::IF_NONE_MATCH, tag);
            }
            let response = self.send(request).await?;
            match response.status().as_u16() {
                404 => return Ok(Read::Missing),
                304 if known.is_some() => {
                    if validator(&response)?.as_deref() != known {
                        return Err(Fault::Weak);
                    }
                    return Ok(Read::Unchanged);
                }
                200 => {
                    if let Some(tag) = validator(&response)? {
                        return Ok(Read::Found {
                            tag,
                            bytes: body(response, MAX_OBJECT).await?,
                        });
                    }
                    if !can_retry {
                        return Err(Fault::Weak);
                    }
                    can_retry = false;
                    known = None;
                    drop(response);
                    tokio::time::sleep(VALIDATOR_DELAY).await;
                }
                status => return Err(Fault::Status(status)),
            }
        }
    }

    async fn put(&self, path: &str, expected: Option<&str>, bytes: &[u8]) -> Result<String> {
        if bytes.len() > MAX_OBJECT {
            return Err(Fault::Limit);
        }
        let request = self.request(Method::PUT, Some(path))?;
        let request = match expected {
            Some(tag) if strong(tag) => request.header(header::IF_MATCH, tag),
            Some(_) => return Err(Fault::Weak),
            None => request.header(header::IF_NONE_MATCH, "*"),
        };
        let response = self
            .send(
                request
                    .header(header::CONTENT_TYPE, "application/octet-stream")
                    .body(bytes.to_vec()),
            )
            .await?;
        match response.status().as_u16() {
            200 | 201 | 204 => (),
            412 => return Err(Fault::Precondition),
            404 => return Err(Fault::Missing),
            code => return Err(Fault::Status(code)),
        }
        if let Some(tag) = validator(&response)? {
            return Ok(tag);
        }
        let weak = response.headers().contains_key(header::ETAG);
        drop(response);
        if weak {
            tokio::time::sleep(VALIDATOR_DELAY).await
        }
        // Another writer can win between the PUT and this GET. Its validator
        // must never be attached to our proposed bytes in the local journal.
        match self.read(path, None, !weak).await? {
            Read::Found { tag, bytes: actual } if actual == bytes => Ok(tag),
            Read::Missing => Err(Fault::Missing),
            _ => Err(Fault::Busy),
        }
    }
}

impl Directory for HttpWebDavDirectory {
    async fn mkcol(&self) -> Result<()> {
        let request = self.request(
            Method::from_bytes(b"MKCOL").map_err(|_| Fault::Format)?,
            None,
        )?;
        match self.send(request).await?.status().as_u16() {
            201 | 405 => Ok(()),
            status => Err(Fault::Status(status)),
        }
    }
    async fn propfind_depth0(&self) -> Result<()> {
        let xml = r#"<D:propfind xmlns:D="DAV:"><D:prop><D:resourcetype/></D:prop></D:propfind>"#;
        let response = self
            .send(
                self.request(
                    Method::from_bytes(b"PROPFIND").map_err(|_| Fault::Format)?,
                    None,
                )?
                .header("Depth", "0")
                .header(header::CONTENT_TYPE, "application/xml")
                .body(xml),
            )
            .await?;
        if response.status().as_u16() != 207 {
            return Err(Fault::Status(response.status().as_u16()));
        }
        collection::check(&body(response, 256 * 1024).await?, &self.collection)
    }
    async fn get(&self, path: &str, tag: Option<&str>) -> Result<Read> {
        self.check_validator(self.read(path, tag, true).await)
    }
    async fn put_create_only(&self, path: &str, bytes: &[u8]) -> Result<String> {
        self.check_validator(self.put(path, None, bytes).await)
    }
    async fn put_if_match(&self, path: &str, tag: &str, bytes: &[u8]) -> Result<String> {
        self.check_validator(self.put(path, Some(tag), bytes).await)
    }
    async fn delete_if_match(&self, path: &str, tag: &str) -> Result<()> {
        if !strong(tag) {
            return Err(Fault::Weak);
        }
        let response = self
            .send(
                self.request(Method::DELETE, Some(path))?
                    .header(header::IF_MATCH, tag),
            )
            .await?;
        match response.status().as_u16() {
            200 | 204 => Ok(()),
            412 => Err(Fault::Precondition),
            404 => Err(Fault::Missing),
            status => Err(Fault::Status(status)),
        }
    }
}

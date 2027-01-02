use super::*;
use MarketplaceError as Error;
use openless_values::PageCursor;
use reqwest::{
    RequestBuilder,
    multipart::{Form, Part},
};
use serde::{Deserialize, de::DeserializeOwned};
use std::{collections::BTreeSet, sync::LazyLock};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const PRODUCTION: &str = "https://apic.openless.top";
const JSON_LIMIT: usize = 2 * 1024 * 1024;
const ARCHIVE_LIMIT: usize = 8 * 1024 * 1024;

fn valid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}
pub(super) struct Server {
    base: String,
    trusted: bool,
}
pub(super) type Endpoint =
    LazyLock<Result<Server, Error>, Box<dyn FnOnce() -> Result<Server, Error> + Send + Sync>>;

fn https_base(raw: &str) -> Result<String, Error> {
    let url = reqwest::Url::parse(raw).map_err(|_| Error::InvalidQuery)?;
    if url.scheme() != "https"
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || raw.contains('\\')
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(Error::InvalidQuery);
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

pub(super) fn endpoint(
    configured: impl FnOnce() -> Option<String> + Send + Sync + 'static,
    deployment: Option<&'static str>,
) -> Endpoint {
    LazyLock::new(Box::new(move || {
        let trusted = https_base(deployment.unwrap_or(PRODUCTION))?;
        let value = configured();
        let base = match value.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(raw) => https_base(raw)?,
            None => trusted.clone(),
        };
        Ok(Server {
            trusted: base == trusted || base == PRODUCTION,
            base,
        })
    }))
}

impl Server {
    fn resource(&self, id: &ListingId) -> Result<String, Error> {
        if !valid(&id.0) {
            return Err(Error::InvalidQuery);
        }
        Ok(format!("{}/packs/{}", self.base, id.0))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Summary {
    id: String,
    name: String,
    author_login: String,
    state: Option<String>,
    version: Option<String>,
    description: String,
    tags: Vec<String>,
    like_count: u64,
    download_count: Option<u64>,
    updated_at: String,
}
impl Summary {
    fn listing(self, liked: &BTreeSet<String>) -> Result<MarketplaceListing, Error> {
        if !valid(&self.id) || self.name.trim().is_empty() || self.author_login.trim().is_empty() {
            return Err(Error::InvalidResponse);
        }
        let updated = OffsetDateTime::parse(&self.updated_at, &Rfc3339)
            .map_err(|_| Error::InvalidResponse)?;
        Ok(MarketplaceListing {
            download_count: self.download_count,
            installed: false,
            version: self.version,
            review: self.state.as_deref().map(|state| match state {
                "published" | "approved" => ListingReview::Approved,
                "rejected" => ListingReview::Rejected,
                _ => ListingReview::Pending,
            }),
            liked_by_viewer: liked.contains(&self.id),
            id: ListingId(self.id),
            name: self.name,
            author: MarketplaceAccount {
                id: MarketplaceAccountId(self.author_login.to_ascii_lowercase()),
                username: self.author_login,
            },
            metadata: ListingMetadata {
                summary: self.description,
                tags: self.tags,
            },
            like_count: self.like_count,
            updated_at: WallTimestamp((updated.unix_timestamp_nanos() / 1_000_000) as i64),
        })
    }
}
#[derive(Deserialize)]
struct Detail {
    #[serde(flatten)]
    summary: Summary,
    prompt: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Like {
    like_count: u64,
    already_liked: bool,
}

impl Client {
    /// Read local settings after migration. Only the official service and a
    /// build-pinned deployment can receive the user's GitHub bearer token.
    pub fn with_marketplace_base_url(
        mut self,
        configured: impl FnOnce() -> Option<String> + Send + Sync + 'static,
        deployment: Option<&'static str>,
    ) -> Self {
        self.endpoint = endpoint(configured, deployment);
        self
    }

    fn server(&self) -> Result<&Server, Error> {
        self.endpoint.as_ref().map_err(|e| *e)
    }

    async fn authenticated(
        &self,
        req: RequestBuilder,
        key: &CredentialRef,
    ) -> Result<Zeroizing<Vec<u8>>, Error> {
        if !self.server()?.trusted {
            return Err(Error::PermissionDenied);
        }
        let token = self.token(key).await?;
        let result = self.send(req.bearer_auth(token.as_str()), JSON_LIMIT).await;
        if matches!(result, Err(Error::AuthenticationRequired)) {
            self.rejected(&token).await
        }
        result
    }
    async fn json<T: DeserializeOwned>(
        &self,
        req: RequestBuilder,
        auth: Option<&CredentialRef>,
    ) -> Result<T, Error> {
        let bytes = match auth {
            Some(key) => self.authenticated(req, key).await?,
            None => self.send(req, JSON_LIMIT).await?,
        };
        serde_json::from_slice(&bytes).map_err(|_| Error::InvalidResponse)
    }
    async fn likes(&self, viewer: &CredentialRef) -> Result<BTreeSet<String>, Error> {
        let likes: BTreeSet<String> = self
            .json(
                self.requests
                    .get(format!("{}/me/likes", self.server()?.base)),
                Some(viewer),
            )
            .await?;
        if likes.iter().any(|s| !valid(s)) {
            return Err(Error::InvalidResponse);
        }
        Ok(likes)
    }
    async fn mine(&self, viewer: &CredentialRef) -> Result<Vec<Summary>, Error> {
        self.json(
            self.requests
                .get(format!("{}/me/packs", self.server()?.base)),
            Some(viewer),
        )
        .await
    }
    /// Public listing plus prompt. Installing the downloaded document belongs to knowledge.
    pub async fn detail(&self, id: ListingId) -> Result<(MarketplaceListing, String), Error> {
        let detail: Detail = self
            .json(self.requests.get(self.server()?.resource(&id)?), None)
            .await?;
        if detail.summary.id != id.0 {
            return Err(Error::InvalidResponse);
        }
        Ok((detail.summary.listing(&BTreeSet::new())?, detail.prompt))
    }

    async fn archive(&self, id: ListingId) -> Result<(Vec<u8>, StyleBundle), Error> {
        let req = self
            .requests
            .get(format!("{}/download", self.server()?.resource(&id)?));
        let mut bytes = self.send(req, ARCHIVE_LIMIT).await?;
        let mut bundle = self
            .exchange
            .decode_pack(&bytes)
            .map_err(|_| Error::InvalidStyle)?;
        // The public resource, not an editable ZIP field, identifies the origin.
        bundle.metadata.origin_pack_id = Some(id.0);
        Ok((std::mem::take(&mut *bytes), bundle))
    }

    async fn search(
        &self,
        query: MarketplaceQuery,
        viewer: Option<CredentialRef>,
    ) -> Result<Page<MarketplaceListing>, Error> {
        if query.scope != ListingScope::All && viewer.is_none() {
            return Err(Error::AuthenticationRequired);
        }
        if viewer.as_ref().is_some_and(|v| v != &self.credential) {
            return Err(Error::AuthenticationRequired);
        }
        let offset = query
            .page
            .after
            .map(|v| v.0.parse::<usize>())
            .transpose()
            .map_err(|_| Error::InvalidQuery)?
            .unwrap_or(0);
        let limit = usize::from(query.page.limit.get());
        let end = offset
            .checked_add(limit)
            .filter(|n| *n <= 65535)
            .ok_or(Error::InvalidQuery)?;
        let text = query.search.as_deref().unwrap_or_default().trim();
        if text.len() > 1024 || text.chars().any(char::is_control) {
            return Err(Error::InvalidQuery);
        }
        // The service accepts a result limit but no cursor. Request a wider prefix for later pages.
        let mine = query.scope == ListingScope::PublishedByAccount;
        let mut rows: Vec<Summary> = if mine {
            self.mine(viewer.as_ref().ok_or(Error::AuthenticationRequired)?)
                .await?
        } else {
            let mut req = self.requests.get(format!("{}/packs", self.server()?.base));
            if !text.is_empty() {
                req = req.query(&[("q", text)])
            }
            let sort = match query.sort {
                ListingSort::Popular => "popular",
                ListingSort::Recent => "newest",
            };
            let prefix = if query.scope == ListingScope::Liked {
                end.max(50)
            } else {
                end
            };
            self.json(
                req.query(&[("sort", sort)]).query(&[("limit", prefix)]),
                None,
            )
            .await?
        };
        let likes = match &viewer {
            Some(key) if query.scope != ListingScope::All || self.server()?.trusted => {
                self.likes(key).await?
            }
            _ => BTreeSet::new(),
        };
        if query.scope == ListingScope::Liked {
            let key = viewer.as_ref().ok_or(Error::AuthenticationRequired)?;
            rows.extend(self.mine(key).await?);
            let mut seen = BTreeSet::new();
            rows.retain(|row| likes.contains(&row.id) && seen.insert(row.id.clone()));
        }
        let needle = text.to_lowercase();
        let mut items = rows
            .into_iter()
            .filter(|row| {
                query.scope == ListingScope::All
                    || needle.is_empty()
                    || [&row.name, &row.description, &row.author_login]
                        .into_iter()
                        .chain(&row.tags)
                        .any(|f| f.to_lowercase().contains(&needle))
            })
            .map(|row| row.listing(&likes))
            .collect::<Result<Vec<_>, _>>()?;
        if mine {
            match query.sort {
                ListingSort::Popular => items.sort_by_key(|row| std::cmp::Reverse(row.like_count)),
                ListingSort::Recent => items.sort_by_key(|row| std::cmp::Reverse(row.updated_at.0)),
            }
        }
        let next = (items.len() > end
            || (items.len() == end && query.scope == ListingScope::All && end < 65535))
            .then(|| PageCursor(end.to_string()));
        Ok(Page {
            items: items.into_iter().skip(offset).take(limit).collect(),
            next,
        })
    }
}
impl Marketplace for Client {
    fn browse(
        &self,
        q: MarketplaceQuery,
        viewer: Option<CredentialRef>,
    ) -> BoxFuture<'_, Result<Page<MarketplaceListing>, Error>> {
        Box::pin(self.search(q, viewer))
    }
    fn detail(&self, id: ListingId) -> BoxFuture<'_, Result<(MarketplaceListing, String), Error>> {
        Box::pin(Client::detail(self, id))
    }
    fn download_zip(&self, id: ListingId) -> BoxFuture<'_, Result<Vec<u8>, Error>> {
        Box::pin(async move {
            let (bytes, _) = self.archive(id).await?;
            Ok(bytes)
        })
    }
    fn avatar(&self, login: String) -> BoxFuture<'_, Result<Vec<u8>, Error>> {
        Box::pin(self.public_avatar(login))
    }

    fn download(
        &self,
        id: ListingId,
        _: Option<CredentialRef>,
    ) -> BoxFuture<'_, Result<StyleBundle, Error>> {
        Box::pin(async move {
            let (_, bundle) = self.archive(id).await?;
            Ok(bundle)
        })
    }
    fn set_liked(
        &self,
        id: ListingId,
        liked: bool,
        viewer: CredentialRef,
    ) -> BoxFuture<'_, Result<MarketplaceListing, Error>> {
        Box::pin(async move {
            let url = self.server()?.resource(&id)?;
            if viewer != self.credential {
                return Err(Error::AuthenticationRequired);
            }
            // The service toggles the flag. Serialize the read and toggle and never retry blindly.
            let _lock = self.like.lock().await;
            let (mut listing, _) = self.detail(id.clone()).await?;
            if self.likes(&viewer).await?.contains(&id.0) != liked {
                let result: Like = self
                    .json(self.requests.post(format!("{url}/like")), Some(&viewer))
                    .await?;
                if result.already_liked != liked {
                    return Err(Error::Conflict);
                }
                listing.like_count = result.like_count;
            }
            listing.liked_by_viewer = liked;
            Ok(listing)
        })
    }
    fn publish(
        &self,
        mut style: PublishStyle,
        owner: CredentialRef,
    ) -> BoxFuture<'_, Result<MarketplaceListing, Error>> {
        Box::pin(async move {
            if owner != self.credential {
                return Err(Error::AuthenticationRequired);
            }
            if let Some(id) = &style.listing {
                self.server()?.resource(id)?;
            }
            if !style.metadata.summary.is_empty() {
                style.document.description = style.metadata.summary
            }
            style.style_metadata.tags = style.metadata.tags;
            let archive = self
                .exchange
                .encode_pack(&style.document, &style.style_metadata)
                .map_err(|_| Error::InvalidStyle)?;
            if archive.len() > ARCHIVE_LIMIT {
                return Err(Error::InvalidStyle);
            }
            let part = Part::bytes(archive)
                .file_name("style.zip")
                .mime_str("application/zip")
                .map_err(|_| Error::InvalidStyle)?;
            let mut form = Form::new().part("file", part);
            if let Some(id) = style.listing {
                form = form.text("origin_pack_id", id.0)
            }
            #[derive(Deserialize)]
            struct Upload {
                id: String,
            }
            let uploaded: Upload = self
                .json(
                    self.requests
                        .post(format!("{}/packs", self.server()?.base))
                        .multipart(form),
                    Some(&owner),
                )
                .await?;
            if !valid(&uploaded.id) {
                return Err(Error::InvalidResponse);
            }
            // New submissions can be pending and therefore absent from the public catalog.
            self.mine(&owner)
                .await?
                .into_iter()
                .find(|item| item.id == uploaded.id)
                .ok_or(Error::InvalidResponse)?
                .listing(&BTreeSet::new())
        })
    }
    fn delete(&self, id: ListingId, owner: CredentialRef) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async move {
            self.authenticated(self.requests.delete(self.server()?.resource(&id)?), &owner)
                .await?;
            Ok(())
        })
    }
}

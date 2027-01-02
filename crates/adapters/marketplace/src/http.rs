use super::*;
use MarketplaceError as Error;
use reqwest::{Request, RequestBuilder, header};

pub struct Response {
    pub status: u16,
    pub retry_after: Option<Duration>,
    pub bytes: Vec<u8>,
}

pub trait Http: Send + Sync {
    fn send(&self, request: Request, limit: usize) -> BoxFuture<'_, Result<Response, Error>>;
}

/// Production transport. Authenticated exchanges never follow redirects or retry a POST.
pub fn transport() -> Result<reqwest::Client, Error> {
    reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| Error::ServiceUnavailable)
}
impl Http for reqwest::Client {
    fn send(&self, request: Request, limit: usize) -> BoxFuture<'_, Result<Response, Error>> {
        Box::pin(async move {
            let mut response = self
                .execute(request)
                .await
                .map_err(|_| Error::ServiceUnavailable)?;
            let status = response.status().as_u16();
            let retry_after = response
                .headers()
                .get(header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok()?.parse().ok())
                .map(Duration::from_secs);
            if response
                .content_length()
                .is_some_and(|len| len > limit as u64)
            {
                return Err(Error::InvalidResponse);
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|_| Error::ServiceUnavailable)?
            {
                if chunk.len() > limit - bytes.len() {
                    return Err(Error::InvalidResponse);
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(Response {
                status,
                retry_after,
                bytes,
            })
        })
    }
}
impl Client {
    pub(super) async fn send(
        &self,
        req: RequestBuilder,
        limit: usize,
    ) -> Result<Zeroizing<Vec<u8>>, Error> {
        let request = req
            .header(header::USER_AGENT, "OpenLess")
            .header(header::CACHE_CONTROL, "no-store")
            .build()
            .map_err(|_| Error::InvalidQuery)?;
        let response = self.http.send(request, limit).await?;
        match response.status {
            200..=299 if response.bytes.len() <= limit => Ok(Zeroizing::new(response.bytes)),
            401 => Err(Error::AuthenticationRequired),
            403 => Err(Error::PermissionDenied),
            404 => Err(Error::ListingNotFound),
            409 => Err(Error::Conflict),
            413 | 422 => Err(Error::InvalidStyle),
            429 => Err(Error::RateLimited {
                retry_after: response.retry_after,
            }),
            500..=599 => Err(Error::ServiceUnavailable),
            _ => Err(Error::InvalidResponse),
        }
    }
}

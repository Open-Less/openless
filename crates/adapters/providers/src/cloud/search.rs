use super::*;
use openless_assist_contract::{
    AssistError::{self, SearchUnavailable},
    SearchHit, SearchProvider,
};
use openless_domain_providers::validate_endpoint;

/// Search against a host-configured SearXNG JSON endpoint.
pub struct WebSearch {
    client: Client,
    endpoint: String,
}
impl WebSearch {
    pub fn new(endpoint: String) -> Result<Self, ProviderError> {
        Ok(Self {
            client: client()?,
            endpoint: validate_endpoint(&endpoint)?,
        })
    }
}
impl SearchProvider for WebSearch {
    fn search(&self, query: String) -> BoxFuture<'_, Result<Vec<SearchHit>, AssistError>> {
        Box::pin(async move {
            if query.trim().is_empty() {
                return Err(SearchUnavailable);
            }
            let res = self
                .client
                .get(&self.endpoint)
                .query(&[("q", query.as_str()), ("format", "json")])
                .send()
                .await
                .map_err(|_| SearchUnavailable)?;
            let raw = body(res).await.map_err(|_| SearchUnavailable)?;
            let data: serde_json::Value =
                serde_json::from_slice(&raw).map_err(|_| SearchUnavailable)?;
            Ok(data["results"]
                .as_array()
                .ok_or(SearchUnavailable)?
                .iter()
                .filter_map(|row| {
                    let url = reqwest::Url::parse(row["url"].as_str()?).ok()?;
                    if !matches!(url.scheme(), "https" | "http")
                        || !url.username().is_empty()
                        || url.password().is_some()
                    {
                        return None;
                    }
                    Some(SearchHit {
                        title: row["title"].as_str()?.into(),
                        excerpt: row["content"].as_str().unwrap_or_default().into(),
                        source: url.into(),
                    })
                })
                .take(10)
                .collect())
        })
    }
}

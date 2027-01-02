//! Optional search. Resolve one approved service for each operation and never
//! attach paid credentials to the public or user-specified SearXNG requests.
use super::*;
use openless_assist_contract::{
    AssistError::{self, SearchUnavailable},
    SearchHit, SearchProvider, SearchService, SearchSettings,
};
use openless_credentials_contract::SecretPurpose;
use openless_domain_providers::validate_endpoint;
use serde_json::{Value, json};

pub struct WebSearch {
    client: Client,
    defaults: SearchSettings,
    vault: Option<Arc<dyn CredentialVault>>,
}
impl WebSearch {
    pub fn new(endpoint: String) -> Result<Self, ProviderError> {
        Ok(Self {
            client: client()?,
            defaults: SearchSettings {
                service: SearchService::Searx,
                endpoint: Some(validate_endpoint(&endpoint)?),
                credential: None,
            },
            vault: None,
        })
    }
    pub fn with_vault(vault: Arc<dyn CredentialVault>) -> Result<Self, ProviderError> {
        Ok(Self {
            client: client()?,
            defaults: SearchSettings::default(),
            vault: Some(vault),
        })
    }
    async fn key(
        &self,
        settings: &SearchSettings,
    ) -> Result<zeroize::Zeroizing<Box<[u8]>>, AssistError> {
        let reference = settings.credential.clone().ok_or(SearchUnavailable)?;
        let vault = self.vault.as_ref().ok_or(SearchUnavailable)?;
        if !vault.belongs_to(SecretPurpose::SearchProvider, &reference) {
            return Err(SearchUnavailable);
        }
        let value = vault
            .resolve(reference)
            .await
            .map_err(|_| SearchUnavailable)?;
        Ok(zeroize::Zeroizing::new(value.0))
    }
    async fn run(&self, s: SearchSettings, q: String) -> Result<Vec<SearchHit>, AssistError> {
        use SearchService::*;
        self.validate(&s)?;
        if s.service == Off {
            return Ok(vec![]);
        }
        let q = q.trim();
        if q.is_empty() {
            return Err(SearchUnavailable);
        }
        let endpoint = s.endpoint.as_deref();
        let request = match s.service {
            Free | Hybrid => {
                let free = results(self.free_serp(q, None), Source::FreeSerp);
                let second = results(
                    self.client
                        .post("https://api.keenable.ai/v1/search/public")
                        .header("X-Keenable-Title", "OpenLess")
                        .json(&json!({"query":q,"max_results":5,"snippet_max_length":220})),
                    Source::Json,
                );
                let deepseek = async {
                    if s.service != Hybrid || q.chars().count() > 128 {
                        return Err(SearchUnavailable);
                    }
                    let token = bearer(&self.key(&s).await?).map_err(|_| SearchUnavailable)?;
                    results(
                        self.client
                            .post(endpoint.unwrap_or("https://api.deepseek.com/v1/tools/search"))
                            .header(AUTHORIZATION, token)
                            .json(&json!({"query":q,"count":5,"need_content":false})),
                        Source::Json,
                    )
                    .await
                };
                let (a, b, c) = tokio::join!(free, second, deepseek);
                return combined([a, b, c]);
            }
            FreeSerp => return results(self.free_serp(q, endpoint), Source::FreeSerp).await,
            Searx => self
                .client
                .get(endpoint.ok_or(SearchUnavailable)?)
                .query(&[("q", q), ("format", "json")]),
            Brave => self
                .client
                .get(endpoint.unwrap_or("https://api.search.brave.com/res/v1/web/search"))
                .header(
                    "X-Subscription-Token",
                    sensitive(&self.key(&s).await?).map_err(|_| SearchUnavailable)?,
                )
                .query(&[("q", q), ("count", "5")]),
            Tavily => self
                .client
                .post(endpoint.unwrap_or("https://api.tavily.com/search"))
                .header(
                    AUTHORIZATION,
                    bearer(&self.key(&s).await?).map_err(|_| SearchUnavailable)?,
                )
                .json(&json!({"query":q,"max_results":5,"search_depth":"basic"})),
            Bing => {
                return results(
                    self.client
                        .get(endpoint.unwrap_or("https://www.bing.com/search"))
                        .query(&[("q", q), ("format", "rss")]),
                    Source::Rss,
                )
                .await;
            }
            Off => return Ok(vec![]),
        };
        results(request, Source::Json).await
    }
    fn free_serp(&self, q: &str, endpoint: Option<&str>) -> RequestBuilder {
        self.client
            .get(endpoint.unwrap_or("https://freeserp.ai/api.php"))
            .query(&[("q", q), ("index", "web"), ("size", "5")])
    }
}
impl SearchProvider for WebSearch {
    fn validate(&self, s: &SearchSettings) -> Result<(), AssistError> {
        if s.service == SearchService::Searx && s.endpoint.is_none() {
            return Err(SearchUnavailable);
        }
        if let Some(raw) = &s.endpoint {
            validate_endpoint(raw).map_err(|_| SearchUnavailable)?;
        }
        if !matches!(
            s.service,
            SearchService::Hybrid | SearchService::Tavily | SearchService::Brave
        ) && s.credential.is_some()
        {
            return Err(SearchUnavailable);
        }
        Ok(())
    }
    fn search_with(
        &self,
        settings: SearchSettings,
        query: String,
    ) -> BoxFuture<'_, Result<Vec<SearchHit>, AssistError>> {
        Box::pin(self.run(settings, query))
    }
    fn search(&self, query: String) -> BoxFuture<'_, Result<Vec<SearchHit>, AssistError>> {
        self.search_with(self.defaults.clone(), query)
    }
}

fn combined(
    input: [Result<Vec<SearchHit>, AssistError>; 3],
) -> Result<Vec<SearchHit>, AssistError> {
    let mut hits = Vec::new();
    if input.iter().all(Result::is_err) {
        return Err(SearchUnavailable);
    }
    for result in input.into_iter().flatten().flatten() {
        if !hits
            .iter()
            .any(|hit: &SearchHit| hit.source == result.source)
        {
            hits.push(result)
        }
        if hits.len() == 10 {
            break;
        }
    }
    Ok(hits)
}
enum Source {
    Json,
    FreeSerp,
    Rss,
}
async fn results(request: RequestBuilder, kind: Source) -> Result<Vec<SearchHit>, AssistError> {
    let response = request
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .map_err(|_| SearchUnavailable)?;
    let bytes = body(response).await.map_err(|_| SearchUnavailable)?;
    if matches!(kind, Source::Rss) {
        let xml = std::str::from_utf8(&bytes).map_err(|_| SearchUnavailable)?;
        let document = roxmltree::Document::parse(xml).map_err(|_| SearchUnavailable)?;
        return Ok(document
            .descendants()
            .filter(|n| n.has_tag_name("item"))
            .filter_map(|item| {
                let text = |tag: &str| item.children().find(|n| n.has_tag_name(tag))?.text();
                validated_hit(
                    text("title")?,
                    text("description").unwrap_or_default(),
                    text("link")?,
                )
            })
            .take(10)
            .collect());
    }
    let doc: Value = serde_json::from_slice(&bytes).map_err(|_| SearchUnavailable)?;
    if matches!(kind, Source::FreeSerp) && (doc["ok"] != true || doc["engine_fallback"] == true) {
        return Err(SearchUnavailable);
    }
    let rows = doc["results"]
        .as_array()
        .or_else(|| doc["web"]["results"].as_array())
        .ok_or(SearchUnavailable)?;
    Ok(rows
        .iter()
        .filter_map(|row| {
            let excerpt = ["content", "description", "snippet", "summary"]
                .iter()
                .find_map(|k| row[k].as_str())
                .unwrap_or_default();
            validated_hit(row["title"].as_str()?, excerpt, row["url"].as_str()?)
        })
        .take(10)
        .collect())
}
fn validated_hit(title: &str, excerpt: &str, source: &str) -> Option<SearchHit> {
    let url = reqwest::Url::parse(source).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || title.trim().is_empty()
    {
        return None;
    }
    Some(SearchHit {
        title: title.chars().take(256).collect(),
        excerpt: excerpt.chars().take(2048).collect(),
        source: url.into(),
    })
}

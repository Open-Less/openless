//! Application recognition data fetched from the public catalog API.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};

use crate::app_style_routing::InputApp;
use crate::errors::{BackendError, BackendErrorCode};
/// Host-owned, deterministic supplements, applied to snapshot clones only.
pub trait AppCatalogEnricher: Send + Sync + std::fmt::Debug {
    fn enrich(&self, catalog: &mut AppCatalog);
}
use crate::store::{DocHandle, Scope};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppCatalog {
    pub schema_version: u32,
    pub reviewed_at: String,
    pub categories: Vec<CatalogCategory>,
    pub clients: Vec<CatalogClient>,
    #[serde(flatten)]
    pub details: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogCategory {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub prompt_guidance: String,
    #[serde(flatten)]
    pub details: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogClient {
    pub id: String,
    pub name: String,
    pub role: String,
    pub category: String,
    pub platforms: Vec<String>,
    pub identifiers: ClientIdentifiers,
    #[serde(default)]
    pub canonical_client_id: Option<String>,
    #[serde(default)]
    pub prompt_guidance: String,
    #[serde(flatten)]
    pub details: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ClientIdentifiers {
    pub macos_bundle_ids: Vec<String>,
    pub macos_bundle_prefixes: Vec<String>,
    pub windows_executable_stems: Vec<String>,
    pub installed_web_app_names: Vec<String>,
    pub linux_program_names: Vec<String>,
    pub linux_desktop_ids: Vec<String>,
}

impl CatalogClient {
    fn matches(&self, app: &InputApp) -> bool {
        crate::platform_policy::policy().catalog_matches(self, app)
    }
}

impl AppCatalog {
    pub fn client_for(&self, app: &InputApp) -> Option<&CatalogClient> {
        let matched = self.clients.iter().find(|client| client.matches(app))?;
        matched
            .canonical_client_id
            .as_ref()
            .and_then(|id| self.clients.iter().find(|client| &client.id == id))
            .or(Some(matched))
    }

    fn validate(&self) -> Result<(), BackendError> {
        if self.schema_version != 1 || self.categories.is_empty() {
            return Err(catalog_error("unsupported application catalog"));
        }
        if self.clients.iter().any(|client| {
            !self
                .categories
                .iter()
                .any(|category| category.id == client.category)
                || client
                    .identifiers
                    .macos_bundle_prefixes
                    .iter()
                    .any(String::is_empty)
        }) {
            return Err(catalog_error("invalid application catalog references"));
        }
        Ok(())
    }
}

pub(crate) struct AppCatalogStore {
    doc: Option<DocHandle>,
    base_url: Option<reqwest::Url>,
    enricher: Option<Arc<dyn AppCatalogEnricher>>,
    current: RwLock<AppCatalog>,
    refresh_gate: tokio::sync::Mutex<Option<std::time::Instant>>,
}

pub(crate) struct StartupRefresh {
    stop: Arc<tokio::sync::watch::Sender<bool>>,
}

impl StartupRefresh {
    pub(crate) async fn stop(&self) {
        self.stop.send_replace(true);
        self.stop.closed().await;
    }
}

impl AppCatalogStore {
    #[cfg(test)]
    pub(crate) fn open(data_dir: &Path, base_url: Option<reqwest::Url>) -> Self {
        Self::open_with_enricher(data_dir, base_url, None)
    }

    pub(crate) fn open_with_enricher(
        data_dir: &Path,
        base_url: Option<reqwest::Url>,
        enricher: Option<Arc<dyn AppCatalogEnricher>>,
    ) -> Self {
        let doc = DocHandle::open(
            &Scope::data_dir(data_dir.to_path_buf()),
            "input-app-catalog-cache.json",
        );
        let catalog = doc
            .load_object::<AppCatalog>()
            .ok()
            .filter(|catalog| catalog.validate().is_ok())
            .unwrap_or_default();
        Self {
            doc: Some(doc),
            base_url,
            enricher,
            current: RwLock::new(catalog),
            refresh_gate: tokio::sync::Mutex::new(None),
        }
    }

    pub(crate) fn in_memory_with_enricher(enricher: Option<Arc<dyn AppCatalogEnricher>>) -> Self {
        Self {
            doc: None,
            base_url: None,
            enricher,
            current: RwLock::new(AppCatalog::default()),
            refresh_gate: tokio::sync::Mutex::new(None),
        }
    }

    pub(crate) fn snapshot(&self) -> AppCatalog {
        let mut catalog = self.current.read().unwrap().clone();
        if let Some(enricher) = &self.enricher { enricher.enrich(&mut catalog); }
        catalog
    }

    pub(crate) fn seed(&self, bytes: &[u8]) -> Result<(), BackendError> {
        if !self.current.read().unwrap().categories.is_empty() {
            return Ok(());
        }
        let bundled: AppCatalog = serde_json::from_slice(bytes)
            .map_err(|_| catalog_error("invalid bundled application catalog"))?;
        bundled.validate()?;
        let mut current = self.current.write().unwrap();
        if current.categories.is_empty() {
            *current = bundled;
        }
        Ok(())
    }

    pub(crate) fn refresh_on_start(
        self: &Arc<Self>,
        tasks: &dyn crate::config::TaskSpawner,
    ) -> Option<StartupRefresh> {
        self.base_url.as_ref()?;
        let stop = Arc::new(tokio::sync::watch::Sender::new(false));
        let signal = Arc::downgrade(&stop);
        let catalog = Arc::downgrade(self);
        tasks.spawn(Box::pin(async move {
            // Queued work owns no database handles. Subscribe before acquiring
            // the store so shutdown only waits for workers that can use it.
            let Some(mut stopped) = signal.upgrade().map(|sender| sender.subscribe()) else {
                return;
            };
            if *stopped.borrow() {
                return;
            }
            let Some(store) = catalog.upgrade() else {
                return;
            };
            tokio::select! {
                biased;
                _ = stopped.changed() => {}
                result = store.refresh() => {
                    if let Err(error) = result {
                        log::debug!("application catalog refresh unavailable: {error}");
                    }
                }
            }
            // The receiver closing acknowledges that the store is released.
            drop(store);
        }));
        Some(StartupRefresh { stop })
    }

    pub(crate) async fn refresh(&self) -> Result<AppCatalog, BackendError> {
        let requested = std::time::Instant::now();
        let mut refreshed = self.refresh_gate.lock().await;
        if refreshed.is_some_and(|at| at >= requested) {
            return Ok(self.snapshot());
        }
        let base = self
            .base_url
            .as_ref()
            .ok_or_else(|| catalog_error("application catalog API unavailable"))?;
        let url = base
            .join("v1/app-catalog")
            .map_err(|_| catalog_error("invalid application catalog URL"))?;
        let mut response = crate::net::credential_http_for_url(base.as_str())
            .get(url)
            .timeout(std::time::Duration::from_secs(15))
            .send()
            .await
            .map_err(|_| catalog_error("application catalog download failed"))?
            .error_for_status()
            .map_err(|_| catalog_error("application catalog API unavailable"))?;
        const LIMIT: usize = 2 * 1024 * 1024;
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| catalog_error("application catalog download failed"))?
        {
            if chunk.len() > LIMIT - bytes.len() {
                return Err(catalog_error("application catalog exceeds size limit"));
            }
            bytes.extend_from_slice(&chunk);
        }
        let catalog: AppCatalog = serde_json::from_slice(&bytes)
            .map_err(|_| catalog_error("invalid application catalog response"))?;
        catalog.validate()?;
        if let Some(doc) = &self.doc {
            doc.write_object(&catalog)?;
        }
        *self.current.write().unwrap() = catalog;
        *refreshed = Some(std::time::Instant::now());
        Ok(self.snapshot())
    }
}

fn catalog_error(message: &str) -> BackendError {
    BackendError::new(BackendErrorCode::Provider, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[derive(Debug)]
    struct TestEnricher;
    impl AppCatalogEnricher for TestEnricher {
        fn enrich(&self, catalog: &mut AppCatalog) {
            catalog.reviewed_at.push_str("-host");
        }
    }

    #[test]
    fn enrichment_is_explicit_and_never_mutates_the_authoritative_catalog() {
        let plain = AppCatalogStore::in_memory_with_enricher(None);
        assert_eq!(plain.snapshot(), AppCatalog::default());
        let supplemented = AppCatalogStore::in_memory_with_enricher(Some(Arc::new(TestEnricher)));
        assert_eq!(supplemented.snapshot().reviewed_at, "-host");
        assert_eq!(supplemented.snapshot().reviewed_at, "-host");
        assert_eq!(*supplemented.current.read().unwrap(), AppCatalog::default());
        assert_eq!(plain.snapshot(), AppCatalog::default());
    }

    #[test]
    fn canonical_identity_uses_one_client_even_when_an_alias_matches_first() {
        let mut catalog: AppCatalog =
            serde_json::from_str(include_str!("../tests/fixtures/app-catalog.json")).unwrap();
        let mut alias = catalog.clients[0].clone();
        alias.id = "old-editor-name".into();
        alias.canonical_client_id = Some("vscode".into());
        catalog.clients.insert(0, alias);
        let app = InputApp::macos("com.microsoft.VSCode", Some("Renamed application")).unwrap();
        assert_eq!(catalog.client_for(&app).unwrap().id, "vscode");
    }

    #[tokio::test]
    async fn api_catalog_updates_recognition_and_keeps_the_last_good_cache_offline() {
        let directory =
            std::env::temp_dir().join(format!("openless-catalog-{}", uuid::Uuid::new_v4()));
        crate::fs_ops::create_dir_all(&directory).unwrap();
        let original = include_str!("../tests/fixtures/app-catalog.json");
        crate::fs_ops::write(directory.join("input-app-catalog-cache.json"), original).unwrap();
        let mut changed: serde_json::Value = serde_json::from_str(original).unwrap();
        changed["clients"][0]["category"] = serde_json::json!("office");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base =
            reqwest::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0_u8; 4096];
            let count = socket.read(&mut request).await.unwrap();
            assert!(std::str::from_utf8(&request[..count])
                .unwrap()
                .starts_with("GET /v1/app-catalog HTTP/1.1"));
            let body = changed.to_string();
            let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            socket.write_all(reply.as_bytes()).await.unwrap();
            socket.shutdown().await.unwrap();
        });
        let store = AppCatalogStore::open_with_enricher(&directory, Some(base), Some(Arc::new(TestEnricher)));
        let app = InputApp::macos("com.microsoft.VSCode", Some("Any display name")).unwrap();
        assert_eq!(
            store.snapshot().client_for(&app).unwrap().category,
            "coding"
        );
        let refreshed = store.refresh().await.unwrap();
        assert!(refreshed.reviewed_at.ends_with("-host"));
        let cached: AppCatalog = serde_json::from_slice(&crate::store::debug_document_bytes(&directory, "input-app-catalog-cache.json").unwrap()).unwrap();
        assert!(!cached.reviewed_at.ends_with("-host"));
        server.await.unwrap();
        assert_eq!(
            store.snapshot().client_for(&app).unwrap().category,
            "office"
        );
        assert!(store.refresh().await.is_err());
        drop(store);
        let reopened = AppCatalogStore::open(&directory, None);
        let supplemented = AppCatalogStore::open_with_enricher(&directory, None, Some(Arc::new(TestEnricher)));
        assert_eq!(supplemented.snapshot().reviewed_at, format!("{}-host", reopened.snapshot().reviewed_at));
        assert_eq!(
            reopened.snapshot().client_for(&app).unwrap().category,
            "office"
        );
        assert!(reopened
            .snapshot()
            .client_for(
                &InputApp::macos("org.example.unknown", Some("Visual Studio Code")).unwrap()
            )
            .is_none());
        drop((reopened, supplemented));
        crate::fs_ops::remove_dir_all(directory).unwrap();
    }
}

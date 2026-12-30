//! Web search settings preserve unknown fields and compare the exact stored credential on save.

use super::{SearchProvider, WebSearchConfig, CONFIG_ACCOUNT};
use crate::{credential_accounts::credential_key, BackendError, OpenLessBackend, SecretValue};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct Document {
    #[serde(flatten)]
    active: WebSearchConfig,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchField {
    ApiKey,
    Endpoint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchError {
    MissingApiKey,
    InvalidEndpoint,
    SaveFailed,
    Conflict,
    ConflictUnreadable,
}

impl SearchError {
    pub fn is_conflict(self) -> bool {
        matches!(self, Self::Conflict | Self::ConflictUnreadable)
    }
}

impl SearchProvider {
    pub const OPTIONS: [Self; 8] = [
        Self::Free,
        Self::Hybrid,
        Self::FreeSerp,
        Self::Bing,
        Self::Tavily,
        Self::Brave,
        Self::Searxng,
        Self::Off,
    ];

    fn as_key(self) -> String {
        // The keys in providerConfigs are the serialized identifiers.
        json!(self)
            .as_str()
            .expect("unit provider variant")
            .to_owned()
    }
}

#[derive(Clone, Default, PartialEq)]
pub struct SearchRead(Option<SecretValue>);

impl SearchRead {
    pub fn edit(self) -> Option<SearchDraft> {
        let document: Document = match self.0.as_ref() {
            Some(raw) if !raw.expose_secret().trim().is_empty() => {
                let value: Value = serde_json::from_str(raw.expose_secret()).ok()?;
                if !value.is_object()
                    || !(value["providerConfigs"].is_null() || value["providerConfigs"].is_object())
                {
                    return None;
                }
                serde_json::from_value(value).ok()?
            }
            _ => Document::default(),
        };
        Some(SearchDraft {
            original: self,
            baseline: document.clone(),
            document,
            pending_remote: None,
        })
    }
}

pub struct SearchDraft {
    original: SearchRead,
    baseline: Document,
    document: Document,
    pending_remote: Option<Box<SearchDraft>>,
}

pub struct SearchWrite {
    original: SearchRead,
    next: SecretValue,
}

pub enum SearchSave {
    Saved(SearchRead),
    Conflict(SearchRead),
}

impl SearchDraft {
    pub fn provider(&self) -> SearchProvider {
        match self.document.active.provider {
            SearchProvider::Auto => SearchProvider::Free,
            provider => provider,
        }
    }

    pub fn field(&self) -> Option<SearchField> {
        match self.provider() {
            SearchProvider::Tavily | SearchProvider::Brave | SearchProvider::Hybrid => {
                Some(SearchField::ApiKey)
            }
            SearchProvider::Searxng => Some(SearchField::Endpoint),
            _ => None,
        }
    }

    pub fn value(&self) -> &str {
        match self.field() {
            Some(SearchField::ApiKey) => &self.document.active.api_key,
            Some(SearchField::Endpoint) => &self.document.active.endpoint,
            None => "",
        }
    }

    fn with_input(&self, input: Option<&str>) -> Document {
        let mut candidate = self.document.clone();
        if let Some(value) = input.map(str::trim) {
            match self.field() {
                Some(SearchField::ApiKey) => candidate.active.api_key = value.to_owned(),
                Some(SearchField::Endpoint) => candidate.active.endpoint = value.to_owned(),
                None => {}
            }
        }
        candidate
    }

    pub fn dirty(&self, input: Option<&str>) -> bool {
        self.with_input(input) != self.baseline
    }

    pub fn switch(&mut self, provider: SearchProvider, input: Option<&str>) {
        if provider == self.provider() {
            return;
        }
        self.document = self.with_input(input);
        let old = self.provider().as_key();
        let active = &mut self.document.active;
        let configs = self
            .document
            .extra
            .entry("providerConfigs")
            .or_insert(Value::Null);
        configs[old] = json!({"apiKey":active.api_key, "endpoint":active.endpoint});
        let next = &configs[provider.as_key()];
        active.provider = provider;
        active.api_key = next["apiKey"].as_str().unwrap_or_default().to_owned();
        active.endpoint = next["endpoint"].as_str().unwrap_or_default().to_owned();
    }

    pub fn reconcile(&mut self, latest: SearchRead, dirty: bool) -> Result<bool, SearchError> {
        self.pending_remote = None;
        if self.original == latest {
            return Ok(false);
        }
        let fresh = latest.edit().ok_or(SearchError::ConflictUnreadable)?;
        if dirty {
            self.pending_remote = Some(Box::new(fresh));
            return Err(SearchError::Conflict);
        }
        *self = fresh;
        Ok(true)
    }

    pub fn can_discard(&self) -> bool {
        self.pending_remote.is_some()
    }

    pub fn discard(&mut self) -> bool {
        let Some(latest) = self.pending_remote.take() else {
            return false;
        };
        *self = *latest;
        true
    }

    pub fn prepare(&mut self, input: Option<&str>) -> Result<SearchWrite, SearchError> {
        self.document = self.with_input(input);
        match self.field() {
            Some(SearchField::ApiKey) if self.value().trim().is_empty() => {
                return Err(SearchError::MissingApiKey)
            }
            Some(SearchField::Endpoint)
                if !url::Url::parse(self.value()).is_ok_and(|url| {
                    matches!(url.scheme(), "https" | "http")
                        && url.host_str().is_some()
                        && url.username().is_empty()
                        && url.password().is_none()
                }) =>
            {
                return Err(SearchError::InvalidEndpoint)
            }
            _ => {}
        }
        Ok(SearchWrite {
            original: self.original.clone(),
            next: SecretValue::new(
                serde_json::to_string(&self.document).map_err(|_| SearchError::SaveFailed)?,
            ),
        })
    }

    pub fn finish(&mut self, outcome: SearchSave) -> Result<(), SearchError> {
        match outcome {
            SearchSave::Saved(value) => {
                self.original = value;
                self.baseline = self.document.clone();
                self.pending_remote = None;
                Ok(())
            }
            SearchSave::Conflict(latest) => self.reconcile(latest, true).map(|_| ()),
        }
    }
}

impl OpenLessBackend {
    pub async fn read_search_settings(&self) -> Result<SearchRead, BackendError> {
        self.read_credential(credential_key(CONFIG_ACCOUNT, None)?)
            .await
            .map(SearchRead)
    }

    pub async fn save_search_settings(
        &self,
        write: SearchWrite,
    ) -> Result<SearchSave, BackendError> {
        let current = self.read_search_settings().await?;
        if current != write.original {
            return Ok(SearchSave::Conflict(current));
        }
        self.set_credential(credential_key(CONFIG_ACCOUNT, None)?, write.next.clone())
            .await?;
        Ok(SearchSave::Saved(SearchRead(Some(write.next))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(provider: &str, value: &str) -> SearchRead {
        SearchRead(Some(SecretValue::new(
            json!({"provider": provider,"apiKey":value,"endpoint":"","opaque": {"revision": 3}})
                .to_string(),
        )))
    }

    #[test]
    fn sync_conflict_retains_local_until_explicit_discard_without_refetch() {
        let mut draft = read("tavily", "old").edit().unwrap();
        draft.prepare(Some(" local ")).unwrap();
        assert!(draft.dirty(None));
        let remote = read("brave", "remote");
        assert_eq!(
            draft.reconcile(remote.clone(), true),
            Err(SearchError::Conflict)
        );
        assert!(draft.can_discard());
        assert_eq!(draft.value(), "local");
        assert!(draft.discard());
        assert_eq!(draft.provider(), SearchProvider::Brave);
        assert_eq!(draft.value(), "remote");
        assert!(!draft.dirty(None));
        assert!(!draft.discard());
        assert_eq!(draft.reconcile(remote, false), Ok(false));
    }

    #[test]
    fn unreadable_external_config_preserves_local_without_discard_target() {
        let mut draft = read("tavily", "old").edit().unwrap();
        assert_eq!(
            draft.reconcile(SearchRead(Some(SecretValue::new("{bad"))), false),
            Err(SearchError::ConflictUnreadable)
        );
        assert_eq!(draft.value(), "old");
        assert!(!draft.discard());
        assert!(
            SearchRead(Some(SecretValue::new(r#"{"providerConfigs":[]}"#)))
                .edit()
                .is_none()
        );
    }

    #[test]
    fn switching_keeps_per_provider_values_extensions_and_legacy_aliases() {
        let mut draft = read("auto", "").edit().unwrap();
        assert_eq!(draft.provider(), SearchProvider::Free);
        draft.switch(SearchProvider::Tavily, None);
        assert!(matches!(
            draft.prepare(Some("  ")),
            Err(SearchError::MissingApiKey)
        ));
        draft.switch(SearchProvider::Searxng, Some(" first "));
        for bad in ["file:///path", "https://user:pass@search.test", "bad"] {
            assert!(matches!(
                draft.prepare(Some(bad)),
                Err(SearchError::InvalidEndpoint)
            ));
        }
        draft.switch(SearchProvider::Tavily, Some("https://search.test"));
        assert_eq!(draft.value(), "first");
        let write = draft.prepare(None).unwrap();
        let document: Value = serde_json::from_str(write.next.expose_secret()).unwrap();
        assert_eq!(document["opaque"]["revision"], 3);
        assert_eq!(
            document["providerConfigs"]["searxng"]["endpoint"],
            "https://search.test"
        );
        assert_eq!(document["provider"], "tavily");
        draft.switch(SearchProvider::Searxng, None);
        assert_eq!(draft.value(), "https://search.test");
    }

    #[tokio::test]
    async fn stale_save_never_overwrites_a_changed_provider() {
        let dir = crate::testing::TestDataDir::new("web-search-editor");
        let mut deps = crate::BackendDependencies::unsupported();
        deps.credential_store = std::sync::Arc::new(crate::InMemoryCredentialStore::default());
        let core = OpenLessBackend::new(
            crate::BackendConfig {
                data_dir: dir.path().into(),
                ..Default::default()
            },
            deps,
        )
        .unwrap();
        let snapshot = core.read_search_settings().await.unwrap();
        let mut first = snapshot.clone().edit().unwrap();
        let mut second = snapshot.edit().unwrap();
        first.switch(SearchProvider::Tavily, None);
        second.switch(SearchProvider::Brave, None);
        let stale = second.prepare(Some("local")).unwrap();
        let current = first.prepare(Some("stored")).unwrap();
        first
            .finish(core.save_search_settings(current).await.unwrap())
            .unwrap();
        assert!(!first.dirty(None));
        assert_eq!(
            second.finish(core.save_search_settings(stale).await.unwrap()),
            Err(SearchError::Conflict)
        );
        assert_eq!(second.value(), "local");
        assert!(second.discard());
        assert_eq!(second.provider(), SearchProvider::Tavily);
        assert_eq!(second.value(), "stored");
        let stored = core.read_search_settings().await.unwrap().edit().unwrap();
        assert_eq!(stored.provider(), SearchProvider::Tavily);
    }
}

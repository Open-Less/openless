//! Personalization policies over one revisioned knowledge snapshot.
mod archive;
mod icon;
pub use icon::{MAX_ICON_BYTES, import_icon, valid_icon};
pub mod expression;
mod import;
pub use import::{ICON_IMPORT_LIMIT, STYLE_IMPORT_LIMIT, VOCABULARY_IMPORT_LIMIT};
mod learning;
mod routing;
pub use archive::StyleArchive;
pub use learning::{Review, active_terms, correct, glossary};
use openless_knowledge_contract::*;
use openless_values::*;
pub use routing::{route, route_for};

#[derive(Debug, PartialEq, Eq)]
pub enum LibraryError {
    Store(KnowledgeStoreError),
    Archive(StyleExchangeError),
}
impl From<KnowledgeStoreError> for LibraryError {
    fn from(e: KnowledgeStoreError) -> Self {
        Self::Store(e)
    }
}
impl From<StyleExchangeError> for LibraryError {
    fn from(e: StyleExchangeError) -> Self {
        Self::Archive(e)
    }
}
type State = Result<KnowledgeState, LibraryError>;
pub struct Library<'a> {
    store: &'a dyn KnowledgeStore,
    max_phrase: usize,
    offer_ids: Option<[SuggestionId; 2]>,
}

fn next_id(ids: impl Iterator<Item = u64>) -> Result<u64, KnowledgeStoreError> {
    ids.max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or(KnowledgeStoreError::InvalidChange)
}

impl<'a> Library<'a> {
    pub fn new(store: &'a dyn KnowledgeStore) -> Self {
        Self {
            store,
            max_phrase: 48,
            offer_ids: None,
        }
    }
    /// A passive edit can offer one correction and one vocabulary entry.
    /// Both receive fresh identities even when the text repeats exactly.
    pub fn with_offer_ids(mut self, ids: [SuggestionId; 2]) -> Self {
        self.offer_ids = Some(ids);
        self
    }
    pub fn phrase_limit(mut self, limit: u32) -> Self {
        self.max_phrase = limit as usize;
        self
    }

    async fn snapshot(&self, revision: Revision) -> State {
        let s = self.store.load().await?;
        if revision != s.revision {
            return Err(KnowledgeStoreError::Conflict {
                current: s.revision,
            }
            .into());
        }
        Ok(s)
    }

    /// Seed the shipped prompts once. Fill missing catalog entries on upgrade
    /// without replacing user overrides or reassigning removed applications.
    pub async fn seed(&self, revision: Revision, catalog: &LibraryCatalog) -> State {
        use KnowledgeChange::*;
        let state = self.snapshot(revision).await?;
        let mut changes = Vec::new();
        let fresh = state.styles.is_empty();
        if fresh {
            for (key, bundle) in [
                ("builtin.raw", &catalog.raw),
                ("builtin.light", &catalog.light),
                ("builtin.structured", &catalog.structured),
                ("builtin.formal", &catalog.formal),
                ("openless.intent-reconstruction", &catalog.intent),
            ] {
                changes.push(SaveStyle(StylePack {
                    metadata: bundle.metadata.clone().into(),
                    builtin: true,
                    id: builtin_id(key).unwrap(),
                    document: bundle.document.clone(),
                }));
            }
            changes.push(SelectStyle(builtin_id("builtin.structured")));
            if state.revision == Revision(0)
                && state.vocabulary.is_empty()
                && state.vocabulary_presets.is_empty()
            {
                import::seed_presets(&mut changes, &catalog.presets);
            }
        }
        for (group, key) in [
            ("coding", "openless.intent-reconstruction"),
            ("chat", "builtin.light"),
            ("email", "builtin.formal"),
            ("writing", "builtin.formal"),
            ("office", "builtin.formal"),
            ("browser", "builtin.light"),
        ] {
            if !state.categories.iter().any(|c| c.id == group) {
                let style = builtin_id(key)
                    .filter(|id| fresh || state.styles.iter().any(|p| p.id == *id && p.builtin));
                changes.push(SaveCategory(RoutingCategory {
                    id: group.into(),
                    name: group.into(),
                    style,
                }));
            }
        }
        for row in &catalog.applications {
            if state.unassigned.contains(&row.application)
                || state
                    .memberships
                    .iter()
                    .any(|(id, _)| id == &row.application)
            {
                continue;
            }
            let legacy = ApplicationId(format!("catalog:{}", row.catalog_id));
            if state.unassigned.contains(&legacy) {
                continue;
            }
            let category = state
                .memberships
                .iter()
                .find(|(id, _)| id == &legacy)
                .map_or_else(|| row.category.clone(), |(_, group)| group.clone());
            changes.push(SetMembership {
                application: row.application.clone(),
                category: Some(category),
            });
        }
        self.commit(
            state,
            KnowledgeCommit {
                expected_revision: revision,
                changes,
            },
        )
        .await
    }
    pub async fn import(&self, revision: Revision, bytes: &[u8]) -> State {
        self.import_bundle(revision, StyleArchive.decode_pack(bytes)?)
            .await
    }
    pub async fn import_document(&self, revision: Revision, document: StyleDocument) -> State {
        self.import_bundle(
            revision,
            StyleBundle {
                document,
                metadata: Default::default(),
            },
        )
        .await
    }
    pub async fn import_bundle(&self, revision: Revision, bundle: StyleBundle) -> State {
        let StyleBundle { document, metadata } = bundle;
        let s = self.snapshot(revision).await?;
        let id = StyleId(next_id(s.styles.iter().map(|p| p.id.0))?);
        self.commit(
            s,
            KnowledgeCommit {
                expected_revision: revision,
                changes: vec![KnowledgeChange::SaveStyle(StylePack {
                    metadata: metadata.into(),
                    id,
                    document,
                    builtin: false,
                })],
            },
        )
        .await
    }
    pub async fn export(&self, id: StyleId) -> Result<Vec<u8>, LibraryError> {
        let s = self.store.load().await?;
        let pack = s
            .styles
            .iter()
            .find(|p| p.id == id)
            .ok_or(KnowledgeStoreError::NotFound)?;
        Ok(StyleArchive.encode_pack(&pack.document, &pack.metadata)?)
    }
    pub async fn cycle(&self, revision: Revision) -> State {
        let s = self.snapshot(revision).await?;
        let index = s
            .styles
            .iter()
            .position(|p| Some(p.id) == s.active_style)
            .map_or(0, |i| i + 1);
        let next = s
            .styles
            .get(index)
            .or_else(|| s.styles.first())
            .map(|p| p.id)
            .ok_or(KnowledgeStoreError::NotFound)?;
        self.commit(
            s,
            KnowledgeCommit {
                expected_revision: revision,
                changes: vec![KnowledgeChange::SelectStyle(Some(next))],
            },
        )
        .await
    }
    /// Remove stale references together with their owner, unless explicitly reassigned.
    pub async fn update(&self, request: KnowledgeCommit) -> State {
        let s = self.snapshot(request.expected_revision).await?;
        for change in &request.changes {
            let id = match change {
                KnowledgeChange::SaveStyle(style) if style.builtin => {
                    return Err(KnowledgeStoreError::InvalidChange.into());
                }
                KnowledgeChange::SaveStyle(style) => style.id,
                KnowledgeChange::DeleteStyle(id) => *id,
                _ => continue,
            };
            if s.styles.iter().any(|style| style.id == id && style.builtin) {
                return Err(KnowledgeStoreError::InvalidChange.into());
            }
        }
        self.commit(s, request).await
    }
    async fn commit(&self, s: KnowledgeState, mut request: KnowledgeCommit) -> State {
        use KnowledgeChange::*;
        if request.changes.is_empty() {
            return Ok(s);
        }
        let style_exists = |id| {
            !request.changes.contains(&DeleteStyle(id))
                && (s.styles.iter().any(|p| p.id == id)
                    || request
                        .changes
                        .iter()
                        .any(|v| matches!(v,SaveStyle(p) if p.id==id)))
        };
        let mut extra = Vec::new();
        for change in &request.changes {
            let invalid = match change {
                SetStyleIcon { style, png } => {
                    !s.styles.iter().any(|p| p.id == *style)
                        || png.as_ref().is_some_and(|b| !valid_icon(b))
                }
                SaveStyle(pack) => {
                    pack.metadata
                        .icon_png
                        .as_ref()
                        .is_some_and(|b| !valid_icon(b))
                        || pack.metadata.example_titles.len() > pack.document.examples.len()
                        || pack.document.name.trim().is_empty()
                        || pack.document.instruction.trim().is_empty()
                }
                SaveCategory(c) => {
                    c.id.trim().is_empty()
                        || c.name.trim().is_empty()
                        || c.style.is_some_and(|id| !style_exists(id))
                }
                SetMembership {
                    application,
                    category,
                } => {
                    application.0.trim().is_empty()
                        || category.as_ref().is_some_and(|id| {
                            (!s.categories.iter().any(|c| &c.id == id)
                                && !request
                                    .changes
                                    .iter()
                                    .any(|v| matches!(v,SaveCategory(c) if &c.id==id)))
                                || request.changes.contains(&DeleteCategory(id.clone()))
                        })
                }
                DeleteCategory(id) => {
                    for (app, owner) in &s.memberships {
                        if owner == id
                            && !request.changes.iter().any(
                                |v| matches!(v,SetMembership{application,..} if application==app),
                            )
                        {
                            extra.push(SetMembership {
                                application: app.clone(),
                                category: None,
                            });
                        }
                    }
                    false
                }
                SaveRoutingRule(rule) => {
                    !style_exists(rule.style) || !routing::valid(&rule.destination)
                }
                SaveVocabulary(v) => v.term.trim().is_empty(),
                SaveVocabularyPreset(p) => p.name.trim().is_empty(),
                SaveCorrection(c) => {
                    c.original.trim().is_empty()
                        || c.replacement.trim().is_empty()
                        || c.original == c.replacement
                        || (c.is_regex && learning::pattern(&c.original).is_none())
                }
                DeleteStyle(id) => {
                    for category in &s.categories {
                        if category.style == Some(*id)
                            && !request.changes.iter().any(|v| match v {
                                SaveCategory(c) => c.id == category.id,
                                DeleteCategory(id) => *id == category.id,
                                _ => false,
                            })
                        {
                            extra.push(SaveCategory(RoutingCategory {
                                style: None,
                                ..category.clone()
                            }));
                        }
                    }
                    if s.selection_style == Some(*id)
                        && !request
                            .changes
                            .iter()
                            .any(|v| matches!(v, SelectSelectionStyle(_)))
                    {
                        extra.push(SelectSelectionStyle(None));
                    }
                    if s.active_style == Some(*id)
                        && !request.changes.iter().any(|v| matches!(v, SelectStyle(_)))
                    {
                        extra.push(SelectStyle(None));
                    }
                    for rule in s.routing_rules.iter().filter(|r| r.style == *id) {
                        if !request.changes.iter().any(|v| match v {
                            SaveRoutingRule(r) => r.id == rule.id,
                            DeleteRoutingRule(i) => *i == rule.id,
                            _ => false,
                        }) {
                            extra.push(DeleteRoutingRule(rule.id));
                        }
                    }
                    false
                }
                _ => false,
            };
            if invalid {
                return Err(KnowledgeStoreError::InvalidChange.into());
            }
        }
        for mut preset in s.vocabulary_presets {
            if request.changes.iter().any(|v| match v {
                SaveVocabularyPreset(p) => p.id == preset.id,
                DeleteVocabularyPreset(i) => *i == preset.id,
                _ => false,
            }) {
                continue;
            }
            let size = preset.entries.len();
            preset
                .entries
                .retain(|id| !request.changes.contains(&DeleteVocabulary(*id)));
            if preset.entries.len() != size {
                extra.push(SaveVocabularyPreset(preset));
            }
        }
        extra.append(&mut request.changes);
        request.changes = extra;
        Ok(self.store.commit(request).await?)
    }
}

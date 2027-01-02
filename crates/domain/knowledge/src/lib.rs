//! Personalization policies over one revisioned knowledge snapshot.
mod archive;
mod learning;
mod routing;
pub use archive::StyleArchive;
pub use learning::{Review, active_terms, correct};
use openless_knowledge_contract::*;
use openless_values::*;
pub use routing::route;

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
pub struct Library<'a>(&'a dyn KnowledgeStore);

fn next_id(ids: impl Iterator<Item = u64>) -> Result<u64, KnowledgeStoreError> {
    ids.max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or(KnowledgeStoreError::InvalidChange)
}

impl<'a> Library<'a> {
    pub fn new(store: &'a dyn KnowledgeStore) -> Self {
        Self(store)
    }

    async fn snapshot(&self, revision: Revision) -> State {
        let s = self.0.load().await?;
        if revision != s.revision {
            return Err(KnowledgeStoreError::Conflict {
                current: s.revision,
            }
            .into());
        }
        Ok(s)
    }

    /// Bootstrap only an empty library. Subsequent starts preserve customizations.
    pub async fn seed(&self, revision: Revision) -> State {
        let s = self.snapshot(revision).await?;
        if !s.styles.is_empty() {
            return Ok(s);
        }
        let builtins = [
            (
                "Raw",
                "Transcribe verbatim, preserving the speaker's wording.",
            ),
            (
                "Light",
                "Remove filler words and repair punctuation. Keep the speaker's tone.",
            ),
            (
                "Structured",
                "Organize the transcript into short sections and lists without losing details.",
            ),
            (
                "Formal",
                "Write clear, formal prose. Preserve names, facts and intent.",
            ),
            (
                "Intent reconstruction",
                "Turn the spoken request into a precise instruction. Preserve constraints and do not execute the request.",
            ),
        ];
        let mut changes: Vec<_> = builtins
            .into_iter()
            .enumerate()
            .map(|(i, (name, instruction))| {
                KnowledgeChange::SaveStyle(StylePack {
                    id: StyleId(i as u64 + 1),
                    document: StyleDocument {
                        name: name.into(),
                        description: String::new(),
                        instruction: instruction.into(),
                        examples: Vec::new(),
                        output_language: None,
                    },
                })
            })
            .collect();
        changes.push(KnowledgeChange::SelectStyle(Some(StyleId(2))));
        self.commit(
            s,
            KnowledgeCommit {
                expected_revision: revision,
                changes,
            },
        )
        .await
    }
    pub async fn import(&self, revision: Revision, bytes: &[u8]) -> State {
        self.import_document(revision, StyleArchive.decode(bytes)?)
            .await
    }
    pub async fn import_document(&self, revision: Revision, document: StyleDocument) -> State {
        let s = self.snapshot(revision).await?;
        let id = StyleId(next_id(s.styles.iter().map(|p| p.id.0))?);
        self.commit(
            s,
            KnowledgeCommit {
                expected_revision: revision,
                changes: vec![KnowledgeChange::SaveStyle(StylePack { id, document })],
            },
        )
        .await
    }
    pub async fn export(&self, id: StyleId) -> Result<Vec<u8>, LibraryError> {
        let s = self.0.load().await?;
        let pack = s
            .styles
            .iter()
            .find(|p| p.id == id)
            .ok_or(KnowledgeStoreError::NotFound)?;
        Ok(StyleArchive.encode(&pack.document)?)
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
        self.commit(s, request).await
    }
    async fn commit(&self, s: KnowledgeState, mut request: KnowledgeCommit) -> State {
        use KnowledgeChange::*;
        if request.changes.is_empty() {
            return Ok(s);
        }
        let mut extra = Vec::new();
        for change in &request.changes {
            let invalid = match change {
                SaveStyle(pack) => {
                    pack.document.name.trim().is_empty()
                        || pack.document.instruction.trim().is_empty()
                }
                SaveRoutingRule(rule) => !routing::valid(&rule.destination),
                SaveVocabulary(v) => v.term.trim().is_empty(),
                SaveVocabularyPreset(p) => p.name.trim().is_empty(),
                SaveCorrection(c) => {
                    c.original.trim().is_empty()
                        || c.replacement.trim().is_empty()
                        || c.original == c.replacement
                }
                DeleteStyle(id) => {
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
        Ok(self.0.commit(request).await?)
    }
}

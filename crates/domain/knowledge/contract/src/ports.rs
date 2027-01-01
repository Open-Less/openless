use openless_values::BoxFuture;

use crate::model::*;

pub trait KnowledgeStore: Send + Sync {
    fn load(&self) -> BoxFuture<'_, Result<KnowledgeState, KnowledgeStoreError>>;

    /// All changes commit under one revision or none do. Changes may refer to each other.
    fn commit(
        &self,
        commit: KnowledgeCommit,
    ) -> BoxFuture<'_, Result<KnowledgeState, KnowledgeStoreError>>;
}

pub trait StyleExchange: Send + Sync {
    /// Parse and validate a portable style document. Local routing and IDs are excluded.
    fn decode(&self, bytes: &[u8]) -> Result<StyleDocument, StyleExchangeError>;

    fn encode(&self, document: &StyleDocument) -> Result<Vec<u8>, StyleExchangeError>;
}

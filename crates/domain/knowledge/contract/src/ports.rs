use openless_values::BoxFuture;

use crate::model::*;

pub trait KnowledgeStore: Send + Sync {
    fn expression_profile(&self) -> BoxFuture<'_, Result<ExpressionProfile, KnowledgeStoreError>> {
        Box::pin(async { Err(KnowledgeStoreError::Unavailable) })
    }
    fn save_expression(
        &self,
        _expected: openless_values::Revision,
        _samples: Vec<ExpressionSample>,
    ) -> BoxFuture<'_, Result<(), KnowledgeStoreError>> {
        Box::pin(async { Err(KnowledgeStoreError::Unavailable) })
    }
    fn load(&self) -> BoxFuture<'_, Result<KnowledgeState, KnowledgeStoreError>>;

    /// All changes commit under one revision or none do. Changes may refer to each other.
    fn commit(
        &self,
        commit: KnowledgeCommit,
    ) -> BoxFuture<'_, Result<KnowledgeState, KnowledgeStoreError>>;
}

pub trait StyleExchange: Send + Sync {
    /// Parse and validate a portable style document. Local routing and IDs are excluded.
    fn decode_pack(&self, bytes: &[u8]) -> Result<StyleBundle, StyleExchangeError>;
    fn encode_pack(
        &self,
        document: &StyleDocument,
        metadata: &StyleMetadata,
    ) -> Result<Vec<u8>, StyleExchangeError>;

    fn decode(&self, bytes: &[u8]) -> Result<StyleDocument, StyleExchangeError> {
        Ok(self.decode_pack(bytes)?.document)
    }
    fn encode(&self, document: &StyleDocument) -> Result<Vec<u8>, StyleExchangeError> {
        self.encode_pack(document, &StyleMetadata::default())
    }
}

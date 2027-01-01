//! Confirmed vocabulary and style references for local transfer.

use crate::local_documents::{
    ConfirmedVocabularySelection, DocumentError, DocumentResult, LimitedSyncDocuments,
    RestoreContext, Revision, SyncScope,
};
use crate::local_store::CoreSyncStore;
#[derive(Debug, Clone)]
pub struct VocabularyProjection {
    pub generation: Revision,
    pub documents: LimitedSyncDocuments,
}

impl CoreSyncStore {
    pub async fn export_vocabulary_projection(
        &self,
        scope: SyncScope,
        confirmed: ConfirmedVocabularySelection,
    ) -> DocumentResult<VocabularyProjection> {
        let full = self.export_scope(scope.clone()).await?;
        Ok(VocabularyProjection {
            generation: full.generation,
            documents: LimitedSyncDocuments::project(&full, &scope, &confirmed)?,
        })
    }

    /// Apply a previewed limited sync restore/merge guarded by `generation`.
    pub async fn restore_vocabulary_projection(
        &self,
        desired: LimitedSyncDocuments,
        context: RestoreContext,
        confirmed: ConfirmedVocabularySelection,
    ) -> DocumentResult<VocabularyProjection> {
        let full = self.export_scope(context.scope.clone()).await?;
        if full.generation != context.local_generation {
            return Err(DocumentError::StalePreview);
        }
        let overlaid =
            desired.overlay(&full, &context.scope, context.observed_revision, &confirmed)?;
        let scope = context.scope.clone();
        let restored = self.restore_scope(overlaid, context).await?;
        Ok(VocabularyProjection {
            generation: restored.generation,
            documents: desired.project_restored(&restored, &scope)?,
        })
    }
}

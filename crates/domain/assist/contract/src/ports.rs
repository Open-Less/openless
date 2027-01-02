use crate::model::*;
use openless_values::{BoxFuture, LocationId};

pub trait AttachmentSource: Send + Sync {
    fn read(
        &self,
        location: LocationId,
        max_bytes: u64,
    ) -> BoxFuture<'_, Result<Attachment, AssistError>>;
}

pub trait SearchProvider: Send + Sync {
    fn search_with(
        &self,
        settings: SearchSettings,
        query: String,
    ) -> BoxFuture<'_, Result<Vec<SearchHit>, AssistError>> {
        if settings.service == SearchService::Off {
            return Box::pin(async { Ok(Vec::new()) });
        }
        self.search(query)
    }
    fn validate(&self, _settings: &SearchSettings) -> Result<(), AssistError> {
        Ok(())
    }
    fn search(&self, query: String) -> BoxFuture<'_, Result<Vec<SearchHit>, AssistError>>;
}

pub trait McpHealth: Send + Sync {
    fn check(
        &self,
        server: String,
        tool: String,
    ) -> BoxFuture<'_, Result<ServerHealth, AssistError>>;
}

/// The caller must bind approval to the exact assessed operation before dispatch.
pub trait ActionExecutor: Send + Sync {
    fn execute(&self, request: AuthorizedAction) -> BoxFuture<'_, Result<String, AssistError>>;
}

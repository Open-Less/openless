use super::*;

/// Bind each search to a single reviewed settings snapshot.
pub(super) struct Search<'a>(pub &'a dyn SearchProvider, pub SearchSettings);
impl SearchProvider for Search<'_> {
    fn search(&self, query: String) -> BoxFuture<'_, Result<Vec<SearchHit>, AssistError>> {
        self.0.search_with(self.1.clone(), query)
    }
}

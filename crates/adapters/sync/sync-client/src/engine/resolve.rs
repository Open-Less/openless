use super::*;
impl<D: Directory, L: LocalLedger> SyncEngine<D, L> {
    pub fn conflicts(&self) -> Result<Vec<LocalRecord>> {
        self.local.conflicts(&self.scopes)
    }
    pub fn resolve(&mut self, reviewed: &LocalRecord, choice: Option<String>) -> Result<()> {
        require(
            self.scopes.contains(&reviewed.scope)
                && reviewed.versions.len() > 1
                && reviewed.versions.contains(&choice),
            Fault::State,
        )?;
        self.local
            .resolve(reviewed.scope, &reviewed.id, &reviewed.versions, choice)
    }
}

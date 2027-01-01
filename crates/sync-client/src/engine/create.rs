use super::*;
impl<D: Directory, L: LocalLedger> SyncEngine<D, L> {
    /// Explicit initialization only. A missing GET never creates a vault.
    pub async fn create(&mut self, root: &RecoveryRoot) -> Result<()> {
        self.fresh()?;
        require(root.address()? == self.addr, Fault::Integrity)?;
        self.directory.mkcol().await?;
        self.directory.propfind_depth0().await?;
        let epoch = Epoch::issue(
            &self.addr,
            None,
            root.device(),
            Change::Add(self.who.public().clone()),
            &self.addr.root,
        )?;
        self.control(epoch).await
    }
}

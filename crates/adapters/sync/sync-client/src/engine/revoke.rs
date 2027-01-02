use super::*;
impl<D: Directory, L: LocalLedger> SyncEngine<D, L> {
    pub async fn revoke(&mut self, id: &str) -> Result<()> {
        self.change(Change::Remove(id.into())).await
    }
    pub async fn rotate(&mut self) -> Result<()> {
        self.change(Change::Rotate).await
    }
    fn issue(&self, change: Change) -> Result<Epoch> {
        let old = self.state()?;
        Epoch::issue(
            &self.addr,
            Some(&old.epoch),
            &self.who,
            change,
            &old.pin().digest,
        )
        .map_err(Into::into)
    }
    pub(super) async fn change(&mut self, change: Change) -> Result<()> {
        self.control(self.issue(change)?).await
    }
    pub(super) async fn control(&mut self, epoch: Epoch) -> Result<()> {
        require(self.commit(Some(epoch), false, None).await?, Fault::Busy)
    }
}

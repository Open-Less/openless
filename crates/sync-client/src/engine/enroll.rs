use super::*;
impl<D: Directory, L: LocalLedger> SyncEngine<D, L> {
    pub fn pairing_request(&self, challenge: &Pin) -> Result<Request> {
        self.fresh()?;
        Request::create(&self.who, &self.addr, &challenge.digest).map_err(Into::into)
    }
    pub async fn approve(
        &mut self,
        request: Request,
        fingerprint: &str,
    ) -> Result<ApprovalReceipt> {
        let key = request.confirm(&self.addr, &self.pin()?.digest, fingerprint)?;
        self.change(Change::Add(key)).await?;
        self.receipt(fingerprint)
    }
    /// Also permits reissuing a receipt after a lost approval response.
    pub fn receipt(&self, subject: &str) -> Result<ApprovalReceipt> {
        // An absent recipient makes the receipt unavailable. The issuer still
        // has its own grant and must not be marked as a revoked device.
        self.state()?
            .epoch
            .member(subject)
            .map_err(|_| Fault::State)?;
        ApprovalReceipt::issue(&self.addr, &self.who, subject, &self.pin()?).map_err(Into::into)
    }
    pub async fn enroll(&mut self, receipt: &ApprovalReceipt) -> Result<()> {
        self.fresh()?;
        let generation = self.local.generation()?;
        let remote = self
            .read_state(&self.who, None, None)
            .await?
            .ok_or(Fault::Missing)?;
        let pin = receipt.verify(&self.addr, &remote.epoch, &self.who.id)?;
        self.require_pin(&remote, &pin).await?;
        self.accept(remote, generation, Outcome::Pull, None).await
    }
}

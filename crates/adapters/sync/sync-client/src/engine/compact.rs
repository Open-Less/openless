use super::*;
use std::collections::BTreeSet;

impl<D: Directory, L: LocalLedger> SyncEngine<D, L> {
    pub fn needs_checkpoint(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|s| s.tip.needs_checkpoint())
    }
    /// Repack on idle power. Refuse partial baselines rather than dropping unselected data.
    pub async fn checkpoint(&mut self) -> Result<()> {
        require(self.scopes.len() == SyncScope::ALL.len(), Fault::State)?;
        require(self.commit(None, true, None).await?, Fault::Busy)
    }
    /// Publish an explicit acknowledgement even if the local outbox is empty.
    pub async fn acknowledge(&mut self) -> Result<()> {
        require(self.commit(None, false, None).await?, Fault::Busy)
    }
    /// Only signed retirements below every active device watermark are eligible. Revalidate
    /// the latest tip, ciphertext digest and exact object ETag. Never enumerate or delete orphans.
    pub async fn collect_garbage(&mut self) -> Result<usize> {
        require(self.local.load_intent()?.is_none(), Fault::Busy)?;
        self.pull().await?;
        let current = self.state()?;
        let eligible: Vec<_> = current
            .tip
            .collectible(&self.addr, &current.epoch)
            .collect();
        if eligible.is_empty() {
            return Ok(0);
        }
        // No signed retirement may alias a reachable proof, even deep in the chain.
        let paths: BTreeSet<_> = eligible.iter().map(|r| r.path.as_str()).collect();
        let mut trail = current.tip.trail.clone();
        while trail.has_earlier() {
            let path = trail.earlier()?.path.as_str();
            require(!paths.contains(path), Fault::Integrity)?;
            trail = trail.previous_page(&self.addr, &self.object(path).await?)?;
        }
        let mut collected = BTreeSet::new();
        for r in eligible {
            match self.directory.get(&r.path, None).await? {
                Read::Found { bytes, tag } => {
                    require(hash(&bytes) == r.digest, Fault::Integrity)?;
                    self.directory.delete_if_match(&r.path, &tag).await?;
                }
                Read::Missing => (),
                Read::Unchanged => return Err(Fault::State),
            }
            collected.insert(r.path.clone());
        }
        if !collected.is_empty() {
            require(
                self.prepare(None, false, None, &collected).await?,
                Fault::Busy,
            )?;
        }
        Ok(collected.len())
    }
}

use super::*;
impl<D: Directory, L: LocalLedger> SyncEngine<D, L> {
    /// Without a separately saved receipt a first restore cannot detect a valid old fork.
    /// Only the fresh device's grant and encrypted tip enter the host ledger.
    pub async fn recover(
        &mut self,
        root: &RecoveryRoot,
        receipt: Option<&ApprovalReceipt>,
    ) -> Result<()> {
        require(self.current.is_none(), Fault::State)?;
        let generation = self.local.generation()?;
        let pending = self.local.load_intent()?;
        require(
            pending
                .as_ref()
                .is_none_or(|p| p.recovery || (p.control && p.expected.is_none())),
            Fault::Busy,
        )?;
        require(root.address()? == self.addr, Fault::Integrity)?;
        let previous = self
            .read_state(root.device(), None, None)
            .await?
            .ok_or(Fault::Missing)?;
        if let Some(receipt) = receipt {
            let pin = receipt.verify_anchor(&self.addr, &previous.epoch)?;
            self.require_pin(&previous, &pin).await?;
        }
        if let Some(intent) = pending {
            let proposed = State::restore(
                &self.addr,
                &self.who,
                Anchor {
                    head: intent.head,
                    grants: intent.grants,
                    scopes: intent.scopes,
                    tag: String::new(),
                },
            )?;
            let height = proposed.tip.height;
            if intent.recovery {
                let parent = height.checked_sub(1).ok_or(Fault::Integrity)?;
                let digest = proposed
                    .tip
                    .trail
                    .lookup(parent)?
                    .ok_or(Fault::Integrity)?
                    .to_owned();
                self.require_pin(
                    &previous,
                    &Pin {
                        height: parent,
                        digest,
                    },
                )
                .await?;
                if previous.tip.height == parent {
                    // The original CAS may still be in flight. Replay the identical candidate.
                    return self.sync().await;
                }
            } else {
                // Competing genesis commits have no parent tip. Both must authenticate
                // under the supplied offline root before comparing their height-one hashes.
                require(height == 1 && proposed.epoch.number == 1, Fault::Integrity)?;
            }
            if previous.tip.height >= height
                && self.digest_at(&previous, height).await? == proposed.pin().digest
            {
                previous.epoch.member(&self.who.id)?;
                return self
                    .accept(previous, generation, Outcome::Published, None)
                    .await;
            }
            // An authenticated sibling won. The frozen CAS cannot succeed anymore.
            self.local.clear_intent(generation)?;
        }
        let epoch = Epoch::issue(
            &self.addr,
            Some(&previous.epoch),
            root.device(),
            Change::Add(self.who.public().clone()),
            &previous.pin().digest,
        )?;
        require(
            self.commit(Some(epoch), false, Some(previous)).await?,
            Fault::Busy,
        )
    }
}

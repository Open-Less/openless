use super::*;

impl<D: Directory, L: LocalLedger> SyncEngine<D, L> {
    pub(super) async fn object(&self, path: &str) -> Result<Vec<u8>> {
        match self.directory.get(path, None).await? {
            Read::Found { bytes, .. } => Ok(bytes),
            _ => Err(Fault::Missing),
        }
    }
    pub(super) async fn digest_at(&self, state: &State, height: u64) -> Result<String> {
        if height == state.tip.height {
            return Ok(state.pin().digest);
        }
        let mut trail = state.tip.trail.clone();
        loop {
            if let Some(digest) = trail.lookup(height)? {
                return Ok(digest.to_owned());
            }
            let wire = self.object(&trail.earlier()?.path).await?;
            trail = trail.previous_page(&self.addr, &wire)?;
        }
    }
    pub(super) async fn require_pin(&self, state: &State, pin: &Pin) -> Result<()> {
        require(
            self.digest_at(state, pin.height).await? == pin.digest,
            Fault::Rollback,
        )
    }

    pub(super) async fn read_state(
        &self,
        who: &DeviceIdentity,
        known: Option<&str>,
        candidate: Option<&State>,
    ) -> Result<Option<State>> {
        let (tag, bytes) = match self.directory.get(&self.addr.tip, known).await? {
            Read::Found { tag, bytes } => (tag, bytes),
            Read::Unchanged if known.is_some() => return Ok(None),
            _ => return Err(Fault::Missing),
        };
        let file = Tip::locator(&bytes)?;
        let epoch = if let Some(cached) = self
            .current
            .iter()
            .chain(candidate)
            .find(|s| s.epoch.file == file)
        {
            cached.epoch.clone()
        } else {
            Arc::new(Epoch::read(
                &self.addr,
                who,
                file,
                self.object(file).await?,
            )?)
        };
        if let Some(old) = &self.current {
            epoch.extends(&old.epoch)?;
        }
        let tip = Tip::open(&self.addr, &epoch, &bytes)?;
        let anchor = Anchor {
            tag,
            head: bytes,
            grants: epoch.wire.clone(),
            scopes: self.scopes.clone(),
        };
        let remote = State { tip, epoch, anchor };
        if let Some(old) = &self.current {
            self.require_pin(&remote, &old.pin()).await?;
        }
        Ok(Some(remote))
    }

    pub(super) async fn pull(&mut self) -> Result<()> {
        let generation = self.local.generation()?;
        let old = self.state()?;
        let known = self
            .scopes
            .is_subset(&old.anchor.scopes)
            .then_some(old.anchor.tag.as_str());
        if let Some(remote) = self.read_state(&self.who, known, None).await? {
            self.accept(remote, generation, Outcome::Pull, None).await?;
        }
        Ok(())
    }

    /// Hold at most one decrypted block. Temporary rows remain invisible until the final CAS.
    pub(super) async fn accept(
        &mut self,
        remote: State,
        generation: u64,
        outcome: Outcome,
        through: Option<u64>,
    ) -> Result<()> {
        let since = |scope: &SyncScope| {
            through.unwrap_or_else(|| {
                self.current
                    .as_ref()
                    .filter(|s| s.anchor.scopes.contains(scope))
                    .map_or(0, |s| s.tip.height)
            })
        };
        self.local.begin_pull_stage(generation)?;
        for block in &remote.tip.blocks {
            if self.scopes.contains(&block.scope) && block.through > since(&block.scope) {
                let wire = self.object(&block.pointer.path).await?;
                let rows = block.open(&self.addr, &wire)?;
                self.local.stage_block_records(&rows)?;
            }
        }
        for row in &remote.tip.tail {
            if self.scopes.contains(&row.scope) && remote.tip.height > since(&row.scope) {
                self.local.stage_block_records(std::slice::from_ref(row))?;
            }
        }
        self.local
            .commit_staged_pull(generation, &remote.anchor, outcome)?;
        self.current = Some(remote);
        Ok(())
    }
}

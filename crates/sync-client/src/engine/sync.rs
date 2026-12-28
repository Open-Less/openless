use super::*;
use std::collections::BTreeSet;

impl<D: Directory, L: LocalLedger> SyncEngine<D, L> {
    /// Warm edits start with PUT, idle and pull start with a conditional GET.
    /// A durable intent always takes priority over newer edits.
    pub async fn sync(&mut self) -> Result<()> {
        let mut checked = false;
        for _ in 0..8 {
            if let Some(intent) = self.local.load_intent()? {
                require(self.scopes == intent.scopes, Fault::Busy)?;
                let proposed = State::restore(
                    &self.addr,
                    &self.who,
                    Anchor {
                        tag: String::new(),
                        head: intent.head.clone(),
                        grants: intent.grants.clone(),
                        scopes: intent.scopes.clone(),
                    },
                )?;
                self.publish(intent, proposed, false).await?;
                checked = true;
                continue;
            }
            let old = self.state()?;
            let hydrate = !self.scopes.is_subset(&old.anchor.scopes);
            if !hydrate && self.local.outbox_cut(&self.scopes)? > 0 {
                if self.commit(None, false, None).await? {
                    return Ok(());
                }
                checked = true;
            } else if !checked || hydrate {
                self.pull().await?;
                checked = true;
            } else {
                return Ok(());
            }
        }
        Err(Fault::Busy)
    }

    pub(super) async fn commit(
        &mut self,
        install: Option<Epoch>,
        compact: bool,
        recover: Option<State>,
    ) -> Result<bool> {
        self.prepare(install, compact, recover, &BTreeSet::new())
            .await
    }
    pub(super) async fn prepare(
        &mut self,
        install: Option<Epoch>,
        compact: bool,
        recover: Option<State>,
        collected: &BTreeSet<String>,
    ) -> Result<bool> {
        let generation = self.local.generation()?;
        require(self.local.load_intent()?.is_none(), Fault::Busy)?;
        if let Some(current) = &self.current {
            require(self.scopes.is_subset(&current.anchor.scopes), Fault::Busy)?;
        }
        let old = recover.as_ref().or(self.current.as_ref());
        let control = install.is_some();
        let epoch = match install {
            Some(e) => Arc::new(e),
            None => self.state()?.epoch.clone(),
        };
        let parent = old.map_or_else(|| self.addr.root.clone(), |s| s.pin().digest);
        let mut tip = old.map(|s| s.tip.clone()).unwrap_or_default();
        tip.forget_collected(collected);
        let mut b = Builder {
            addr: &self.addr,
            epoch: &epoch,
            parent: &parent,
            files: vec![],
        };
        let recovery = recover.is_some();
        let cut = if recovery {
            0
        } else {
            self.local.outbox_cut(&self.scopes)?
        };
        tip.advance(&mut b, &self.who, compact, |emit| {
            if recovery {
                return Ok(());
            }
            self.local.scan(&self.scopes, compact, &mut |row| {
                require(self.scopes.contains(&row.scope), Fault::State)?;
                emit(row)
            })
        })?;
        if control {
            b.files.push((epoch.file.clone(), epoch.wire.clone()));
        }
        let head = tip.seal(&self.addr, &epoch, &self.who)?;
        let intent = Intent {
            expected: old.map(|s| s.anchor.tag.clone()),
            head: head.clone(),
            grants: epoch.wire.clone(),
            files: b.files,
            uploaded: BTreeSet::new(),
            cut,
            control,
            scopes: self.scopes.clone(),
            recovery,
        };
        self.local.save_intent(generation, &intent)?;
        let anchor = Anchor {
            tag: String::new(),
            head,
            grants: epoch.wire.clone(),
            scopes: self.scopes.clone(),
        };
        self.publish(intent, State { tip, epoch, anchor }, true)
            .await
    }

    async fn upload(&mut self, generation: u64, intent: &Intent) -> Result<String> {
        for (path, data) in &intent.files {
            if intent.uploaded.contains(path) {
                continue;
            }
            match self.directory.put_create_only(path, data).await {
                Ok(_) => (),
                Err(Fault::Precondition) => {
                    require(self.object(path).await? == *data, Fault::Integrity)?
                }
                Err(e) => return Err(e),
            }
            self.local.record_upload(generation, &intent.head, path)?;
        }
        match &intent.expected {
            Some(tag) => {
                self.directory
                    .put_if_match(&self.addr.tip, tag, &intent.head)
                    .await
            }
            None => {
                self.directory
                    .put_create_only(&self.addr.tip, &intent.head)
                    .await
            }
        }
    }

    async fn publish(&mut self, intent: Intent, mut proposed: State, fresh: bool) -> Result<bool> {
        let generation = self.local.generation()?;
        require(
            intent.recovery
                || intent.expected.as_ref() == self.current.as_ref().map(|s| &s.anchor.tag),
            Fault::State,
        )?;
        let quota = match self.upload(generation, &intent).await {
            Ok(tag) if Some(&tag) != intent.expected.as_ref() => {
                proposed.anchor.tag = tag;
                let skip = (!intent.recovery).then_some(proposed.tip.height);
                self.accept(proposed, generation, Outcome::Published, skip)
                    .await?;
                return Ok(true);
            }
            Ok(_) | Err(Fault::Precondition) | Err(Fault::Busy) => false,
            Err(Fault::Status(507)) => true,
            Err(e) => return Err(e),
        };
        if quota && self.current.is_none() {
            // Recovery devices cannot decrypt a pre-enrollment epoch. Compare its exact
            // ciphertext against the parent authenticated by the frozen proposal.
            let rejected = match self.directory.get(&self.addr.tip, None).await? {
                Read::Missing => fresh && intent.expected.is_none(),
                Read::Found { bytes, .. } if intent.recovery => {
                    let parent = proposed.tip.height.checked_sub(1).ok_or(Fault::Integrity)?;
                    proposed.tip.trail.lookup(parent)? == Some(hash(bytes).as_str())
                }
                _ => false,
            };
            if rejected {
                self.local.clear_intent(generation)?;
                return Err(Fault::Status(507));
            }
        }
        // Authenticate before deciding whether our exact bytes won, including an intervening writer.
        let remote = match self.read_state(&self.who, None, Some(&proposed)).await {
            Ok(Some(remote)) => remote,
            Err(Fault::Revoked) if self.current.is_none() && intent.expected.is_none() => {
                return Err(Fault::Busy)
            }
            Err(e) => return Err(e),
            Ok(None) => return Err(Fault::Missing),
        };
        let pin = proposed.pin();
        let won = remote.tip.height >= pin.height
            && self.digest_at(&remote, pin.height).await? == pin.digest;
        if quota && !won {
            // The signed parent (or a verified competing branch) excludes this exact
            // candidate. Drop only frozen state, even when there are newer local edits.
            self.local.clear_intent(generation)?;
            return Err(Fault::Status(507));
        }
        if self.current.is_none() && !won {
            return Err(Fault::Busy);
        }
        let outcome = if won {
            Outcome::Published
        } else {
            Outcome::LostRace
        };
        self.accept(
            remote,
            generation,
            outcome,
            (won && !intent.recovery).then_some(pin.height),
        )
        .await?;
        require(!intent.control || won, Fault::Busy)?;
        Ok(won)
    }
}

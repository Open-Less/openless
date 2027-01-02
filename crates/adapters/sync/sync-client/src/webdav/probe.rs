use super::*;
use openless_sync_protocol::vault::{name, random};

impl HttpWebDavDirectory {
    /// Validate the actual storage path using a disposable random object. A
    /// missed precondition means that automatic sync cannot safely be enabled.
    pub async fn probe_capabilities(&self) -> Result<()> {
        // Only a successful, explicit probe can re-enable this client and its clones.
        self.writes_disabled.store(true, Ordering::Release);
        let probe = Self {
            writes_disabled: Arc::default(),
            ..self.clone()
        };
        probe.verify_capabilities().await?;
        self.writes_disabled.store(false, Ordering::Release);
        Ok(())
    }

    async fn verify_capabilities(&self) -> Result<()> {
        self.mkcol().await?;
        self.propfind_depth0().await?;
        let file = name()?;
        let first = random::<48>()?;
        let left = random::<48>()?;
        let right = random::<48>()?;
        let initial = self.put_create_only(&file, &first).await?;
        self.check_readback(&file, &initial, &first).await?;
        if !matches!(
            self.put_create_only(&file, &left).await,
            Err(Fault::Precondition)
        ) {
            return Err(Fault::Weak);
        }
        let race = tokio::join!(
            self.put_if_match(&file, &initial, &left),
            self.put_if_match(&file, &initial, &right)
        );
        let (tag, bytes) = match race {
            (Ok(tag), Err(Fault::Precondition)) => (tag, left),
            (Err(Fault::Precondition), Ok(tag)) => (tag, right),
            _ => return Err(Fault::Weak),
        };
        if tag == initial {
            return Err(Fault::Weak);
        }
        self.check_readback(&file, &tag, &bytes).await?;
        if !matches!(
            self.put_if_match(&file, &initial, &first).await,
            Err(Fault::Precondition)
        ) || !matches!(
            self.delete_if_match(&file, &initial).await,
            Err(Fault::Precondition)
        ) {
            return Err(Fault::Weak);
        }
        self.delete_if_match(&file, &tag).await?;
        if !matches!(self.get(&file, None).await?, Read::Missing) {
            return Err(Fault::Integrity);
        }
        Ok(())
    }

    async fn check_readback(&self, file: &str, expected: &str, data: &[u8]) -> Result<()> {
        match self.get(file, None).await? {
            Read::Found { tag, bytes } if tag == expected && bytes == data => Ok(()),
            _ => Err(Fault::Integrity),
        }
    }
}

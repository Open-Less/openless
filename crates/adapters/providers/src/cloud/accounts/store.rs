use super::*;
use openless_credentials_contract::{ItemKey, ProtectedValue};

// Native stores have different item limits. Commit small encrypted-vault
// segments before their manifest so a failed write cannot erase a working login.
const CHUNK: usize = 1800;
#[derive(Serialize, Deserialize)]
struct Head {
    generation: String,
    parts: usize,
}

fn slot(reference: &CredentialRef) -> Result<String, ProviderError> {
    reference.account_channel().ok_or(Authentication)?;
    Ok(reference
        .0
        .replacen("oauth/", "channel.", 1)
        .replace('/', "."))
}
impl Accounts {
    fn key(&self, account: String) -> ItemKey {
        ItemKey {
            namespace: format!("{}.siwc.v2", self.identity),
            account,
        }
    }
    async fn read(&self, key: String) -> Result<Option<Zeroizing<Box<[u8]>>>, ProviderError> {
        match self.items.read(self.key(key)).await {
            Ok(value) => Ok(Some(Zeroizing::new(value.0))),
            Err(CredentialError::Missing) => Ok(None),
            Err(_) => Err(ServiceUnavailable),
        }
    }
    async fn put(&self, key: String, value: &[u8]) -> Result<(), ProviderError> {
        self.items
            .write(self.key(key), ProtectedValue(value.into()))
            .await
            .map_err(|_| ServiceUnavailable)
    }
    pub(super) async fn host_id(&self) -> Result<String, ProviderError> {
        if let Some(value) = self.read("host".into()).await? {
            return std::str::from_utf8(&value)
                .map(str::to_owned)
                .map_err(|_| InvalidResponse);
        }
        let host = legacy::host_id(self.items.as_ref(), &self.identity)
            .await?
            .unwrap_or_else(|| format!("urn:uuid:{}", uuid::Uuid::new_v4()));
        self.put("host".into(), host.as_bytes()).await?;
        Ok(host)
    }

    async fn head(&self, reference: &CredentialRef) -> Result<Option<Head>, ProviderError> {
        let Some(value) = self.read(slot(reference)?).await? else {
            return Ok(None);
        };
        let head: Head = serde_json::from_slice(&value).map_err(|_| ServiceUnavailable)?;
        if !(1..=256).contains(&head.parts) || uuid::Uuid::parse_str(&head.generation).is_err() {
            return Err(ServiceUnavailable);
        }
        Ok(Some(head))
    }

    pub(super) async fn load(
        &self,
        reference: &CredentialRef,
    ) -> Result<Option<Registration>, ProviderError> {
        let id = reference.account_channel().ok_or(Authentication)?;
        let Some(head) = self.head(reference).await? else {
            if reference != &CredentialRef::provider_account(id) {
                return Ok(None);
            }
            // Adopt only the account explicitly bound to this official channel.
            // A v2 signed-out record also has a head, so logout never resurrects v1.
            let registration = legacy::load(self.items.as_ref(), &self.identity, id).await?;
            if let Some(current) = &registration {
                self.save(reference, current).await?;
            }
            return Ok(registration);
        };
        let mut bytes = Zeroizing::new(Vec::new());
        for i in 0..head.parts {
            let part = self
                .read(format!("{}.{i}", head.generation))
                .await?
                .ok_or(ServiceUnavailable)?;
            if part.len() > CHUNK {
                return Err(ServiceUnavailable);
            }
            bytes.extend_from_slice(&part);
        }
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| ServiceUnavailable)
    }

    pub(super) async fn retire(&self, reference: &CredentialRef) -> Result<(), ProviderError> {
        if let Some(head) = self.head(reference).await? {
            self.items
                .remove(self.key(slot(reference)?))
                .await
                .map_err(|_| ServiceUnavailable)?;
            for i in 0..head.parts {
                self.items
                    .remove(self.key(format!("{}.{i}", head.generation)))
                    .await
                    .map_err(|_| ServiceUnavailable)?;
            }
        }
        Ok(())
    }

    pub(super) async fn save(
        &self,
        reference: &CredentialRef,
        registration: &Registration,
    ) -> Result<(), ProviderError> {
        let old = self.head(reference).await?;
        let data = Zeroizing::new(serde_json::to_vec(registration).map_err(|_| InvalidResponse)?);
        let next = Head {
            generation: uuid::Uuid::new_v4().to_string(),
            parts: data.len().div_ceil(CHUNK),
        };
        if next.parts > 256 {
            return Err(InvalidResponse);
        }
        let write = async {
            for (i, part) in data.chunks(CHUNK).enumerate() {
                self.put(format!("{}.{i}", next.generation), part).await?;
            }
            self.put(
                slot(reference)?,
                &serde_json::to_vec(&next).map_err(|_| InvalidResponse)?,
            )
            .await
        }
        .await;
        // Read back the manifest after an ambiguous keychain failure before
        // deleting any generation. Only remove chunks proven unreachable.
        let published = write.is_ok()
            || self
                .head(reference)
                .await?
                .is_some_and(|h| h.generation == next.generation);
        if let Some(unused) = if published { old } else { Some(next) } {
            for i in 0..unused.parts {
                let _ = self
                    .items
                    .remove(self.key(format!("{}.{i}", unused.generation)))
                    .await;
            }
        }
        if published {
            Ok(())
        } else {
            Err(ServiceUnavailable)
        }
    }
}

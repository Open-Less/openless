//! The OS vault owns the durable identity. A passphrase, when enabled,
//! protects the entire existing record, including an unacknowledged backup.
//! Only an unlocked wrapping key lives in memory, never a passphrase.
use super::*;
use serde::{Deserialize, Serialize};

const PREFIX: &[u8] = b"openless/device/locked/v1\0";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Locked {
    /// A protected local account identifier, available even while the
    /// additional passphrase layer is locked. Never exposed to clients.
    #[serde(default)]
    owner: Option<String>,
    vault: String,
    wrapped: Vec<u8>,
    payload: Vec<u8>,
}

struct Session {
    vault: String,
    wrapped: Vec<u8>,
    key: vault::Secret,
}
impl Session {
    fn matches(&self, record: &Locked) -> bool {
        self.vault == record.vault && self.wrapped == record.wrapped
    }
    fn protect(&self, raw: &[u8]) -> Result<Vec<u8>, SyncError> {
        let record = Locked {
            owner: identity::owner(raw)?,
            vault: self.vault.clone(),
            wrapped: self.wrapped.clone(),
            payload: vault::seal(&self.key, &self.wrapped, raw).map_err(protocol_error)?,
        };
        let mut bytes = PREFIX.to_vec();
        serde_json::to_writer(&mut bytes, &record).map_err(|_| SyncError::InvalidData)?;
        Ok(bytes)
    }
    async fn create(id: String, pass: ProtectedInput) -> Result<Self, SyncError> {
        let pass = Zeroizing::new(pass.0.into_vec());
        tokio::task::spawn_blocking(move || {
            let key = vault::seed().map_err(protocol_error)?;
            let wrapped = vault::lock(&pass, &key, &id).map_err(protocol_error)?;
            Ok(Self {
                vault: id,
                wrapped,
                key,
            })
        })
        .await
        .map_err(|_| SyncError::Storage)?
    }
}

impl Locked {
    async fn authenticate(&self, pass: ProtectedInput) -> Result<Session, SyncError> {
        let pass = Zeroizing::new(pass.0.into_vec());
        let wrapped = self.wrapped.clone();
        let id = self.vault.clone();
        tokio::task::spawn_blocking(move || {
            let key = vault::unlock(&pass, &wrapped, &id).map_err(|_| SyncError::Authentication)?;
            Ok(Session {
                vault: id,
                wrapped,
                key,
            })
        })
        .await
        .map_err(|_| SyncError::Storage)?
    }
    fn read(&self, session: &Session) -> Result<Zeroizing<Vec<u8>>, SyncError> {
        if !session.matches(self) {
            return Err(SyncError::Authentication);
        }
        let plain =
            vault::open(&session.key, &self.wrapped, &self.payload).map_err(protocol_error)?;
        if identity::owner(&plain)? != self.owner {
            return Err(SyncError::Integrity);
        }
        Ok(plain)
    }
}
fn parse(raw: &[u8]) -> Result<Option<Locked>, SyncError> {
    raw.strip_prefix(PREFIX)
        .map(|v| serde_json::from_slice(v).map_err(|_| SyncError::Integrity))
        .transpose()
}

pub(super) struct DeviceStore {
    backend: Arc<dyn CredentialVault>,
    key: CredentialRef,
    session: std::sync::Mutex<Option<Session>>,
}
impl DeviceStore {
    pub fn new(backend: Arc<dyn CredentialVault>, key: CredentialRef) -> Self {
        Self {
            backend,
            key,
            session: Default::default(),
        }
    }
    fn session(&self) -> std::sync::MutexGuard<'_, Option<Session>> {
        self.session.lock().unwrap_or_else(|e| e.into_inner())
    }
    async fn raw(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SyncError> {
        match self.backend.resolve(self.key.clone()).await {
            Ok(v) => Ok(Some(Zeroizing::new(v.0.into_vec()))),
            Err(CredentialError::Missing) => Ok(None),
            Err(_) => Err(SyncError::Storage),
        }
    }
    pub async fn exists(&self) -> Result<bool, SyncError> {
        Ok(self.raw().await?.is_some())
    }
    pub async fn owner(&self) -> Result<Option<String>, SyncError> {
        let Some(raw) = self.raw().await? else {
            return Ok(None);
        };
        match parse(&raw)? {
            Some(record) => Ok(record.owner),
            None => identity::owner(&raw),
        }
    }
    pub async fn protection(&self) -> Result<(bool, bool), SyncError> {
        let Some(raw) = self.raw().await? else {
            return Ok((false, false));
        };
        let Some(record) = parse(&raw)? else {
            return Ok((false, false));
        };
        Ok((
            true,
            !self.session().as_ref().is_some_and(|s| s.matches(&record)),
        ))
    }
    pub async fn read(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SyncError> {
        let Some(raw) = self.raw().await? else {
            return Ok(None);
        };
        match parse(&raw)? {
            None => Ok(Some(raw)),
            Some(record) => record
                .read(self.session().as_ref().ok_or(SyncError::Authentication)?)
                .map(Some),
        }
    }
    async fn replace(&self, raw: Vec<u8>) -> Result<(), SyncError> {
        let key = self
            .backend
            .store(SecretPurpose::SyncDevice, ProtectedInput(raw.into()))
            .await
            .map_err(|_| SyncError::Storage)?;
        if key != self.key {
            return Err(SyncError::Storage);
        }
        Ok(())
    }
    pub async fn create(
        &self,
        raw: Vec<u8>,
        id: String,
        pass: Option<ProtectedInput>,
    ) -> Result<(), SyncError> {
        let mut raw = Zeroizing::new(raw);
        let session = if let Some(pass) = pass {
            Some(Session::create(id, pass).await?)
        } else {
            None
        };
        let bytes = match &session {
            Some(s) => s.protect(&raw)?,
            None => std::mem::take(&mut *raw),
        };
        self.replace(bytes).await?;
        *self.session() = session;
        Ok(())
    }
    pub async fn update(&self, raw: Vec<u8>) -> Result<(), SyncError> {
        let mut raw = Zeroizing::new(raw);
        let prior = self.raw().await?.ok_or(SyncError::Missing)?;
        let bytes = match parse(&prior)? {
            Some(record) => {
                let guard = self.session();
                let session = guard
                    .as_ref()
                    .filter(|s| s.matches(&record))
                    .ok_or(SyncError::Authentication)?;
                session.protect(&raw)?
            }
            None => std::mem::take(&mut *raw),
        };
        self.replace(bytes).await
    }
    pub async fn unlock(&self, pass: ProtectedInput) -> Result<(), SyncError> {
        let raw = self.raw().await?.ok_or(SyncError::Missing)?;
        let locked = parse(&raw)?.ok_or(SyncError::InvalidData)?;
        let session = locked.authenticate(pass).await?;
        locked.read(&session)?;
        *self.session() = Some(session);
        Ok(())
    }
    pub async fn lock(&self) -> Result<(), SyncError> {
        if !self.protection().await?.0 {
            return Err(SyncError::InvalidData);
        }
        self.session().take();
        Ok(())
    }
    pub async fn change(
        &self,
        id: String,
        old: Option<ProtectedInput>,
        new: Option<ProtectedInput>,
    ) -> Result<(), SyncError> {
        let raw = self.raw().await?.ok_or(SyncError::Missing)?;
        let mut plain = match (parse(&raw)?, old) {
            (Some(locked), Some(old)) => locked.read(&locked.authenticate(old).await?)?,
            (None, None) if new.is_some() => raw,
            _ => return Err(SyncError::Authentication),
        };
        self.create(std::mem::take(&mut *plain), id, new).await
    }
    pub async fn clear(&self) -> Result<(), SyncError> {
        self.session().take();
        match self.backend.remove(self.key.clone()).await {
            Ok(()) | Err(CredentialError::Missing) => Ok(()),
            Err(_) => Err(SyncError::Storage),
        }
    }
}

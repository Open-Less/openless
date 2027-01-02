use super::*;
use engine::{
    AuthBroker, Directory, HttpWebDavDirectory, OfficialAuthBrokerClient, auth::AuthSession,
};

/// The host supplies a vault-bound directory. Production uses the audited DAV client.
pub trait Directories: Send + Sync {
    type Dav: engine::Directory;
    fn open<'a>(
        &'a self,
        destination: &'a Destination,
        vault: &'a str,
    ) -> BoxFuture<'a, Result<Self::Dav, SyncError>>;
    fn disconnect(&self, _logout: bool) -> BoxFuture<'_, Result<(), SyncError>> {
        Box::pin(async { Ok(()) })
    }
}
pub(crate) fn validate(endpoint: &str, account: &CredentialRef) -> Result<(), SyncError> {
    if account.0.trim().is_empty() {
        return Err(SyncError::InvalidData);
    }
    // Reuse the raw segment validator before URL normalization. Construction is local.
    HttpWebDavDirectory::basic(endpoint, "validation", "local", "local").map_err(error)?;
    Ok(())
}

pub struct WebDav {
    credentials: Arc<dyn CredentialVault>,
    account: CredentialRef,
    github: CredentialRef,
}
impl WebDav {
    /// Stable vault references for SyncAccount and Marketplace respectively.
    pub fn new(
        credentials: Arc<dyn CredentialVault>,
        account: CredentialRef,
        github: CredentialRef,
    ) -> Self {
        Self {
            credentials,
            account,
            github,
        }
    }
    /// Store the result as SyncAccount. A missing username denotes a DAV bearer.
    /// Bind credentials to the reviewed endpoint so a changed URL cannot receive them.
    pub fn credentials(
        endpoint: &str,
        username: Option<&str>,
        secret: ProtectedInput,
    ) -> Result<ProtectedInput, SyncError> {
        let secret = Zeroizing::new(
            String::from_utf8(secret.0.into_vec()).map_err(|_| SyncError::InvalidData)?,
        );
        custom(endpoint, "validation", username, &secret)?;
        let bytes = serde_json::to_vec(&(endpoint, username, secret.as_str()))
            .map_err(|_| SyncError::InvalidData)?;
        Ok(ProtectedInput(bytes.into()))
    }
    async fn official(&self) -> Result<AuthSession, SyncError> {
        match self.credentials.resolve(self.account.clone()).await {
            Ok(value) => {
                let raw = Zeroizing::new(value.0.into_vec());
                match AuthSession::from_broker_response(&raw) {
                    Ok(session) => return Ok(session),
                    Err(engine::Fault::State) => (),
                    Err(_) => return Err(SyncError::Authentication),
                }
            }
            Err(CredentialError::Missing) => (),
            Err(_) => return Err(SyncError::Storage),
        }
        let value = self
            .credentials
            .resolve(self.github.clone())
            .await
            .map_err(|_| SyncError::Authentication)?;
        let token = Zeroizing::new(
            String::from_utf8(value.0.into_vec()).map_err(|_| SyncError::Authentication)?,
        );
        let broker = OfficialAuthBrokerClient::new().map_err(error)?;
        let session = broker.github(token, None).await.map_err(error)?;
        let raw = session.protected_export().map_err(error)?;
        let key = self
            .credentials
            .store(
                SecretPurpose::SyncAccount,
                ProtectedInput(raw.as_bytes().into()),
            )
            .await
            .map_err(|_| SyncError::Storage)?;
        if key != self.account {
            return Err(SyncError::Storage);
        }
        Ok(session)
    }
}
fn custom(
    endpoint: &str,
    vault: &str,
    user: Option<&str>,
    secret: &str,
) -> Result<HttpWebDavDirectory, SyncError> {
    match user {
        Some(user) => HttpWebDavDirectory::basic(endpoint, vault, user, secret),
        None => HttpWebDavDirectory::custom_bearer(endpoint, vault, secret),
    }
    .map_err(error)
}
impl Directories for WebDav {
    type Dav = HttpWebDavDirectory;
    fn open<'a>(
        &'a self,
        destination: &'a Destination,
        vault: &'a str,
    ) -> BoxFuture<'a, Result<Self::Dav, SyncError>> {
        Box::pin(async move {
            let directory = match destination {
                Destination::Official => self.official().await?.directory(vault).map_err(error)?,
                Destination::WebDav { endpoint, account } => {
                    if account != &self.account {
                        return Err(SyncError::Authentication);
                    }
                    let raw = self
                        .credentials
                        .resolve(account.clone())
                        .await
                        .map_err(|_| SyncError::Authentication)?;
                    let raw = Zeroizing::new(raw.0.into_vec());
                    let (bound, user, secret): (&str, Option<String>, String) =
                        serde_json::from_slice(&raw).map_err(|_| SyncError::Authentication)?;
                    let secret = Zeroizing::new(secret);
                    if bound != endpoint {
                        return Err(SyncError::Authentication);
                    }
                    custom(endpoint, vault, user.as_deref(), &secret)?
                }
            };
            directory.probe_capabilities().await.map_err(error)?;
            Ok(directory)
        })
    }
    fn disconnect(&self, logout: bool) -> BoxFuture<'_, Result<(), SyncError>> {
        Box::pin(async move {
            let session = if logout {
                self.credentials
                    .resolve(self.account.clone())
                    .await
                    .ok()
                    .and_then(|value| {
                        AuthSession::from_broker_response(&Zeroizing::new(value.0.into_vec())).ok()
                    })
            } else {
                None
            };
            match self.credentials.remove(self.account.clone()).await {
                Ok(()) | Err(CredentialError::Missing) => (),
                _ => return Err(SyncError::Storage),
            }
            if let Some(session) = session
                && let Ok(broker) = OfficialAuthBrokerClient::new()
            {
                let _ = broker.logout(&session).await;
            }
            Ok(())
        })
    }
}

// Resolve the transport only when the engine actually needs it. Pairing challenges,
// conflict resolution and local status never require network access.
pub(crate) struct Authorized<'a, F: Directories> {
    pub actor: &'a SyncAdapter<F>,
    pub consent: &'a Consent,
    pub vault: String,
    pub dav: tokio::sync::OnceCell<F::Dav>,
    pub failure: std::sync::OnceLock<SyncError>,
}
impl<F: Directories> Authorized<'_, F> {
    async fn directory(&self) -> engine::Result<&F::Dav> {
        let result = async {
            self.actor.accepted(self.consent).await?;
            self.dav
                .get_or_try_init(|| async {
                    let dav = self
                        .actor
                        .factory
                        .open(&self.consent.0.config.destination, &self.vault)
                        .await?;
                    self.actor.accepted(self.consent).await?;
                    Ok(dav)
                })
                .await
        }
        .await;
        result.map_err(|e| {
            let _ = self.failure.set(e);
            engine::Fault::Storage
        })
    }
}
impl<F: Directories> Directory for Authorized<'_, F> {
    async fn mkcol(&self) -> engine::Result<()> {
        self.directory().await?.mkcol().await
    }
    async fn propfind_depth0(&self) -> engine::Result<()> {
        self.directory().await?.propfind_depth0().await
    }
    async fn get(&self, path: &str, tag: Option<&str>) -> engine::Result<engine::Read> {
        self.directory().await?.get(path, tag).await
    }
    async fn put_create_only(&self, path: &str, bytes: &[u8]) -> engine::Result<String> {
        self.directory().await?.put_create_only(path, bytes).await
    }
    async fn put_if_match(&self, path: &str, tag: &str, bytes: &[u8]) -> engine::Result<String> {
        self.directory().await?.put_if_match(path, tag, bytes).await
    }
    async fn delete_if_match(&self, path: &str, tag: &str) -> engine::Result<()> {
        self.directory().await?.delete_if_match(path, tag).await
    }
}

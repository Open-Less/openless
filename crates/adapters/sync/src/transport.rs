use super::*;
use engine::{Directory, HttpWebDavDirectory};

/// The host supplies a vault-bound directory. Production uses the audited DAV client.
pub trait Directories: Send + Sync {
    type Dav: engine::Directory;
    /// A stable account identity for local authorization checks. Never an access token.
    fn principal<'a>(
        &'a self,
        _destination: &'a Destination,
    ) -> BoxFuture<'a, Result<Option<String>, SyncError>> {
        Box::pin(async { Ok(None) })
    }
    fn open<'a>(
        &'a self,
        destination: &'a Destination,
        vault: &'a str,
    ) -> BoxFuture<'a, Result<Self::Dav, SyncError>>;
    fn account(&self) -> BoxFuture<'_, Result<Option<SyncAccount>, SyncError>> {
        Box::pin(async { Ok(None) })
    }
    fn sign_in(&self, _action: SyncSignIn) -> BoxFuture<'_, Result<SyncSignInStatus, SyncError>> {
        Box::pin(async { Err(SyncError::Unsupported) })
    }
    fn confirm_sign_in(
        &self,
        _flow: SyncFlowId,
        _owner: Option<String>,
    ) -> BoxFuture<'_, Result<(), SyncError>> {
        Box::pin(async { Err(SyncError::Unsupported) })
    }
    fn probe<'a>(&'a self, _encoded: &'a [u8]) -> BoxFuture<'a, Result<(), SyncError>> {
        Box::pin(async { Err(SyncError::Unsupported) })
    }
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
    login: login::Login,
}
impl WebDav {
    /// One stable SyncAccount reference. Marketplace credentials have no authority here.
    pub fn new(
        credentials: Arc<dyn CredentialVault>,
        account: CredentialRef,
    ) -> Result<Self, SyncError> {
        if account.slot() != account.0
            || !credentials.belongs_to(SecretPurpose::SyncAccount, &account)
        {
            return Err(SyncError::Authentication);
        }
        let login = login::Login::new(credentials.clone(), account.clone())?;
        Ok(Self {
            credentials,
            account,
            login,
        })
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
    fn principal<'a>(
        &'a self,
        destination: &'a Destination,
    ) -> BoxFuture<'a, Result<Option<String>, SyncError>> {
        Box::pin(async move {
            match destination {
                Destination::Official => Ok(Some(format!(
                    "official/{}",
                    self.login.session().await?.tenant_id()
                ))),
                Destination::WebDav { endpoint, account } => {
                    if account.slot() != self.account.0 {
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
                    // Without a username the bearer is the only authority available.
                    let owner = match user {
                        Some(user) => format!("user/{user}"),
                        None => format!("bearer/{}", vault::hash(secret.as_bytes())),
                    };
                    Ok(Some(vault::hash(
                        serde_json::to_vec(&(bound, owner)).map_err(|_| SyncError::InvalidData)?,
                    )))
                }
            }
        })
    }
    fn open<'a>(
        &'a self,
        destination: &'a Destination,
        vault: &'a str,
    ) -> BoxFuture<'a, Result<Self::Dav, SyncError>> {
        Box::pin(async move {
            let directory = match destination {
                Destination::Official => self
                    .login
                    .session()
                    .await?
                    .directory(vault)
                    .map_err(error)?,
                Destination::WebDav { endpoint, account } => {
                    if account.slot() != self.account.0 {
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
    fn account(&self) -> BoxFuture<'_, Result<Option<SyncAccount>, SyncError>> {
        Box::pin(self.login.account())
    }
    fn sign_in(&self, action: SyncSignIn) -> BoxFuture<'_, Result<SyncSignInStatus, SyncError>> {
        Box::pin(self.login.act(action))
    }
    fn confirm_sign_in(
        &self,
        flow: SyncFlowId,
        owner: Option<String>,
    ) -> BoxFuture<'_, Result<(), SyncError>> {
        Box::pin(self.login.confirm(flow, owner))
    }
    fn probe<'a>(&'a self, encoded: &'a [u8]) -> BoxFuture<'a, Result<(), SyncError>> {
        Box::pin(async move {
            let (endpoint, username, secret): (&str, Option<String>, String) =
                serde_json::from_slice(encoded).map_err(|_| SyncError::InvalidData)?;
            let secret = Zeroizing::new(secret);
            let test = custom(endpoint, "openless-check", username.as_deref(), &secret)?;
            test.probe_capabilities().await.map_err(error)
        })
    }
    fn disconnect(&self, logout: bool) -> BoxFuture<'_, Result<(), SyncError>> {
        Box::pin(self.login.disconnect(logout))
    }
}

// Resolve the transport only when the engine actually needs it. Pairing challenges,
// conflict resolution and local status never require network access.
pub(crate) struct Authorized<'a, F: Directories> {
    pub actor: &'a SyncAdapter<F>,
    pub consent: &'a Consent,
    pub vault: String,
    pub owner: Option<String>,
    pub dav: tokio::sync::OnceCell<F::Dav>,
    pub failure: std::sync::OnceLock<SyncError>,
}
impl<F: Directories> Authorized<'_, F> {
    async fn directory(&self) -> engine::Result<&F::Dav> {
        let result = async {
            self.actor.accepted(self.consent).await?;
            if let Some(owner) = &self.owner
                && self
                    .actor
                    .factory
                    .principal(&self.consent.0.config.destination)
                    .await?
                    .as_ref()
                    != Some(owner)
            {
                return Err(SyncError::Authentication);
            }
            // Account resolution may suspend for protected storage. A cached
            // directory still needs authority immediately before the request.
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

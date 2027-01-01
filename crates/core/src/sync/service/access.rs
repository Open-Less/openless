use super::*;
use crate::BackendError;
use openless_sync_client::{Directory, Fault, Read, Result as DavResult};
use serde::Deserialize;

const DEVICE: &str = "sync.device_seed";
const DAV: &str = "sync.dav_password";
const SESSION: &str = "sync.session_token";

#[derive(Serialize, Deserialize, zeroize::ZeroizeOnDrop)]
struct DavLogin {
    url: String,
    username: String,
    password: String,
}
impl DavLogin {
    fn directory(&self, vault: &str) -> SyncResult<HttpWebDavDirectory> {
        Ok(if self.username.is_empty() {
            HttpWebDavDirectory::custom_bearer(&self.url, vault, &self.password)?
        } else {
            HttpWebDavDirectory::basic(&self.url, vault, &self.username, &self.password)?
        })
    }
}
fn broker() -> SyncResult<OfficialAuthBrokerClient> {
    #[cfg(test)]
    if let Ok(origin) = crate::sync::TEST_BROKER_ORIGIN.try_with(Clone::clone) {
        return Ok(OfficialAuthBrokerClient::with_loopback_origin(&origin)?);
    }
    Ok(OfficialAuthBrokerClient::new()?)
}
fn validate(scopes: &Scopes) -> SyncResult<()> {
    if !scopes.contains(&SyncScope::Core) {
        return Err(error("core_required"));
    }
    Ok(())
}
// Directory can report only protocol faults. Preserve the specific account or
// credential failure for the enclosing operation without changing wire errors.
tokio::task_local! {
    static SESSION_ERROR: std::cell::RefCell<Option<BackendError>>;
}

pub(super) async fn with_session_errors<T>(
    request: impl Future<Output = DavResult<T>>,
) -> SyncResult<T> {
    SESSION_ERROR
        .scope(Default::default(), async {
            request.await.map_err(|fault| {
                SESSION_ERROR
                    .with(|slot| slot.take())
                    .unwrap_or_else(|| dav_error(fault))
            })
        })
        .await
}

fn dav_error(fault: Fault) -> BackendError {
    match fault {
        Fault::Status(401 | 403) => error("dav_access_denied"),
        _ => fault.into(),
    }
}

fn session_fault(cause: BackendError) -> Fault {
    let _ = SESSION_ERROR.try_with(|slot| slot.replace(Some(cause)));
    Fault::State
}

#[derive(Deserialize)]
struct SessionOwner {
    #[serde(rename = "tenantId")]
    tenant_id: String,
}

struct OfficialLogin {
    github: Arc<GithubIdentity>,
    credentials: Arc<dyn CredentialStore>,
}

impl OfficialLogin {
    async fn exchange(
        &self,
        expected_tenant: Option<&str>,
        probe: bool,
    ) -> SyncResult<AuthSession> {
        let token = self.github.read_access_token().await.map_err(|cause| {
            if cause == GithubIdentity::authentication_required() {
                error("sign_in_required")
            } else {
                error("secure_storage_denied")
            }
        })?;
        let broker = broker()?;
        if probe {
            broker.capabilities().await.map_err(dav_error)?;
        }
        let session = broker
            .github(Zeroizing::new(token.into_exposed()), None)
            .await?;
        let saved = async {
            if expected_tenant.is_some_and(|tenant| tenant != session.tenant_id()) {
                return Err(error("account_changed"));
            }
            if probe {
                session
                    .directory("openless_probe")?
                    .probe_capabilities()
                    .await
                    .map_err(dav_error)?;
            }
            let raw = session.protected_export()?;
            self.credentials
                .write_sync_secret(
                    SyncSecretAccount::new(SESSION)?,
                    SecretValue::new(raw.to_string()),
                )
                .await
                .map_err(|_| error("secure_storage_denied"))
        }
        .await;
        if let Err(cause) = saved {
            let _ = broker.logout(&session).await;
            return Err(cause);
        }
        Ok(session)
    }
}

struct Renewal {
    login: OfficialLogin,
    tenant: String,
    vault: String,
    // Concurrent operations on a single actor share one retry budget.
    updated: tokio::sync::OnceCell<SyncResult<HttpWebDavDirectory>>,
}

impl Renewal {
    async fn refresh(&self) -> DavResult<HttpWebDavDirectory> {
        self.updated
            .get_or_init(|| async {
                let session = self.login.exchange(Some(&self.tenant), false).await?;
                Ok(session.directory(&self.vault)?)
            })
            .await
            .clone()
            .map_err(session_fault)
    }
}

pub(super) struct SessionDirectory {
    initial: Option<HttpWebDavDirectory>,
    renewal: Option<Box<Renewal>>,
}

impl SessionDirectory {
    pub(super) fn offline() -> Self {
        Self {
            initial: None,
            renewal: None,
        }
    }

    async fn send<T, F>(&self, request: impl Fn(HttpWebDavDirectory) -> F) -> DavResult<T>
    where
        F: Future<Output = DavResult<T>>,
    {
        let initial = self.initial.as_ref().ok_or(Fault::Offline)?;
        let Some(renewal) = &self.renewal else {
            return request(initial.clone()).await;
        };
        if let Some(updated) = renewal.updated.get() {
            return request(updated.clone().map_err(session_fault)?).await;
        }
        match request(initial.clone()).await {
            // Replay exactly the rejected DAV request, including the original
            // conditional headers, body and path. Never replay a whole engine action.
            Err(Fault::Status(401)) => request(Box::pin(renewal.refresh()).await?).await,
            result => result,
        }
    }

    async fn probe_capabilities(&self) -> DavResult<()> {
        self.send(|dav| async move { dav.probe_capabilities().await })
            .await
    }
}

impl Directory for SessionDirectory {
    async fn mkcol(&self) -> DavResult<()> {
        self.send(|dav| async move { dav.mkcol().await }).await
    }
    async fn propfind_depth0(&self) -> DavResult<()> {
        self.send(|dav| async move { dav.propfind_depth0().await })
            .await
    }
    async fn get(&self, path: &str, tag: Option<&str>) -> DavResult<Read> {
        self.send(|dav| async move { dav.get(path, tag).await })
            .await
    }
    async fn put_create_only(&self, path: &str, bytes: &[u8]) -> DavResult<String> {
        self.send(|dav| async move { dav.put_create_only(path, bytes).await })
            .await
    }
    async fn put_if_match(&self, path: &str, tag: &str, bytes: &[u8]) -> DavResult<String> {
        self.send(|dav| async move { dav.put_if_match(path, tag, bytes).await })
            .await
    }
    async fn delete_if_match(&self, path: &str, tag: &str) -> DavResult<()> {
        self.send(|dav| async move { dav.delete_if_match(path, tag).await })
            .await
    }
}

impl SyncService {
    async fn write_secret(&self, account: &str, value: String) -> SyncResult<()> {
        self.credentials
            .write_sync_secret(SyncSecretAccount::new(account)?, SecretValue::new(value))
            .await
            .map_err(|_| error("secure_storage_denied"))
    }
    async fn read_secret(&self, account: &str) -> SyncResult<SecretValue> {
        self.credentials
            .read_sync_secret(SyncSecretAccount::new(account)?)
            .await
            .map_err(|_| error("secure_storage_denied"))?
            .ok_or_else(|| error("recovery_required"))
    }
    fn official_login(&self) -> OfficialLogin {
        OfficialLogin {
            github: self.github.clone(),
            credentials: self.credentials.clone(),
        }
    }
    async fn issue_session(
        &self,
        expected_tenant: Option<&str>,
        probe: bool,
    ) -> SyncResult<AuthSession> {
        let mut cancel = self.cancel.subscribe();
        let login = self.official_login();
        tokio::select! {
            biased;
            _=cancel.changed()=>Err(error("cancelled")),
            result=Box::pin(login.exchange(expected_tenant,probe))=>result,
        }
    }
    async fn directory(&self, mode: SyncMode, vault: &str) -> SyncResult<SessionDirectory> {
        match mode {
            SyncMode::Disabled => Err(error("configure_first")),
            SyncMode::OfficialWebDav => {
                let raw = self.read_secret(SESSION).await?;
                match AuthSession::from_broker_response(raw.expose_secret().as_bytes())
                    .and_then(|s| Ok((s.directory(vault)?, s)))
                {
                    Ok((dav, session)) => Ok(SessionDirectory {
                        initial: Some(dav),
                        renewal: Some(Box::new(Renewal {
                            login: self.official_login(),
                            tenant: session.tenant_id().to_owned(),
                            vault: vault.to_owned(),
                            updated: Default::default(),
                        })),
                    }),
                    Err(Fault::State) => {
                        // The broker parser has already validated all grant fields
                        // before rejecting the expiry. Never trust a malformed grant.
                        let owner: SessionOwner = parse(raw.expose_secret())?;
                        let session = self.issue_session(Some(&owner.tenant_id), false).await?;
                        Ok(SessionDirectory {
                            initial: Some(session.directory(vault)?),
                            renewal: None,
                        })
                    }
                    Err(e) => Err(e.into()),
                }
            }
            SyncMode::CustomWebDav => {
                let dav = parse::<DavLogin>(self.read_secret(DAV).await?.expose_secret())?
                    .directory(vault)?;
                Ok(SessionDirectory {
                    initial: Some(dav),
                    renewal: None,
                })
            }
        }
    }
    pub(crate) async fn probe(
        &self,
        url: String,
        username: String,
        password: String,
    ) -> SyncResult<ProbeState> {
        let login = DavLogin {
            url,
            username,
            password,
        };
        self.network(login.directory("openless_probe")?.probe_capabilities())
            .await?;
        Ok(ProbeState::Passed)
    }
    pub(crate) async fn configure(
        &self,
        custom: Option<(String, String, String)>,
        scopes: Scopes,
    ) -> SyncResult<SyncStatus> {
        validate(&scopes)?;
        let mut old = self.status();
        if old.warning_code.as_deref() == Some("cleanup_pending") {
            return Err(error("cleanup_pending"));
        }
        let renew = old.mode == SyncMode::OfficialWebDav && custom.is_none();
        if renew {
            if old.scopes != scopes {
                return Err(error("scope_changed"));
            }
        } else if old.mode != SyncMode::Disabled || old.state == SyncState::NeedsRecovery {
            return Err(error("disconnect_first"));
        }
        let mode = if let Some((url, username, password)) = custom {
            let login = DavLogin {
                url,
                username,
                password,
            };
            self.network(login.directory("openless_probe")?.probe_capabilities())
                .await?;
            self.write_secret(DAV, json(&login)?).await?;
            SyncMode::CustomWebDav
        } else {
            // Re-authorizing an expired session may only renew the same tenant.
            // Changing destination requires a separate, explicit disconnect.
            let previous = if renew {
                match self.read_secret(SESSION).await {
                    Ok(secret) => Some(secret),
                    Err(cause)
                        if old.device_id.is_none() && cause.message == "recovery_required" =>
                    {
                        None
                    }
                    Err(cause) => return Err(cause),
                }
            } else {
                None
            };
            let owner = previous
                .as_ref()
                .map(|v| parse::<SessionOwner>(v.expose_secret()))
                .transpose()?;
            let session = self
                .issue_session(owner.as_ref().map(|o| o.tenant_id.as_str()), true)
                .await?;
            if let Some(previous) = previous {
                if let Ok(prior) =
                    AuthSession::from_broker_response(previous.expose_secret().as_bytes())
                {
                    if prior.session_id() != session.session_id() {
                        let _ = broker()?.logout(&prior).await;
                    }
                }
                old.probe = ProbeState::Passed;
                if old.state != SyncState::Locked {
                    old.set_idle();
                }
                return self.save(old);
            }
            SyncMode::OfficialWebDav
        };
        self.save(SyncStatus {
            mode,
            scopes,
            probe: ProbeState::Passed,
            ..Default::default()
        })
    }
    pub(super) async fn disconnect(&self) -> SyncResult<SyncStatus> {
        let previous = load(&self.path)?.status;
        let mut status = SyncStatus::default();
        if previous.mode == SyncMode::OfficialWebDav
            || previous.error_code.as_deref() == Some("session_revocation_unconfirmed")
        {
            let logout = async {
                // Disconnect never creates a fresh session just to revoke it.
                let raw = self.read_secret(SESSION).await?;
                let session = AuthSession::from_broker_response(raw.expose_secret().as_bytes())?;
                self.network(broker()?.logout(&session)).await
            }
            .await;
            if logout.is_err() {
                status.warning_code = Some("session_revocation_unconfirmed".into())
            }
        }
        self.seed.lock().take();
        let mut pending = status.clone();
        pending.warning_code = Some("cleanup_pending".into());
        pending.error_code = status.warning_code.clone();
        self.persist(pending, true)?;
        let mut failed = false;
        for account in [DEVICE, DAV, SESSION] {
            failed |= self
                .credentials
                .remove_sync_secret(SyncSecretAccount::new(account)?)
                .await
                .is_err();
        }
        if failed {
            return Err(error("cleanup_pending"));
        }
        self.save(status)
    }
    async fn read_seed(&self, pass: Option<String>) -> SyncResult<Secret> {
        let raw = self.read_secret(DEVICE).await?;
        let (kind, data) = raw
            .expose_secret()
            .split_once('.')
            .ok_or_else(|| error("recovery_required"))?;
        let bytes = Zeroizing::new(vault::decode(data)?);
        let seed = match kind {
            "locked" => {
                let pass = Zeroizing::new(pass.ok_or_else(|| error("unlock_required"))?);
                vault::unlock(pass.as_bytes(), &bytes, &self.address()?.vault)
                    .map_err(|_| error("wrong_passphrase"))?
            }
            "plain" => Zeroizing::new(vault::fixed(&bytes)?),
            _ => return Err(error("recovery_required")),
        };
        if Some(DeviceIdentity::from_seed(&seed)?.id) != self.status().device_id {
            return Err(error("recovery_required"));
        }
        Ok(seed)
    }
    pub(super) async fn save_seed(
        &self,
        seed: Secret,
        pass: Option<String>,
        addr: &Address,
    ) -> SyncResult<()> {
        let value = if let Some(pass) = pass {
            let pass = Zeroizing::new(pass);
            format!(
                "locked.{}",
                vault::encode(
                    vault::lock(pass.as_bytes(), &seed, &addr.vault)
                        .map_err(|_| error("invalid_passphrase"))?
                )
            )
        } else {
            format!("plain.{}", vault::encode(seed.as_ref()))
        };
        self.write_secret(DEVICE, value).await?;
        *self.seed.lock() = Some(seed);
        Ok(())
    }
    pub(crate) async fn unlock(
        &self,
        pass: Option<String>,
        change: Option<Option<String>>,
    ) -> SyncResult<SyncStatus> {
        let mut s = self.status();
        let addr = self.address()?;
        let seed = self.read_seed(pass).await?;
        if let Some(new) = change {
            s.passphrase_required = new.is_some();
            self.save_seed(seed, new, &addr).await?;
        } else {
            *self.seed.lock() = Some(seed);
        }
        s.set_idle();
        self.save(s)
    }
    pub(crate) fn lock(&self) -> SyncResult<SyncStatus> {
        let mut s = self.status();
        self.address()?;
        self.seed.lock().take();
        s.state = SyncState::Locked;
        s.error_code = None;
        self.save(s)
    }
    pub(super) fn address(&self) -> SyncResult<Address> {
        parse(
            self.status()
                .vault_address
                .as_deref()
                .ok_or_else(|| error("vault_required"))?,
        )
    }
    pub(super) async fn active_seed(&self) -> SyncResult<Secret> {
        let cached = self.seed.lock().clone();
        let s = self.status();
        match cached {
            Some(seed) => Ok(seed),
            None if s.state == SyncState::Locked || s.passphrase_required => {
                Err(error("unlock_required"))
            }
            None => self.read_seed(None).await,
        }
    }
    pub(super) async fn actor(&self) -> SyncResult<Actor> {
        let s = self.status();
        let address = self.address()?;
        let seed = self.active_seed().await?;
        let directory = self.directory(s.mode, &address.vault).await?;
        if s.probe != ProbeState::Passed {
            self.network(directory.probe_capabilities()).await?;
            self.save(SyncStatus {
                probe: ProbeState::Passed,
                ..s.clone()
            })?;
        }
        self.attach(directory, &seed)
    }
    pub(super) fn attach(&self, directory: SessionDirectory, seed: &Secret) -> SyncResult<Actor> {
        let address = self.address()?;
        let s = self.status();
        use sha2::{Digest, Sha256};
        let key = Sha256::new()
            .chain_update(b"openless.local-ledger")
            .chain_update(seed.as_ref())
            .finalize()
            .into();
        let ledger = Ledger::open(&store::database_path(&self.path), key)?;
        Ok(SyncEngine::attach(
            ledger,
            directory,
            address,
            DeviceIdentity::from_seed(seed)?,
            s.scopes,
        )?)
    }
    pub(super) async fn bind(&self, address: Address, pass: Option<String>) -> SyncResult<Actor> {
        let mut s = self.status();
        if s.mode == SyncMode::Disabled {
            return Err(error("configure_first"));
        }
        if s.device_id.is_some() {
            return Err(error("disconnect_first"));
        }
        store::require_sync_ready(&self.path).map_err(|_| error("recovery_required"))?;
        let dir = self.directory(s.mode, &address.vault).await?;
        self.network(dir.probe_capabilities()).await?;
        let (who, seed) = DeviceIdentity::generate()?;
        s.device_id = Some(who.id);
        s.vault_address = Some(json(&address)?);
        s.vault_fingerprint = Some(address.root.clone());
        s.passphrase_required = pass.is_some();
        s.probe = ProbeState::Passed;
        s.set_idle();
        self.save_seed(seed, pass, &address).await?;
        self.save(s)?;
        self.actor().await
    }
    pub(crate) async fn set_scopes(&self, scopes: Scopes) -> SyncResult<SyncStatus> {
        validate(&scopes)?;
        let mut s = self.status();
        if s.mode == SyncMode::Disabled {
            return Err(error("configure_first"));
        }
        if s.device_id.is_some() {
            let mut actor = self.actor().await?;
            actor.set_scopes(scopes.clone())?;
            (s.pending_changes, s.conflict_count) = actor.local.counts(&scopes)?;
        }
        s.scopes = scopes;
        s.set_idle();
        self.save(s)
    }
}

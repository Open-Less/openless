use openless_adapter_sync::{Directories, SyncAdapter};
use openless_credentials_contract::*;
use openless_sync_client as wire;
use openless_sync_contract::*;
use openless_values::*;
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex},
};

pub fn input(bytes: &[u8]) -> ProtectedInput {
    ProtectedInput(bytes.into())
}
pub fn device_ref() -> CredentialRef {
    CredentialRef("device".into())
}
pub fn consent(scopes: &[Scope]) -> Consent {
    Consent(DisclosureProposal {
        revision: Revision(1),
        disclosure: Revision(1),
        config: SyncConfig {
            destination: Destination::Official,
            scopes: scopes.iter().copied().collect(),
        },
    })
}
#[derive(Default)]
pub struct Vault(Mutex<HashMap<CredentialRef, Vec<u8>>>);
impl Vault {
    pub fn empty(&self) -> bool {
        self.0.lock().unwrap().is_empty()
    }
}
impl CredentialVault for Vault {
    fn belongs_to(&self, purpose: SecretPurpose, reference: &CredentialRef) -> bool {
        match purpose {
            SecretPurpose::SyncAccount => reference.slot() == "dav",
            SecretPurpose::SyncDevice => reference.slot() == "device",
            _ => false,
        }
    }
    fn store(
        &self,
        purpose: SecretPurpose,
        value: ProtectedInput,
    ) -> VaultResult<'_, CredentialRef> {
        Box::pin(async move {
            let reference = match purpose {
                SecretPurpose::SyncDevice => device_ref(),
                SecretPurpose::SyncAccount => CredentialRef("dav".into()),
                _ => panic!("unexpected credential"),
            };
            self.0
                .lock()
                .unwrap()
                .insert(reference.clone(), value.0.into());
            Ok(reference)
        })
    }
    fn resolve(&self, key: CredentialRef) -> VaultResult<'_, ProtectedValue> {
        Box::pin(async move {
            self.0
                .lock()
                .unwrap()
                .get(&key)
                .cloned()
                .map(|v| ProtectedValue(v.into()))
                .ok_or(CredentialError::Missing)
        })
    }
    fn remove(&self, key: CredentialRef) -> VaultResult<'_, ()> {
        Box::pin(async move {
            self.0.lock().unwrap().remove(&key);
            Ok(())
        })
    }
}
pub struct Device {
    pub store: Arc<Store>,
    pub vault: Arc<Vault>,
    pub adapter: SyncAdapter<Server>,
}
impl Device {
    pub fn new(server: &Server) -> Self {
        let store = Arc::new(Store::default());
        let vault = Arc::new(Vault::default());
        let adapter = SyncAdapter::new(
            store.clone(),
            vault.clone(),
            device_ref(),
            Revision(1),
            server.clone(),
        );
        Self {
            store,
            vault,
            adapter,
        }
    }
    pub async fn accept(&self, scopes: &[Scope]) {
        let (rev, _) = SyncPreferences::load(&*self.store).await.unwrap();
        self.store
            .save(rev, SyncSettings::Accepted(consent(scopes)))
            .await
            .unwrap();
    }
    pub async fn run(&self, op: SyncOperation) -> Result<SyncOutcome, SyncError> {
        let c = match SyncPreferences::load(&*self.store).await.unwrap().1 {
            SyncSettings::Accepted(c) => c,
            _ => consent(&[Scope::Core]),
        };
        self.adapter.execute(OperationId(1), c, op).await
    }
}
#[derive(Clone, Default)]
pub struct Server(Arc<Mutex<Remote>>);
#[derive(Default)]
struct Remote {
    opens: usize,
    account: Option<String>,
    etag: u64,
    files: BTreeMap<String, (String, Vec<u8>)>,
    interrupt: bool,
    pause: Option<Arc<Store>>,
    during_identity: Option<Arc<Store>>,
}
pub struct Collection(Server, String);
impl Directories for Server {
    type Dav = Collection;
    fn principal<'a>(
        &'a self,
        _destination: &'a Destination,
    ) -> BoxFuture<'a, Result<Option<String>, SyncError>> {
        Box::pin(async move {
            let pause = {
                let mut remote = self.0.lock().unwrap();
                if remote.etag > 0 {
                    remote.during_identity.take()
                } else {
                    None
                }
            };
            if let Some(store) = pause {
                let (revision, _) = SyncPreferences::load(&*store).await?;
                store
                    .save(revision, SyncSettings::Pending(consent(&[Scope::Core]).0))
                    .await?;
            }
            Ok(Some(
                self.0
                    .lock()
                    .unwrap()
                    .account
                    .clone()
                    .unwrap_or_else(|| "original".into()),
            ))
        })
    }
    fn open<'a>(
        &'a self,
        _: &'a Destination,
        vault: &'a str,
    ) -> BoxFuture<'a, Result<Collection, SyncError>> {
        Box::pin(async move {
            self.0.lock().unwrap().opens += 1;
            Ok(Collection(self.clone(), vault.into()))
        })
    }
}
impl Server {
    pub fn contains_private(&self, phrase: &[u8]) -> bool {
        self.0
            .lock()
            .unwrap()
            .files
            .values()
            .any(|(_, bytes)| bytes.windows(phrase.len()).any(|part| part == phrase))
    }
    pub fn pause_during_identity(&self, store: Arc<Store>) {
        self.0.lock().unwrap().during_identity = Some(store);
    }
    pub fn pause_after_upload(&self, store: Arc<Store>) {
        self.0.lock().unwrap().pause = Some(store);
    }
    pub fn writes(&self) -> u64 {
        self.0.lock().unwrap().etag
    }
    pub fn set_account(&self, value: &str) {
        self.0.lock().unwrap().account = Some(value.to_owned())
    }
    pub fn opens(&self) -> usize {
        self.0.lock().unwrap().opens
    }
    pub fn interrupt(&self) {
        self.0.lock().unwrap().interrupt = true;
    }
}
impl Collection {
    fn put(&self, path: &str, tag: Option<&str>, bytes: &[u8]) -> wire::Result<String> {
        let mut s = self.0.0.lock().unwrap();
        let key = format!("{}/{path}", self.1);
        if s.files.get(&key).map(|(etag, _)| etag.as_str()) != tag {
            return Err(wire::Fault::Precondition);
        }
        s.etag += 1;
        let next = format!("\"{}\"", s.etag);
        s.files.insert(key, (next.clone(), bytes.to_vec()));
        if tag.is_some() && std::mem::take(&mut s.interrupt) {
            return Err(wire::Fault::Offline);
        }
        Ok(next)
    }
}
impl wire::Directory for Collection {
    async fn mkcol(&self) -> wire::Result<()> {
        Ok(())
    }
    async fn propfind_depth0(&self) -> wire::Result<()> {
        Ok(())
    }
    async fn get(&self, path: &str, known: Option<&str>) -> wire::Result<wire::Read> {
        Ok(
            match self
                .0
                .0
                .lock()
                .unwrap()
                .files
                .get(&format!("{}/{path}", self.1))
            {
                None => wire::Read::Missing,
                Some((tag, _)) if Some(tag.as_str()) == known => wire::Read::Unchanged,
                Some((tag, bytes)) => wire::Read::Found {
                    tag: tag.clone(),
                    bytes: bytes.clone(),
                },
            },
        )
    }
    async fn put_create_only(&self, path: &str, bytes: &[u8]) -> wire::Result<String> {
        let result = self.put(path, None, bytes);
        let pause = self.0.0.lock().unwrap().pause.take();
        if let Some(store) = pause {
            let (revision, _) = SyncPreferences::load(&*store).await.unwrap();
            store
                .save(revision, SyncSettings::Pending(consent(&[Scope::Core]).0))
                .await
                .unwrap();
        }
        result
    }
    async fn put_if_match(&self, path: &str, tag: &str, bytes: &[u8]) -> wire::Result<String> {
        self.put(path, Some(tag), bytes)
    }
    async fn delete_if_match(&self, _: &str, _: &str) -> wire::Result<()> {
        Err(wire::Fault::Missing)
    }
}
mod store;
pub use store::Store;

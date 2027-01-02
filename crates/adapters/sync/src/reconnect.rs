//! Replacing a locked local identity requires two separate user actions.
//! Verify the recovery material against the current signed anchor before
//! removing a binding. Rejoin only through a newly accepted destination.
use super::*;
use std::time::Duration;
use tokio::time::Instant;

const LIFETIME: Duration = Duration::from_secs(10 * 60);
type Private = Zeroizing<Vec<u8>>;

fn keep(input: ProtectedInput) -> Private {
    Zeroizing::new(input.0.into_vec())
}
fn take(mut input: Private) -> ProtectedInput {
    ProtectedInput(std::mem::take(&mut *input).into())
}

struct Pending {
    token: ReconnectToken,
    expires: Instant,
    revision: Revision,
    owner: String,
    destination: Destination,
    phrase: Private,
    receipt: Option<Private>,
    passphrase: Option<Private>,
}

#[derive(Default)]
pub(super) struct Reconnect(Arc<std::sync::Mutex<Option<Pending>>>);
impl Reconnect {
    fn guard(&self) -> std::sync::MutexGuard<'_, Option<Pending>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn owner(&self) -> Option<String> {
        self.guard()
            .as_ref()
            .filter(|p| p.expires > Instant::now())
            .map(|p| p.owner.clone())
    }
    pub fn clear(&self) {
        self.guard().take();
    }
    pub fn discard(&self, token: ReconnectToken) -> Result<(), SyncError> {
        self.guard()
            .take_if(|p| p.token == token)
            .map(|_| ())
            .ok_or(SyncError::Missing)
    }
    fn remember(&self, pending: Pending) {
        let token = pending.token;
        let expires = pending.expires;
        *self.guard() = Some(pending);
        let state = Arc::downgrade(&self.0);
        tokio::spawn(async move {
            tokio::time::sleep_until(expires).await;
            if let Some(state) = state.upgrade() {
                state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take_if(|item| item.token == token);
            }
        });
    }
    fn consume(
        &self,
        token: ReconnectToken,
        revision: Revision,
        owner: &str,
        destination: &Destination,
    ) -> Result<SyncOperation, SyncError> {
        let mut slot = self.guard();
        let p = slot
            .as_ref()
            .filter(|p| p.token == token)
            .ok_or(SyncError::Missing)?;
        if p.expires <= Instant::now() {
            slot.take();
            return Err(SyncError::Missing);
        }
        let same = match (&p.destination, destination) {
            (Destination::Official, Destination::Official) => true,
            (
                Destination::WebDav { endpoint: old, .. },
                Destination::WebDav { endpoint: new, .. },
            ) => old == new,
            _ => false,
        };
        if !same || owner != p.owner || revision <= p.revision {
            return Err(SyncError::Conflict);
        }
        let p = slot.take().ok_or(SyncError::Missing)?;
        Ok(SyncOperation::RecoverWithReceipt {
            phrase: take(p.phrase),
            receipt: p.receipt.map(take),
            passphrase: p.passphrase.map(take),
        })
    }
}

impl<F: Directories> SyncAdapter<F> {
    pub(super) async fn check_recovery(
        &self,
        c: &Consent,
        binding: SyncBinding,
        phrase: ProtectedInput,
        receipt: Option<ProtectedInput>,
        passphrase: Option<ProtectedInput>,
    ) -> Result<SyncOutcome, SyncError> {
        let phrase = keep(phrase);
        let passphrase = passphrase.map(keep);
        let receipt = receipt.map(keep);
        if passphrase
            .as_ref()
            .is_some_and(|v| !(12..=512).contains(&v.len()))
            || phrase.len() > 4096
            || receipt.as_ref().is_some_and(|v| v.len() > 64 * 1024)
        {
            return Err(SyncError::InvalidData);
        }
        let (revision, settings) = self.preferences.load().await?;
        if revision != binding.revision
            || !matches!(&settings,SyncSettings::Accepted(active) if active==c)
        {
            return Err(SyncError::Conflict);
        }
        let config = &c.0.config;
        let ledger = self.ledger(&config.scopes);
        if ledger.generation().map_err(error)? != binding.generation.0
            || !self.device.exists().await?
        {
            return Err(SyncError::Conflict);
        }
        if ledger.load_intent().map_err(error)?.is_some() {
            return Err(SyncError::Busy);
        }
        let anchor = ledger.anchor().map_err(error)?.ok_or(SyncError::Missing)?;
        let owner = self
            .factory
            .principal(&config.destination)
            .await?
            .ok_or(SyncError::Authentication)?;
        if self
            .device
            .owner()
            .await?
            .as_ref()
            .is_some_and(|expected| expected != &owner)
        {
            return Err(SyncError::Authentication);
        }
        let root = engine::RecoveryRoot::from_phrase(
            std::str::from_utf8(&phrase).map_err(|_| SyncError::InvalidData)?,
        )
        .map_err(protocol_error)?;
        let address = root.address().map_err(protocol_error)?;
        let file = Tip::locator(&anchor.head).map_err(protocol_error)?;
        let epoch =
            Epoch::read(&address, root.device(), file, anchor.grants).map_err(protocol_error)?;
        Tip::open(&address, &epoch, &anchor.head).map_err(protocol_error)?;
        if let Some(receipt) = &receipt {
            let receipt: engine::ApprovalReceipt =
                serde_json::from_slice(receipt).map_err(|_| SyncError::InvalidData)?;
            receipt
                .verify_anchor(&address, &epoch)
                .map_err(protocol_error)?;
        }
        self.reset(settings, binding).await?;
        let token = ReconnectToken(uuid::Uuid::new_v4().into_bytes());
        self.reconnect.remember(Pending {
            token,
            expires: Instant::now() + LIFETIME,
            revision,
            owner,
            destination: config.destination.clone(),
            phrase,
            receipt,
            passphrase,
        });
        Ok(SyncOutcome::RecoveryChecked {
            token,
            valid_for: LIFETIME,
        })
    }
    pub(super) async fn complete_recovery(
        &self,
        c: &Consent,
        token: ReconnectToken,
    ) -> Result<SyncOperation, SyncError> {
        let (revision, settings) = self.preferences.load().await?;
        let config = &c.0.config;
        if !matches!(&settings,SyncSettings::Accepted(active) if active==c)
            || self.device.exists().await?
            || self.data.head(&config.scopes)?.anchor.is_some()
        {
            return Err(SyncError::Conflict);
        }
        let owner = self
            .factory
            .principal(&config.destination)
            .await?
            .ok_or(SyncError::Authentication)?;
        self.reconnect
            .consume(token, revision, &owner, &config.destination)
    }
}

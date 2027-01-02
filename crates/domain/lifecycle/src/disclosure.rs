use openless_sync_contract::{
    Consent, DisclosureProposal, SyncError, SyncPreferences, SyncSettings,
};
use openless_values::Revision;

/// Commit only what the caller actually reviewed. A concurrent reconfiguration
/// invalidates the write even if its disclosure text has not changed.
pub async fn accept_disclosure(
    store: &dyn SyncPreferences,
    reviewed: &DisclosureProposal,
    current_text: Revision,
) -> Result<Consent, SyncError> {
    let (revision, settings) = store.load().await?;
    match settings {
        SyncSettings::Pending(proposal)
            if proposal == *reviewed && proposal.disclosure == current_text =>
        {
            let consent = Consent(proposal);
            store
                .save(revision, SyncSettings::Accepted(consent.clone()))
                .await?;
            Ok(consent)
        }
        _ => Err(SyncError::ConsentRequired),
    }
}

/// Reload for each scheduled operation to honor disconnects and disclosure revisions.
pub async fn current_consent(
    store: &dyn SyncPreferences,
    current_text: Revision,
) -> Result<Consent, SyncError> {
    match store.load().await?.1 {
        SyncSettings::Accepted(consent) if consent.0.disclosure == current_text => Ok(consent),
        _ => Err(SyncError::ConsentRequired),
    }
}

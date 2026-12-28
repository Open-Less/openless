//! Each projection owns a local journal namespace. Its authenticated scope
//! survives a crash, so recovery uses the selection that prepared the journal,
//! even if host settings have changed. Existing migration journals stay full.
use super::{CoreSyncStore, SyncScope};
use crate::local_documents::DocumentKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NativeSelection {
    pub history: bool,
    pub credentials: bool,
}

const CORE: &str = "00000000-0000-4000-8000-000000000010";
const WITH_HISTORY: &str = "00000000-0000-4000-8000-000000000011";
const WITH_CREDENTIALS: &str = "00000000-0000-4000-8000-000000000012";
const ALL: &str = "00000000-0000-4000-8000-000000000013";

impl NativeSelection {
    pub(super) const FULL: Self = Self {
        history: true,
        credentials: true,
    };

    fn journal_id(self) -> &'static str {
        match (self.history, self.credentials) {
            (false, false) => CORE,
            (true, false) => WITH_HISTORY,
            (false, true) => WITH_CREDENTIALS,
            (true, true) => ALL,
        }
    }

    pub(super) fn permits(self, kind: DocumentKind) -> bool {
        match kind {
            DocumentKind::History | DocumentKind::Activity => self.history,
            DocumentKind::Channels | DocumentKind::ProviderCredentials => self.credentials,
            _ => true,
        }
    }
}

impl CoreSyncStore {
    pub(crate) fn projection_scope(&self, selection: NativeSelection) -> SyncScope {
        SyncScope {
            vault_id: selection.journal_id().into(),
            ..self.local_bundle_scope()
        }
    }

    pub(super) fn selection(&self, scope: &SyncScope) -> NativeSelection {
        let selection = match scope.vault_id.as_str() {
            CORE => NativeSelection {
                history: false,
                credentials: false,
            },
            WITH_HISTORY => NativeSelection {
                history: true,
                credentials: false,
            },
            WITH_CREDENTIALS => NativeSelection {
                history: false,
                credentials: true,
            },
            _ => return NativeSelection::FULL,
        };
        if self.projection_scope(selection) == *scope {
            selection
        } else {
            NativeSelection::FULL
        }
    }
}

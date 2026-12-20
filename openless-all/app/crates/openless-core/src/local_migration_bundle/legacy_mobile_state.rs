use crate::cloud_sync_e2ee_documents::{DocumentResult, SecretJson};

pub struct LegacyMobileMigrationSnapshot {
    pub revision: String,
    pub value: SecretJson,
}

pub trait LegacyMobileMigrationState: Send + Sync {
    fn capture(&self) -> DocumentResult<LegacyMobileMigrationSnapshot>;
    fn acquire(
        &self,
        expected_revision: Option<&str>,
    ) -> DocumentResult<Box<dyn LegacyMobileMigrationLease>>;
}

pub trait LegacyMobileMigrationLease: Send {
    fn capture(&self) -> DocumentResult<SecretJson>;
    fn replace(&mut self, value: &SecretJson) -> DocumentResult<()>;
    fn finish(&mut self, recovery_required: bool) -> DocumentResult<()>;
}

pub(crate) const LEGACY_MOBILE_SETTINGS_ID: &str = "androidPortableSettings";

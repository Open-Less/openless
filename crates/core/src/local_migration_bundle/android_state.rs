use crate::cloud_sync_e2ee_documents::{DocumentResult, SecretJson};

pub struct AndroidMigrationSnapshot {
    pub revision: String,
    pub value: SecretJson,
}

pub trait AndroidMigrationState: Send + Sync {
    fn capture(&self) -> DocumentResult<AndroidMigrationSnapshot>;
    fn acquire(
        &self,
        expected_revision: Option<&str>,
    ) -> DocumentResult<Box<dyn AndroidMigrationLease>>;
}

pub trait AndroidMigrationLease: Send {
    fn capture(&self) -> DocumentResult<SecretJson>;
    fn replace(&mut self, value: &SecretJson) -> DocumentResult<()>;
    fn finish(&mut self, recovery_required: bool) -> DocumentResult<()>;
}

pub(crate) const ANDROID_SETTINGS_ID: &str = "androidPortableSettings";

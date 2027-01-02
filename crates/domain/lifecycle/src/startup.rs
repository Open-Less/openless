use openless_lifecycle_contract::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    MacOs,
    Windows,
    Linux,
}

impl Platform {
    pub fn required_permissions(self) -> &'static [Permission] {
        use Permission::{GlobalInput, Microphone};
        match self {
            Self::MacOs => &[GlobalInput, Microphone],
            Self::Windows | Self::Linux => &[Microphone],
        }
    }
}

#[derive(Clone, Debug)]
pub struct PermissionGate {
    platform: Platform,
    observations: Vec<(Permission, Result<PermissionStatus, PlatformError>)>,
}

impl PermissionGate {
    pub async fn check(platform: Platform, manager: &dyn PermissionManager) -> Self {
        let mut access = Self {
            platform,
            observations: Vec::new(),
        };
        access.recheck(manager).await;
        access
    }

    pub fn platform(&self) -> Platform {
        self.platform
    }

    pub fn status(
        &self,
        permission: Permission,
    ) -> Option<Result<PermissionStatus, PlatformError>> {
        self.observations
            .iter()
            .find(|(p, _)| *p == permission)
            .map(|(_, s)| *s)
    }

    pub fn missing(&self) -> Vec<Permission> {
        self.platform
            .required_permissions()
            .iter()
            .copied()
            .filter(|permission| {
                !matches!(
                    self.status(*permission),
                    Some(Ok(PermissionStatus::Granted | PermissionStatus::NotRequired))
                )
            })
            .collect()
    }

    pub async fn request(
        &mut self,
        manager: &dyn PermissionManager,
        permission: Permission,
    ) -> Result<(), PlatformError> {
        // A successful prompt may precede the actual grant or require a restart.
        let result = manager.request(permission).await;
        self.recheck(manager).await;
        result.map(|_| ())
    }

    pub async fn recheck(&mut self, manager: &dyn PermissionManager) {
        self.observations.clear();
        // Document access is distinct from the input event tap. Its absence
        // allows recording with clipboard-only delivery.
        if self.platform == Platform::MacOs {
            self.observations.push((
                Permission::DocumentAccess,
                manager.status(Permission::DocumentAccess).await,
            ));
        }
        for &permission in self.platform.required_permissions() {
            self.observations
                .push((permission, manager.status(permission).await));
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum StartupError {
    Migration(MigrationError),
    Preferences(PreferenceError),
    Platform(PlatformError),
}

#[derive(Debug)]
pub struct StartupSnapshot {
    pub migration: MigrationReport,
    pub preferences: SavedPreferences,
    pub registration: RegistrationStatus,
    pub access: PermissionGate,
}

impl StartupSnapshot {
    pub async fn load(
        platform: Platform,
        defaults: Preferences,
        migration: &dyn Migration,
        store: &dyn PreferenceStore,
        manager: &dyn PermissionManager,
        registration: &dyn StartupRegistration,
    ) -> Result<Self, StartupError> {
        let migration = migration.migrate().await.map_err(StartupError::Migration)?;
        let preferences = match store.load().await.map_err(StartupError::Preferences)? {
            Some(saved) => saved,
            None => {
                let revision = store
                    .save(None, defaults.clone())
                    .await
                    .map_err(StartupError::Preferences)?;
                SavedPreferences {
                    revision,
                    settings: defaults,
                }
            }
        };
        let mut access = PermissionGate::check(platform, manager).await;
        if preferences.settings.onboarding == Onboarding::Complete
            && access.observations.iter().any(|(_, status)| {
                matches!(
                    status,
                    Ok(PermissionStatus::Denied | PermissionStatus::Restricted)
                )
            })
        {
            access.recheck(manager).await;
        }
        let registration = match registration.status().await {
            Ok(status) => status,
            Err(PlatformError::Unsupported) => RegistrationStatus::Unsupported,
            Err(error) => return Err(StartupError::Platform(error)),
        };
        Ok(Self {
            migration,
            preferences,
            registration,
            access,
        })
    }

    /// Project the initial state after loading or refreshing the startup gate.
    pub fn state(&self) -> LifecycleState {
        let missing = self.access.missing();
        if missing.is_empty() {
            LifecycleState::Running {
                preferences: self.preferences.clone(),
                pending: None,
                registration: self.registration,
                update: UpdateState::Idle,
            }
        } else {
            LifecycleState::AwaitingPermissions(missing)
        }
    }
}

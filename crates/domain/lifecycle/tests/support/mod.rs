use openless_lifecycle_contract::*;
use openless_values::{BoxFuture, LanguageTag, Revision};
use std::sync::Mutex;
mod run;
pub use run::run;

pub fn defaults() -> Preferences {
    Preferences {
        desktop: DesktopSettings::default(),
        capture: CaptureSettings::default(),
        appearance: Appearance::default(),
        language: LanguageTag("en".into()),
        launch_at_login: false,
        voice_activation: false,
        translation_language: None,
        onboarding: Onboarding::Welcome,
    }
}

#[derive(Default)]
pub struct Store(pub Mutex<Option<SavedPreferences>>);

impl PreferenceStore for Store {
    fn guide_checkpoint(&self) -> BoxFuture<'_, Result<Vec<u8>, PreferenceError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn save_guide(
        &self,
        expected: Revision,
        settings: Preferences,
        _: Vec<u8>,
    ) -> BoxFuture<'_, Result<Revision, PreferenceError>> {
        self.save(Some(expected), settings)
    }
    fn load(&self) -> BoxFuture<'_, Result<Option<SavedPreferences>, PreferenceError>> {
        Box::pin(async { Ok(self.0.lock().unwrap().clone()) })
    }
    fn save(
        &self,
        expected: Option<Revision>,
        settings: Preferences,
    ) -> BoxFuture<'_, Result<Revision, PreferenceError>> {
        Box::pin(async move {
            let mut stored = self.0.lock().unwrap();
            let current = stored.as_ref().map(|entry| entry.revision);
            if expected != current {
                return Err(PreferenceError::Conflict {
                    current: current.unwrap_or(Revision(0)),
                });
            }
            let revision = Revision(current.map_or(1, |r| r.0 + 1));
            *stored = Some(SavedPreferences { revision, settings });
            Ok(revision)
        })
    }
}

pub struct System {
    pub mic: Mutex<Result<PermissionStatus, PlatformError>>,
    pub access: Mutex<PermissionStatus>,
    pub registration: Mutex<Result<RegistrationStatus, PlatformError>>,
}

impl Default for System {
    fn default() -> Self {
        Self {
            mic: Mutex::new(Ok(PermissionStatus::Granted)),
            access: Mutex::new(PermissionStatus::Granted),
            registration: Mutex::new(Ok(RegistrationStatus::Disabled)),
        }
    }
}

impl PermissionManager for System {
    fn status(
        &self,
        permission: Permission,
    ) -> BoxFuture<'_, Result<PermissionStatus, PlatformError>> {
        Box::pin(async move {
            match permission {
                Permission::Microphone => *self.mic.lock().unwrap(),
                Permission::GlobalInput => Ok(*self.access.lock().unwrap()),
                Permission::DocumentAccess => Ok(PermissionStatus::Granted),
                _ => panic!("optional permission queried during startup"),
            }
        })
    }
    fn request(&self, _: Permission) -> BoxFuture<'_, Result<PermissionStatus, PlatformError>> {
        Box::pin(async { Ok(PermissionStatus::Granted) })
    }
}

impl StartupRegistration for System {
    fn status(&self) -> BoxFuture<'_, Result<RegistrationStatus, PlatformError>> {
        Box::pin(async { *self.registration.lock().unwrap() })
    }
    fn set_enabled(
        &self,
        enabled: bool,
    ) -> BoxFuture<'_, Result<RegistrationStatus, PlatformError>> {
        Box::pin(async move {
            let mut status = self.registration.lock().unwrap();
            if matches!(
                *status,
                Ok(RegistrationStatus::Enabled | RegistrationStatus::Disabled)
            ) {
                *status = Ok(if enabled {
                    RegistrationStatus::Enabled
                } else {
                    RegistrationStatus::Disabled
                });
            }
            *status
        })
    }
}

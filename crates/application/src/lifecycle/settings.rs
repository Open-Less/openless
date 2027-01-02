use super::*;
use openless_dictation_contract::Shortcut;

fn error(e: SettingsError) -> OperationError {
    match e {
        SettingsError::Collision { .. } => {
            OperationError::Document(dictation::HostError::ShortcutConflict)
        }
        SettingsError::Preferences(e) => preference(e),
        SettingsError::Effect(_, e) => Host(e),
        SettingsError::InvalidBounds
        | SettingsError::InvalidHotkey(_)
        | SettingsError::GuideChanged
        | SettingsError::InvalidLanguage
        | SettingsError::WrongOperation => InvalidInput,
    }
}
impl Lifecycle {
    pub(super) fn propose(
        &mut self,
        core: &Core,
        job: &Job,
        expected: Revision,
        settings: Preferences,
    ) -> ResultOf {
        crate::dictation::validate(&settings)?;
        let current = &self.startup.preferences;
        let target = |p: &Preferences| CaptureTarget {
            shortcuts: p.capture.shortcuts.clone(),
            providers: self.channels.clone(),
        };
        let next = target(&settings);
        let proposal = SettingsEffectPlan::propose(
            core.options.platform,
            job.id,
            current,
            expected,
            settings,
            CollisionPolicy::Reject,
        )
        .and_then(|plan| plan.with_capture(target(&current.settings), next))
        .map_err(error)?;
        self.plan = Some(proposal);
        Ok(())
    }
    pub(super) async fn confirm(&mut self, core: &Core, job: &Job, id: OperationId) -> ResultOf {
        if !self
            .plan
            .as_ref()
            .is_some_and(|p| p.preview().operation == id)
        {
            return Err(OperationError::Conflict {
                current: self.startup.preferences.revision,
            });
        }
        job.commit()?;
        let plan = self.plan.take().unwrap();
        let settings = plan.preview().proposed.clone();
        let saved = plan
            .confirm(
                id,
                &*core.ports.storage.preferences,
                &*core.ports.lifecycle.startup,
                |effect, prefs, _| {
                    if effect == SettingsEffect::ReconfigureCapture {
                        core.ports
                            .dictation
                            .microphone
                            .select(prefs.capture.microphone.as_deref())
                            .map_err(|_| PlatformError::Unavailable)?;
                    }
                    Ok(())
                },
            )
            .await;
        let receipt = match saved {
            Ok(receipt) => receipt,
            Err(failure) => {
                if let Some(status) = failure.receipt.registration {
                    self.startup.registration = status
                }
                if matches!(
                    failure.reason,
                    SettingsError::Preferences(PreferenceError::Conflict { .. })
                ) && let Some(latest) = core
                    .ports
                    .storage
                    .preferences
                    .load()
                    .await
                    .map_err(preference)?
                {
                    self.startup.preferences = latest;
                }
                return Err(error(failure.reason));
            }
        };
        if let Some(status) = receipt.registration {
            self.startup.registration = status;
            if status == RegistrationStatus::ApprovalRequired {
                core.notify(Notification::StartupApprovalRequired).await
            }
        }
        self.startup.preferences = SavedPreferences {
            settings,
            revision: receipt.revision.ok_or(OperationError::Unavailable)?,
        };
        self.adapt(&core.options);
        Ok(())
    }
}
impl Core {
    pub async fn capture_settings(
        &self,
        job: &Job,
        change: impl FnOnce(&mut Preferences),
    ) -> ResultOf {
        let mut lock = self.lifecycle.lock().await;
        let life = lock.as_mut().ok_or(OperationError::Unavailable)?;
        let mut desired = life.startup.preferences.clone();
        change(&mut desired.settings);
        life.propose(self, job, desired.revision, desired.settings)?;
        let result = life.confirm(self, job, job.id).await;
        life.publish(self);
        result
    }
}
pub(crate) fn shortcut(settings: &mut Preferences, action: HotkeyAction, key: Shortcut) {
    settings.capture.shortcuts.retain(|(a, _)| *a != action);
    settings.capture.shortcuts.push((action, key));
}

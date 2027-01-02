mod shortcuts;
use super::Platform;
use openless_dictation_contract::Shortcut;
use openless_lifecycle_contract::*;
use openless_providers_contract::ProviderConfiguration;
use openless_values::{OperationId, Revision};

pub use openless_lifecycle_contract::HotkeyAction;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureTarget {
    pub shortcuts: Vec<(HotkeyAction, Shortcut)>,
    pub providers: ProviderConfiguration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CollisionPolicy {
    Reject,
    Reconcile,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SettingsError {
    Collision {
        kept: HotkeyAction,
        rejected: HotkeyAction,
    },
    InvalidHotkey(HotkeyAction),
    InvalidLanguage,
    InvalidBounds,
    GuideChanged,
    WrongOperation,
    Preferences(PreferenceError),
    Effect(SettingsEffect, PlatformError),
}

#[derive(Debug, Default)]
pub struct SettingsEffectReceipt {
    pub applied: Vec<SettingsEffect>,
    pub restore_failures: Vec<(SettingsEffect, PlatformError)>,
    pub registration: Option<RegistrationStatus>,
    pub revision: Option<Revision>,
}

#[derive(Debug)]
pub struct SettingsFailure {
    pub reason: SettingsError,
    pub receipt: SettingsEffectReceipt,
}

/// The preview is read-only. Confirmation consumes the original plan.
pub struct SettingsEffectPlan {
    plan: SettingsPlan,
    previous: Preferences,
    platform: Platform,
    collision: CollisionPolicy,
    capture: Option<(CaptureTarget, CaptureTarget)>,
    reconciled: Vec<HotkeyAction>,
}

impl SettingsEffectPlan {
    pub fn propose(
        platform: Platform,
        operation: OperationId,
        saved: &SavedPreferences,
        expected_revision: Revision,
        proposed: Preferences,
        collision: CollisionPolicy,
    ) -> Result<Self, SettingsError> {
        let old = &saved.settings;
        // A preserved malformed legacy sentinel is inert until explicitly
        // corrected. Unrelated edits must not enable a default deletion policy.
        if (proposed
            .desktop
            .history_limit
            .is_some_and(|n| !(HISTORY_MIN..=HISTORY_MAX).contains(&n))
            && (proposed.desktop.history_limit != old.desktop.history_limit || proposed == *old))
            || (proposed.desktop.audio_limit == Some(0)
                && (old.desktop.audio_limit != Some(0) || proposed == *old))
            || !proposed.capture.vocabulary_learning_settings.valid()
            || proposed.capture.polish_strategy_script.len() > MAX_STRATEGY_BYTES
            || proposed.capture.insertion.auto_enter_delay_ms > AUTO_ENTER_MAX_MS
            || !(-50..=50).contains(&proposed.capture.dsp.gain_db)
        {
            return Err(SettingsError::InvalidBounds);
        }
        if saved.revision != expected_revision {
            return Err(SettingsError::Preferences(PreferenceError::Conflict {
                current: saved.revision,
            }));
        }
        let previous = &saved.settings;
        if previous.onboarding != proposed.onboarding {
            return Err(SettingsError::GuideChanged);
        }
        if std::iter::once(&proposed.language)
            .chain(&proposed.translation_language)
            .any(|tag| tag.0.trim().is_empty() || tag.0.contains(char::is_whitespace))
        {
            return Err(SettingsError::InvalidLanguage);
        }
        use SettingsEffect::*;
        let effects = [
            (previous.language != proposed.language, RefreshLanguage),
            (
                previous.launch_at_login != proposed.launch_at_login,
                UpdateStartupRegistration,
            ),
            (
                previous.voice_activation != proposed.voice_activation
                    || previous.capture != proposed.capture,
                ReconfigureCapture,
            ),
            (
                previous.translation_language != proposed.translation_language,
                RefreshTranslation,
            ),
        ]
        .into_iter()
        .filter_map(|(changed, effect)| changed.then_some(effect))
        .collect();
        Ok(Self {
            plan: SettingsPlan {
                operation,
                expected_revision,
                proposed,
                effects,
            },
            previous: previous.clone(),
            platform,
            collision,
            capture: None,
            reconciled: Vec::new(),
        })
    }

    /// Attach the runtime change to the same ordered plan. The provider
    /// configuration remains authoritative in ChannelStore.
    pub fn with_capture(
        mut self,
        previous: CaptureTarget,
        mut requested: CaptureTarget,
    ) -> Result<Self, SettingsError> {
        self.reconciled = shortcuts::resolve(
            self.platform,
            self.collision,
            &previous.shortcuts,
            &mut requested.shortcuts,
        )?;
        let before = &previous.providers;
        let after = &requested.providers;
        let changed = previous.shortcuts != requested.shortcuts
            || before.pipeline != after.pipeline
            || before.local_asr_backup != after.local_asr_backup
            || before.channels != after.channels;
        let effects = &mut self.plan.effects;
        effects.retain(|effect| *effect != SettingsEffect::ReconfigureCapture);
        if changed
            || self.previous.voice_activation != self.plan.proposed.voice_activation
            || self.previous.capture != self.plan.proposed.capture
        {
            let index = effects
                .iter()
                .position(|effect| *effect == SettingsEffect::RefreshTranslation)
                .unwrap_or(effects.len());
            effects.insert(index, SettingsEffect::ReconfigureCapture);
        }
        self.capture = Some((previous, requested));
        Ok(self)
    }

    pub fn reconciled(&self) -> &[HotkeyAction] {
        &self.reconciled
    }

    pub fn preview(&self) -> &SettingsPlan {
        &self.plan
    }

    /// Serialize confirmations in the application. A failed callback leaves that
    /// effect untouched. Successful callbacks must also accept the previous value.
    pub async fn confirm(
        self,
        operation: OperationId,
        store: &dyn PreferenceStore,
        registration: &dyn StartupRegistration,
        mut apply: impl FnMut(
            SettingsEffect,
            &Preferences,
            Option<&CaptureTarget>,
        ) -> Result<(), PlatformError>,
    ) -> Result<SettingsEffectReceipt, SettingsFailure> {
        let mut receipt = SettingsEffectReceipt::default();
        let result = async {
            if self.plan.operation != operation {
                return Err(SettingsError::WrongOperation);
            }
            let saved = store
                .load()
                .await
                .map_err(SettingsError::Preferences)?
                .ok_or(SettingsError::Preferences(PreferenceError::Unreadable))?;
            if saved.revision != self.plan.expected_revision || saved.settings != self.previous {
                return Err(SettingsError::Preferences(PreferenceError::Conflict {
                    current: saved.revision,
                }));
            }
            for &effect in &self.plan.effects {
                perform(
                    effect,
                    &self.plan.proposed,
                    self.capture.as_ref().map(|(_, next)| next),
                    registration,
                    &mut apply,
                    &mut receipt.registration,
                )
                .await
                .map_err(|error| SettingsError::Effect(effect, error))?;
                receipt.applied.push(effect);
            }
            if self.plan.proposed == self.previous {
                return Ok(saved.revision);
            }
            store
                .save(Some(saved.revision), self.plan.proposed)
                .await
                .map_err(SettingsError::Preferences)
        }
        .await;
        match result {
            Ok(revision) => {
                receipt.revision = Some(revision);
                Ok(receipt)
            }
            Err(reason) => {
                for &effect in receipt.applied.iter().rev() {
                    if let Err(error) = perform(
                        effect,
                        &self.previous,
                        self.capture.as_ref().map(|(previous, _)| previous),
                        registration,
                        &mut apply,
                        &mut receipt.registration,
                    )
                    .await
                    {
                        receipt.restore_failures.push((effect, error));
                    }
                }
                Err(SettingsFailure { reason, receipt })
            }
        }
    }
}

async fn perform(
    effect: SettingsEffect,
    target: &Preferences,
    capture: Option<&CaptureTarget>,
    registration: &dyn StartupRegistration,
    apply: &mut impl FnMut(
        SettingsEffect,
        &Preferences,
        Option<&CaptureTarget>,
    ) -> Result<(), PlatformError>,
    status: &mut Option<RegistrationStatus>,
) -> Result<(), PlatformError> {
    if effect != SettingsEffect::UpdateStartupRegistration {
        return apply(
            effect,
            target,
            if effect == SettingsEffect::ReconfigureCapture {
                capture
            } else {
                None
            },
        );
    }
    let observed = registration.set_enabled(target.launch_at_login).await?;
    *status = Some(observed);
    match (target.launch_at_login, observed) {
        (true, RegistrationStatus::Enabled | RegistrationStatus::ApprovalRequired)
        | (false, RegistrationStatus::Disabled) => Ok(()),
        (_, RegistrationStatus::Unsupported) => Err(PlatformError::Unsupported),
        _ => Err(PlatformError::Unavailable),
    }
}

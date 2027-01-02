mod support;
use openless_domain_lifecycle::*;
use openless_lifecycle_contract::*;
use openless_sync_contract::{
    Consent, Destination, DisclosureProposal, Scope, SyncConfig, SyncError, SyncPreferences,
    SyncSettings,
};
use openless_values::{BoxFuture, Revision};
use std::sync::Mutex;
use support::*;

struct Upgrade(Result<MigrationReport, MigrationError>);
impl Migration for Upgrade {
    fn migrate(&self) -> BoxFuture<'_, Result<MigrationReport, MigrationError>> {
        Box::pin(async { self.0.clone() })
    }
}

#[test]
fn startup_blocks_on_migration_and_checks_real_permissions_after_every_prompt() {
    use Permission::{GlobalInput, Microphone};
    use PermissionStatus::*;
    let system = System::default();
    let store = Store::default();
    let failed = Upgrade(Err(MigrationError::CommitFailed));
    assert!(matches!(
        run(StartupSnapshot::load(
            Platform::MacOs,
            defaults(),
            &failed,
            &store,
            &system,
            &system
        )),
        Err(StartupError::Migration(MigrationError::CommitFailed))
    ));
    assert!(run(store.load()).unwrap().is_none());
    let migrated = Upgrade(Ok(MigrationReport::AlreadyComplete));
    for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
        *system.mic.lock().unwrap() = Ok(PromptRequired);
        *system.access.lock().unwrap() = Denied;
        let mut snapshot = run(StartupSnapshot::load(
            platform,
            defaults(),
            &migrated,
            &store,
            &system,
            &system,
        ))
        .unwrap();
        let missing = if platform == Platform::MacOs {
            vec![GlobalInput, Microphone]
        } else {
            vec![Microphone]
        };
        assert_eq!(
            snapshot.state(),
            LifecycleState::AwaitingPermissions(missing.clone())
        );
        run(snapshot.access.request(&system, Microphone)).unwrap();
        assert_eq!(snapshot.access.missing(), missing);
        *system.mic.lock().unwrap() = Ok(Granted);
        run(snapshot.access.recheck(&system));
        if platform == Platform::MacOs {
            assert_eq!(
                snapshot.state(),
                LifecycleState::AwaitingPermissions(vec![GlobalInput])
            );
            *system.access.lock().unwrap() = Granted;
            run(snapshot.access.recheck(&system));
        }
        assert!(matches!(
            snapshot.state(),
            LifecycleState::Running {
                registration: RegistrationStatus::Disabled,
                ..
            }
        ));
        *system.mic.lock().unwrap() = Err(PlatformError::Unavailable);
        run(snapshot.access.recheck(&system));
        assert_eq!(
            snapshot.state(),
            LifecycleState::AwaitingPermissions(vec![Microphone])
        );
        assert_eq!(
            snapshot.access.status(Microphone),
            Some(Err(PlatformError::Unavailable))
        );
        *system.mic.lock().unwrap() = Ok(NotRequired);
        run(snapshot.access.recheck(&system));
        assert!(snapshot.access.missing().is_empty());
    }
    assert_eq!(run(store.load()).unwrap().unwrap().revision, Revision(1));
}

struct DisclosureStore(Mutex<(Revision, SyncSettings)>);
impl SyncPreferences for DisclosureStore {
    fn load(&self) -> BoxFuture<'_, Result<(Revision, SyncSettings), SyncError>> {
        Box::pin(async {
            let saved = self.0.lock().unwrap();
            let settings = match &saved.1 {
                SyncSettings::Disconnected => SyncSettings::Disconnected,
                SyncSettings::Pending(p) => SyncSettings::Pending(p.clone()),
                SyncSettings::Accepted(c) => SyncSettings::Accepted(c.clone()),
            };
            Ok((saved.0, settings))
        })
    }
    fn save(
        &self,
        expected: Revision,
        settings: SyncSettings,
    ) -> BoxFuture<'_, Result<Revision, SyncError>> {
        Box::pin(async move {
            let mut saved = self.0.lock().unwrap();
            if expected != saved.0 {
                return Err(SyncError::Conflict);
            }
            *saved = (Revision(saved.0.0 + 1), settings);
            Ok(saved.0)
        })
    }
}

#[test]
fn disclosure_consent_requires_the_exact_saved_proposal_and_current_text() {
    let reviewed = DisclosureProposal {
        revision: Revision(7),
        disclosure: Revision(1),
        config: SyncConfig {
            destination: Destination::Official,
            scopes: [Scope::Core].into(),
        },
    };
    let store = DisclosureStore(Mutex::new((
        Revision(9),
        SyncSettings::Pending(reviewed.clone()),
    )));
    let mut altered = reviewed.clone();
    altered.config.scopes.insert(Scope::Credentials);
    assert_eq!(
        run(accept_disclosure(&store, &altered, Revision(1))),
        Err(SyncError::ConsentRequired)
    );
    assert_eq!(
        run(accept_disclosure(&store, &reviewed, Revision(2))),
        Err(SyncError::ConsentRequired)
    );
    assert_eq!(
        run(current_consent(&store, Revision(1))),
        Err(SyncError::ConsentRequired)
    );
    assert_eq!(
        run(accept_disclosure(&store, &reviewed, Revision(1))),
        Ok(Consent(reviewed.clone()))
    );
    assert_eq!(
        run(current_consent(&store, Revision(1))),
        Ok(Consent(reviewed))
    );
    assert_eq!(
        run(current_consent(&store, Revision(2))),
        Err(SyncError::ConsentRequired)
    );
}

struct Owner(InstanceRole, Mutex<Vec<CliIntent>>);
impl InstanceControl for Owner {
    fn claim_or_forward(
        &self,
        intent: CliIntent,
    ) -> BoxFuture<'_, Result<InstanceRole, PlatformError>> {
        Box::pin(async move {
            self.1.lock().unwrap().push(intent);
            Ok(self.0)
        })
    }
    fn forwarded(&self) -> openless_values::BoxStream<'static, Result<CliIntent, PlatformError>> {
        panic!("a secondary must not consume the primary's listener")
    }
}

#[test]
fn launcher_forwards_the_first_recognized_action_once_and_returns_only_local_work() {
    let secondary = Owner(InstanceRole::Forwarded, Mutex::default());
    for arg in ["--toggle-dictation", "--toggle-qa"] {
        assert_eq!(
            run(dispatch_cli(&secondary, &["openless", arg, "--quit"])),
            Ok(None)
        );
    }
    assert_eq!(
        run(dispatch_cli(
            &secondary,
            &["--quit", "unknown", "--cancel", "--open-settings"]
        )),
        Ok(None)
    );
    assert_eq!(
        *secondary.1.lock().unwrap(),
        [
            CliIntent::ToggleDictation,
            CliIntent::ToggleQa,
            CliIntent::CancelDictation
        ]
    );
    let primary = Owner(InstanceRole::Primary, Mutex::default());
    for (arg, intent) in [
        ("", CliIntent::ShowMain),
        ("--quit", CliIntent::Quit),
        ("--open-settings", CliIntent::OpenSettings),
        ("--start-dictation", CliIntent::StartDictation),
        ("--stop-dictation", CliIntent::StopDictation),
        ("--toggle-dictation", CliIntent::ToggleDictation),
        ("--toggle-qa", CliIntent::ToggleQa),
    ] {
        assert_eq!(
            run(dispatch_cli(&primary, &["openless", arg])),
            Ok(Some(intent))
        );
    }
}

use openless_values::{LanguageTag, OperationId};

fn configured() -> (Store, SavedPreferences, Preferences) {
    let store = Store::default();
    run(store.save(None, defaults())).unwrap();
    let saved = run(store.load()).unwrap().unwrap();
    let proposed = Preferences {
        language: LanguageTag("zh-Hans".into()),
        launch_at_login: true,
        voice_activation: true,
        translation_language: Some(LanguageTag("ja".into())),
        ..saved.settings.clone()
    };
    (store, saved, proposed)
}

#[test]
fn deterministic_settings_are_confirmed_by_operation_and_revision() {
    use SettingsEffect::*;
    let (store, saved, proposed) = configured();
    let system = System::default();
    *system.registration.lock().unwrap() = Ok(RegistrationStatus::ApprovalRequired);
    let plan = |id| {
        SettingsEffectPlan::propose(
            Platform::MacOs,
            OperationId(id),
            &saved,
            saved.revision,
            proposed.clone(),
            CollisionPolicy::Reject,
        )
        .unwrap()
    };
    let effects = [
        RefreshLanguage,
        UpdateStartupRegistration,
        ReconfigureCapture,
        RefreshTranslation,
    ];
    assert_eq!(plan(1).preview().effects, effects);
    let mut applied = Vec::new();
    let mut apply = |effect, _: &Preferences, _: Option<&CaptureTarget>| {
        applied.push(effect);
        Ok(())
    };
    let stale = run(plan(1).confirm(OperationId(2), &store, &system, &mut apply)).unwrap_err();
    assert_eq!(stale.reason, SettingsError::WrongOperation);
    let receipt = run(plan(2).confirm(OperationId(2), &store, &system, &mut apply)).unwrap();
    assert_eq!(
        receipt.registration,
        Some(RegistrationStatus::ApprovalRequired)
    );
    assert_eq!(receipt.applied, effects);
    assert_eq!(run(store.load()).unwrap().unwrap().settings, proposed);
    let conflict = run(plan(3).confirm(OperationId(3), &store, &system, &mut apply)).unwrap_err();
    assert_eq!(
        conflict.reason,
        SettingsError::Preferences(PreferenceError::Conflict {
            current: Revision(2)
        })
    );
    assert_eq!(
        applied,
        [RefreshLanguage, ReconfigureCapture, RefreshTranslation]
    );
}

#[test]
fn failure_receipt_records_applied_effects_and_reverses_them_before_returning() {
    use SettingsEffect::*;
    let (store, saved, proposed) = configured();
    let system = System::default();
    let plan = SettingsEffectPlan::propose(
        Platform::Windows,
        OperationId(7),
        &saved,
        saved.revision,
        proposed,
        CollisionPolicy::Reject,
    )
    .unwrap();
    let mut calls = vec![];
    let failure = run(
        plan.confirm(OperationId(7), &store, &system, |effect, target, _| {
            calls.push((effect, target.voice_activation));
            if effect == RefreshTranslation
                || (effect == RefreshLanguage && !target.voice_activation)
            {
                Err(PlatformError::Unavailable)
            } else {
                Ok(())
            }
        }),
    )
    .unwrap_err();
    assert_eq!(
        failure.reason,
        SettingsError::Effect(RefreshTranslation, PlatformError::Unavailable)
    );
    assert_eq!(
        failure.receipt.applied,
        [
            RefreshLanguage,
            UpdateStartupRegistration,
            ReconfigureCapture
        ]
    );
    assert_eq!(
        failure.receipt.restore_failures,
        [(RefreshLanguage, PlatformError::Unavailable)]
    );
    assert_eq!(
        calls,
        [
            (RefreshLanguage, true),
            (ReconfigureCapture, true),
            (RefreshTranslation, true),
            (ReconfigureCapture, false),
            (RefreshLanguage, false)
        ]
    );
    assert_eq!(
        run(StartupRegistration::status(&system)),
        Ok(RegistrationStatus::Disabled)
    );
    assert_eq!(run(store.load()).unwrap(), Some(saved));
}

use openless_dictation_contract::{Gesture, Key, Shortcut, Side};
use openless_providers_contract::{Pipeline, ProviderConfiguration};

fn capture(bindings: Vec<(HotkeyAction, Vec<Key>)>) -> CaptureTarget {
    CaptureTarget {
        shortcuts: bindings
            .into_iter()
            .map(|(action, chord)| {
                (
                    action,
                    Shortcut {
                        chord,
                        gesture: Gesture::Hold,
                    },
                )
            })
            .collect(),
        providers: ProviderConfiguration {
            revision: Revision(8),
            pipeline: Pipeline::Traditional,
            local_asr_backup: false,
            channels: vec![],
        },
    }
}

#[test]
fn collision_policy_compares_physical_chords_and_restores_previous_lower_priority_binding() {
    use HotkeyAction::*;
    let (_, saved, _) = configured();
    let plan = |platform, policy| {
        SettingsEffectPlan::propose(
            platform,
            OperationId(3),
            &saved,
            saved.revision,
            saved.settings.clone(),
            policy,
        )
        .unwrap()
    };
    let named = |s: &str| Key::Named(s.into());
    let previous = capture(vec![(Qa, vec![Key::Alt(Side::Right), named("K")])]);
    let mut requested = capture(vec![
        (Qa, vec![named("enter"), Key::Control(Side::Left)]),
        (Dictation, vec![named("Cmd"), named("Return")]),
    ]);
    requested.shortcuts[0].1.gesture = Gesture::Toggle;
    assert!(matches!(
        plan(Platform::Windows, CollisionPolicy::Reject)
            .with_capture(previous.clone(), requested.clone()),
        Err(SettingsError::Collision {
            kept: Dictation,
            rejected: Qa
        })
    ));
    let resolved = plan(Platform::Windows, CollisionPolicy::Reconcile)
        .with_capture(previous.clone(), requested.clone())
        .unwrap();
    assert_eq!(resolved.reconciled(), [Qa]);
    assert_eq!(
        resolved.preview().effects,
        [SettingsEffect::ReconfigureCapture]
    );
    let mac =
        plan(Platform::MacOs, CollisionPolicy::Reject).with_capture(previous.clone(), requested);
    assert!(mac.is_ok());
    let system = System::default();
    let mut actual = None;
    let (store, _, _) = configured();
    let receipt = run(
        resolved.confirm(OperationId(3), &store, &system, |_, _, capture| {
            actual = capture.cloned();
            Ok(())
        }),
    )
    .unwrap();
    assert_eq!(receipt.revision, Some(saved.revision));
    assert!(actual.unwrap().shortcuts.contains(&previous.shortcuts[0]));
    let invalid = capture(vec![(SkipAutoStyle, vec![Key::Alt(Side::Left)])]);
    assert!(matches!(
        plan(Platform::Windows, CollisionPolicy::Reject).with_capture(previous, invalid),
        Err(SettingsError::InvalidHotkey(SkipAutoStyle))
    ));
}

#[test]
fn changing_pipeline_reconfigures_capture_once_while_revision_only_writes_do_nothing() {
    let (store, saved, _) = configured();
    let previous = capture(vec![
        (HotkeyAction::Dictation, vec![Key::Control(Side::Left)]),
        (HotkeyAction::Qa, vec![Key::Control(Side::Right)]),
    ]);
    let plan = |next| {
        SettingsEffectPlan::propose(
            Platform::Linux,
            OperationId(7),
            &saved,
            saved.revision,
            saved.settings.clone(),
            CollisionPolicy::Reject,
        )
        .unwrap()
        .with_capture(previous.clone(), next)
        .unwrap()
    };
    let mut next = previous.clone();
    next.providers.revision = Revision(9);
    assert!(plan(next.clone()).preview().effects.is_empty());
    next.providers.pipeline = Pipeline::Multimodal;
    let mut executed = Vec::new();
    let receipt = run(plan(next).confirm(
        OperationId(7),
        &store,
        &System::default(),
        |_, _, target| {
            executed.push(target.unwrap().providers.pipeline);
            Ok(())
        },
    ))
    .unwrap();
    assert_eq!(executed, [Pipeline::Multimodal]);
    assert_eq!(receipt.applied, [SettingsEffect::ReconfigureCapture]);
}

#[test]
fn concurrent_preference_write_restores_effects_and_preserves_the_newer_edit() {
    let (store, saved, proposed) = configured();
    let system = System::default();
    let plan = SettingsEffectPlan::propose(
        Platform::Linux,
        OperationId(4),
        &saved,
        saved.revision,
        proposed,
        CollisionPolicy::Reject,
    )
    .unwrap();
    let newer = Preferences {
        language: LanguageTag("fr".into()),
        ..saved.settings.clone()
    };
    let failure = run(
        plan.confirm(OperationId(4), &store, &system, |effect, target, _| {
            if effect == SettingsEffect::RefreshTranslation && target.voice_activation {
                run(store.save(Some(saved.revision), newer.clone())).unwrap();
            }
            Ok(())
        }),
    )
    .unwrap_err();
    assert_eq!(
        failure.reason,
        SettingsError::Preferences(PreferenceError::Conflict {
            current: Revision(2)
        })
    );
    assert!(failure.receipt.restore_failures.is_empty());
    assert_eq!(
        run(StartupRegistration::status(&system)),
        Ok(RegistrationStatus::Disabled)
    );
    assert_eq!(run(store.load()).unwrap().unwrap().settings, newer);
}

#[test]
fn microphone_changes_reconfigure_capture_even_with_unchanged_pipeline() {
    let (_, saved, _) = configured();
    let mut settings = saved.settings.clone();
    settings.capture.microphone = Some("external:17".into());
    let current = capture(vec![]);
    let plan = SettingsEffectPlan::propose(
        Platform::MacOs,
        OperationId(7),
        &saved,
        saved.revision,
        settings,
        CollisionPolicy::Reject,
    )
    .unwrap()
    .with_capture(current.clone(), current)
    .unwrap();
    assert_eq!(plan.preview().effects, [SettingsEffect::ReconfigureCapture]);
}

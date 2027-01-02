mod support;
use openless_domain_lifecycle::*;
use openless_lifecycle_contract::*;
use openless_providers_contract::Pipeline;
use serde_json::json;
use support::*;

fn context(access: &PermissionGate) -> GuideContext<'_> {
    GuideContext {
        access,
        pipeline: Pipeline::Traditional,
        configured: false,
        hotkey_failed: false,
        shortcut_assigned: true,
        tutorial: Some(Tutorial {
            id: "basics",
            revision: 2,
            max_version: Some("3.0.0"),
        }),
        app_version: "2.0.0",
    }
}

#[test]
fn first_run_round_trips_answers_name_steps_and_completion_without_repeating_tutorial() {
    use GuideStep::*;
    let store = Store::default();
    run(store.save(None, defaults())).unwrap();
    let system = System::default();
    let gate = run(PermissionGate::check(Platform::MacOs, &system));
    let mut ctx = context(&gate);
    let mut guide = Guide::restore(Onboarding::Welcome, &[]).unwrap();
    assert_eq!(
        guide.open(&ctx, false),
        Presentation::Deferred {
            platform_ready: false
        }
    );
    assert_eq!(guide.open(&ctx, true), Presentation::Show(Welcome));
    guide.set_name(&" 名 ".repeat(50));
    assert!(guide.navigate(GuideMove::Done, &ctx));
    let saved = run(guide.persist(&store, &run(store.load()).unwrap().unwrap())).unwrap();
    assert_eq!(saved.settings.onboarding, Onboarding::Permissions);
    assert!(guide.navigate(GuideMove::Done, &ctx));
    assert_eq!(guide.step(), Accessibility);
    assert!(guide.navigate(GuideMove::Later, &ctx));
    assert_eq!(guide.step(), InputMonitoring);
    assert!(guide.navigate(GuideMove::Done, &ctx));
    let saved = run(guide.persist(&store, &saved)).unwrap();
    assert_eq!(saved.settings.onboarding, Onboarding::ProviderSetup);
    let mut resumed = Guide::restore(saved.settings.onboarding, &guide.checkpoint()).unwrap();
    assert_eq!(resumed.open(&ctx, true), Presentation::Show(Mode));
    assert_eq!(resumed.name().chars().count(), 40);
    assert!(resumed.pending() && resumed.done(Microphone));
    assert!(resumed.navigate(GuideMove::Done, &ctx));
    assert_eq!(resumed.action(&ctx), GuideAction::Check(SetupService::Asr));
    assert!(resumed.navigate(GuideMove::Done, &ctx));
    assert_eq!(
        resumed.action(&ctx),
        GuideAction::Check(SetupService::Polish)
    );
    assert!(resumed.steps(&ctx).contains(&Polish));
    ctx.pipeline = Pipeline::Multimodal;
    assert!(!resumed.steps(&ctx).contains(&Polish));
    resumed.adapt(&ctx);
    assert_eq!(resumed.action(&ctx), GuideAction::Check(SetupService::Omni));
    for step in [
        Shortcut,
        TutorialShortcut,
        TutorialAdvanced,
        TutorialMaterials,
        Finish,
    ] {
        assert!(resumed.navigate(GuideMove::Done, &ctx));
        assert_eq!(resumed.step(), step);
    }
    assert!(resumed.leave(true, &ctx));
    let saved = run(resumed.persist(&store, &saved)).unwrap();
    assert_eq!(saved.settings.onboarding, Onboarding::Complete);
    let mut completed = Guide::restore(saved.settings.onboarding, &resumed.checkpoint()).unwrap();
    assert_eq!(completed.open(&ctx, true), Presentation::Proceed);
    completed.reopen();
    assert!(!completed.leave(false, &ctx));
    assert_eq!(completed.open(&ctx, true), Presentation::Proceed);
}

#[test]
fn existing_user_recovers_access_before_microphone_and_defers_exit_during_prompt() {
    use GuideStep::*;
    let system = System::default();
    *system.access.lock().unwrap() = PermissionStatus::Denied;
    *system.mic.lock().unwrap() = Ok(PermissionStatus::Restricted);
    let mut gate = run(PermissionGate::check(Platform::MacOs, &system));
    let mut guide = Guide::restore(Onboarding::Complete, &[]).unwrap();
    assert_eq!(
        guide.open(&context(&gate), true),
        Presentation::Show(InputMonitoring)
    );
    assert_eq!(
        guide.action(&context(&gate)),
        GuideAction::Authorize(Permission::GlobalInput)
    );
    assert!(!guide.navigate(GuideMove::Done, &context(&gate)));
    *system.access.lock().unwrap() = PermissionStatus::Granted;
    run(gate.recheck(&system));
    assert_eq!(guide.recover(&gate, false), Recovery::Moved(Microphone));
    *system.mic.lock().unwrap() = Ok(PermissionStatus::Granted);
    run(gate.recheck(&system));
    assert_eq!(guide.recover(&gate, true), Recovery::Defer);
    assert_eq!(guide.recover(&gate, false), Recovery::Exit);
    assert_eq!(
        guide.open(&context(&gate), true),
        Presentation::Show(TutorialShortcut)
    );
    assert!(!guide.navigate(GuideMove::Jump(Mode), &context(&gate)));
    assert!(guide.leave(false, &context(&gate)));
    assert_eq!(guide.open(&context(&gate), true), Presentation::Proceed);
}

#[test]
fn alternate_paths_filter_platform_steps_preserve_dismissal_and_offer_windows_shortcut_repair() {
    use GuideStep::*;
    let system = System::default();
    let gate = run(PermissionGate::check(Platform::Windows, &system));
    let mut ctx = context(&gate);
    let mut guide = Guide::restore(Onboarding::Welcome, &[]).unwrap();
    assert_eq!(guide.open(&ctx, true), Presentation::Show(Welcome));
    assert!(!guide.navigate(GuideMove::Jump(Accessibility), &ctx));
    assert!(guide.navigate(GuideMove::Jump(Mode), &ctx));
    ctx.pipeline = Pipeline::DeepSeekUnified;
    assert_eq!(guide.action(&ctx), GuideAction::Blocked);
    assert!(guide.navigate(GuideMove::Back, &ctx));
    assert_eq!(guide.step(), Microphone);
    assert!(guide.leave(false, &ctx));
    let mut dismissed = Guide::restore(Onboarding::Permissions, &guide.checkpoint()).unwrap();
    assert_eq!(dismissed.open(&ctx, true), Presentation::Proceed);
    let checkpoint =
        json!({"finished":true,"guideProgress":{"version":1,"step":"features","name":"Test"}});
    let mut existing =
        Guide::restore(Onboarding::Complete, checkpoint.to_string().as_bytes()).unwrap();
    ctx.hotkey_failed = true;
    assert_eq!(existing.open(&ctx, true), Presentation::Show(Shortcut));
    ctx.shortcut_assigned = false;
    assert_eq!(existing.action(&ctx), GuideAction::Blocked);
    assert!(!existing.leave(true, &ctx));
}

#[test]
fn release_checkpoint_resumes_legacy_tutorial_and_preserves_prior_markers() {
    let checkpoint = json!({
        "finished": false, "dismissed": false, "autostartInitialized": true,
        "tutorials":{"older":{"revision":1,"completedAt":"2024-01-01T00:00:00Z"}},
        "guideProgress":{"version":1,"step":"features","name":"Ada","finished":false,
            "answers":{"welcome":"done","polish":"later","retired":"done","mode":"unknown"}}
    });
    let system = System::default();
    let gate = run(PermissionGate::check(Platform::Linux, &system));
    let ctx = context(&gate);
    let mut guide =
        Guide::restore(Onboarding::ProviderSetup, checkpoint.to_string().as_bytes()).unwrap();
    assert_eq!(
        guide.open(&ctx, true),
        Presentation::Show(GuideStep::TutorialShortcut)
    );
    assert!(guide.done(GuideStep::Welcome) && guide.pending());
    assert_eq!(guide.name(), "Ada");
    assert!(guide.leave(false, &ctx));
    let saved: serde_json::Value = serde_json::from_slice(&guide.checkpoint()).unwrap();
    assert_eq!(saved["autostartInitialized"], true);
    assert_eq!(
        saved["tutorials"]["older"],
        checkpoint["tutorials"]["older"]
    );
    assert_eq!(saved["tutorials"]["basics"]["skipped"], true);
    assert_eq!(
        saved["guideProgress"]["answers"],
        json!({"welcome":"done","polish":"later"})
    );
}

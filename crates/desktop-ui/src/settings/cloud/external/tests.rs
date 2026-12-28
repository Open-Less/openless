use super::configuration::{ValidationError, build_external_config, validate_passwords};
use super::{
    BTreeMap, External, ExternalActiveOp, ExternalChoice, ExternalConflict, ExternalStateKind,
    ExternalSyncProvider, ExternalSyncStatus, Language, REVIEW_PAGE_SIZE, Status, SyncState,
    can_configure_external, conflict_category_key, conflict_counts, conflict_reason_key,
    conflict_time_display, external_actions, external_error_key, format_conflict_time_in_tz,
    is_official_active, review_matches, validate_resolve_choices,
};
use openless_core::cloud_sync_e2ee::{AuthState, DEFAULT_SYNC_SERVICE_ORIGIN, KeyState};

fn official_status() -> Status {
    Status {
        sequence: "0".into(),
        enabled: false,
        auth_state: AuthState::SignedOut,
        key_state: KeyState::Locked,
        sync_state: SyncState::Disabled,
        account: None,
        vault_id: None,
        key_id: None,
        local_generation: "0".into(),
        last_synced_local_generation: None,
        remote_revision: None,
        last_successful_sync_at: None,
        pending_operation_id: None,
        last_error: None,
        recovery_required: false,
        has_cloud_snapshot: None,
        task_id: None,
        service_origin: DEFAULT_SYNC_SERVICE_ORIGIN.into(),
        consent_version: None,
        backup_retention_days: None,
        key_remembered: false,
    }
}

fn s(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| (*v).to_owned()).collect()
}

#[test]
fn provider_and_choice_serde_match_contract() {
    assert_eq!(
        serde_json::to_string(&ExternalSyncProvider::WebDav).unwrap(),
        "\"web_dav\""
    );
    assert_eq!(
        serde_json::to_string(&ExternalSyncProvider::S3).unwrap(),
        "\"s3\""
    );
    assert_eq!(
        serde_json::to_string(&ExternalSyncProvider::GitHub).unwrap(),
        "\"git_hub\""
    );
    assert_eq!(
        serde_json::to_string(&ExternalSyncProvider::Azure).unwrap(),
        "\"azure\""
    );
    assert_eq!(
        serde_json::to_string(&ExternalChoice::Local).unwrap(),
        "\"local\""
    );
    assert_eq!(
        serde_json::to_string(&ExternalChoice::Remote).unwrap(),
        "\"remote\""
    );
}

#[test]
fn webdav_validation_and_unused_fields() {
    let (cfg, pw) = build_external_config(
        ExternalSyncProvider::WebDav,
        &s(&[
            " https://dav.example.com/openless/vault.bin ",
            " alice ",
            "app-pass",
            "SyncPass1234",
            "SyncPass1234",
        ]),
    )
    .unwrap();
    assert_eq!(cfg.provider, ExternalSyncProvider::WebDav);
    assert_eq!(cfg.endpoint, "https://dav.example.com/openless/vault.bin");
    assert_eq!(cfg.username, "alice");
    assert_eq!(cfg.secret, "app-pass");
    assert_eq!(cfg.region, "");
    assert_eq!(cfg.branch, "");
    assert_eq!(cfg.session_token, "");
    assert_eq!(pw, "SyncPass1234");

    for bad_url in [
        "http://dav.example.com/vault.bin",
        "https://user:pass@dav.example.com/vault.bin",
        "https://dav.example.com/vault.bin?token=1",
        "https://dav.example.com/vault.bin#frag",
        "https://dav.example.com/folder/",
        "https://dav.example.com/../vault.bin",
        "https://dav.example.com/%2e%2e/vault.bin",
        "https://dav.example.com",
    ] {
        assert_eq!(
            build_external_config(
                ExternalSyncProvider::WebDav,
                &s(&[bad_url, "alice", "app-pass", "SyncPass1234", "SyncPass1234"])
            )
            .err(),
            Some(ValidationError::Url),
            "url={bad_url}"
        );
    }
    assert_eq!(
        build_external_config(
            ExternalSyncProvider::WebDav,
            &s(&[
                "https://dav.example.com/v.bin",
                "alice:bob",
                "app-pass",
                "SyncPass1234",
                "SyncPass1234"
            ])
        )
        .err(),
        Some(ValidationError::Username)
    );
    assert_eq!(
        build_external_config(
            ExternalSyncProvider::WebDav,
            &s(&[
                "https://dav.example.com/v.bin",
                "alice",
                "   ",
                "SyncPass1234",
                "SyncPass1234"
            ])
        )
        .err(),
        Some(ValidationError::Secret)
    );
}

#[test]
fn s3_validation_allows_optional_region_and_session_token() {
    let (cfg, _) = build_external_config(
        ExternalSyncProvider::S3,
        &s(&[
            "https://bucket.s3.example.com/path/vault.bin",
            "AKIA_TEST.1",
            "secret-key",
            "",
            "",
            "SyncPass1234",
            "SyncPass1234",
        ]),
    )
    .unwrap();
    assert_eq!(cfg.provider, ExternalSyncProvider::S3);
    assert_eq!(cfg.region, "");
    assert_eq!(cfg.session_token, "");
    assert_eq!(cfg.branch, "");

    assert_eq!(
        build_external_config(
            ExternalSyncProvider::S3,
            &s(&[
                "https://bucket.s3.example.com/vault.bin",
                "bad key!",
                "secret-key",
                "us-east-1",
                "",
                "SyncPass1234",
                "SyncPass1234",
            ])
        )
        .err(),
        Some(ValidationError::AccessKey)
    );
    assert_eq!(
        build_external_config(
            ExternalSyncProvider::S3,
            &s(&[
                "https://bucket.s3.example.com/vault.bin",
                "AKIA",
                "secret-key",
                "us_east_1",
                "",
                "SyncPass1234",
                "SyncPass1234",
            ])
        )
        .err(),
        Some(ValidationError::Region)
    );
    assert_eq!(
        build_external_config(
            ExternalSyncProvider::S3,
            &s(&[
                "https://bucket.s3.example.com/vault.bin",
                "AKIA",
                "secret-key",
                "us-east-1",
                "bad token",
                "SyncPass1234",
                "SyncPass1234",
            ])
        )
        .err(),
        Some(ValidationError::SessionToken)
    );
}

#[test]
fn github_validation_matches_repo_path_and_branch_rules() {
    let (cfg, _) = build_external_config(
        ExternalSyncProvider::GitHub,
        &s(&[
            "owner/private-repo/sync/vault.openless",
            "feature/sync",
            "ghp_example_pat",
            "SyncPass1234",
            "SyncPass1234",
        ]),
    )
    .unwrap();
    assert_eq!(cfg.provider, ExternalSyncProvider::GitHub);
    assert_eq!(cfg.endpoint, "owner/private-repo/sync/vault.openless");
    assert_eq!(cfg.branch, "feature/sync");
    assert_eq!(cfg.username, "");
    assert_eq!(cfg.region, "");
    assert_eq!(cfg.session_token, "");

    for bad_path in [
        "https://github.com/owner/repo/vault",
        "owner/repo",
        "owner/../vault",
        "owner/repo/",
        "owner/repo/./vault",
    ] {
        assert_eq!(
            build_external_config(
                ExternalSyncProvider::GitHub,
                &s(&[bad_path, "main", "pat", "SyncPass1234", "SyncPass1234"])
            )
            .err(),
            Some(ValidationError::GitHubPath),
            "path={bad_path}"
        );
    }
    for bad_branch in ["", "-main", "a..b", "a@{1}", "main.lock", "bad branch"] {
        assert_eq!(
            build_external_config(
                ExternalSyncProvider::GitHub,
                &s(&[
                    "owner/repo/vault",
                    bad_branch,
                    "pat",
                    "SyncPass1234",
                    "SyncPass1234"
                ])
            )
            .err(),
            Some(ValidationError::Branch),
            "branch={bad_branch}"
        );
    }
}

#[test]
fn azure_validation_requires_clean_url_and_separate_sas() {
    let (cfg, _) = build_external_config(
        ExternalSyncProvider::Azure,
        &s(&[
            "https://acct.blob.core.windows.net/container/vault.bin",
            "?sv=2023-11-03&sp=rw&sig=abc123",
            "SyncPass1234",
            "SyncPass1234",
        ]),
    )
    .unwrap();
    assert_eq!(cfg.provider, ExternalSyncProvider::Azure);
    assert_eq!(cfg.username, "");
    assert_eq!(cfg.region, "");
    assert_eq!(cfg.branch, "");
    assert_eq!(cfg.session_token, "");

    assert_eq!(
        build_external_config(
            ExternalSyncProvider::Azure,
            &s(&[
                "https://acct.blob.core.windows.net/c/v.bin?sig=1",
                "sv=2023-11-03&sig=abc",
                "SyncPass1234",
                "SyncPass1234",
            ])
        )
        .err(),
        Some(ValidationError::Url)
    );
    for bad_sas in [
        "sv=2023-11-03&sp=r",
        "sv=2023-11-03&unknown=1&sig=abc",
        "sv=2023-11-03&sig=abc#frag",
        "sv=2023-11-03&sig=ab c",
    ] {
        assert_eq!(
            build_external_config(
                ExternalSyncProvider::Azure,
                &s(&[
                    "https://acct.blob.core.windows.net/c/v.bin",
                    bad_sas,
                    "SyncPass1234",
                    "SyncPass1234",
                ])
            )
            .err(),
            Some(ValidationError::AzureSas),
            "sas={bad_sas}"
        );
    }
}

#[test]
fn password_confirmation_is_required_and_not_trimmed() {
    assert_eq!(
        validate_passwords("", "SyncPass1234"),
        Err(ValidationError::PasswordEmpty)
    );
    assert_eq!(
        validate_passwords("SyncPass1234", ""),
        Err(ValidationError::PasswordEmpty)
    );
    assert_eq!(
        validate_passwords("SyncPass1234", "SyncPass1234 "),
        Err(ValidationError::PasswordMismatch)
    );
    let (_, pw) = build_external_config(
        ExternalSyncProvider::Azure,
        &s(&[
            "https://acct.blob.core.windows.net/c/v.bin",
            "sv=2023-11-03&sig=abc",
            " SyncPass1234 ",
            " SyncPass1234 ",
        ]),
    )
    .unwrap();
    assert_eq!(pw, " SyncPass1234 ");
}

#[test]
fn mutual_exclusion_and_action_matrix_respect_lock_and_review() {
    let mut official = official_status();
    assert!(!is_official_active(Some(&official)));
    assert!(can_configure_external(false, false, false));

    official.enabled = true;
    assert!(is_official_active(Some(&official)));
    assert!(!can_configure_external(true, false, false));

    official.enabled = false;
    official.sync_state = SyncState::Syncing;
    assert!(is_official_active(Some(&official)));

    official.sync_state = SyncState::Disabled;
    official.task_id = Some("t-1".into());
    assert!(is_official_active(Some(&official)));

    assert!(!can_configure_external(false, true, false));
    assert!(!can_configure_external(false, false, true));

    let locked_review = ExternalSyncStatus {
        provider: Some(ExternalSyncProvider::GitHub),
        enabled: true,
        busy: false,
        locked: true,
        remembered: false,
        last_success: None,
        error: None,
        review: Some("rev-token".into()),
        revision: Some("1".into()),
        conflicts: Vec::new(),
    };
    let a = external_actions(&locked_review, false, false, false, false);
    assert_eq!(a.state, ExternalStateKind::Locked);
    assert!(a.can_unlock);
    assert!(!a.can_review);
    assert!(!a.can_sync_now);
    assert!(a.can_pause);
    assert!(!a.can_update_credentials);
    assert!(a.can_disconnect);

    let mut unlocked_review = locked_review.clone();
    unlocked_review.locked = false;
    let a = external_actions(&unlocked_review, false, false, false, false);
    assert_eq!(a.state, ExternalStateKind::Review);
    assert!(a.can_review);
    assert!(!a.can_sync_now);
    assert!(a.can_pause);
    assert!(!a.can_update_credentials);
    assert!(a.can_disconnect);

    let paused = ExternalSyncStatus {
        provider: Some(ExternalSyncProvider::WebDav),
        enabled: false,
        busy: false,
        locked: false,
        remembered: false,
        last_success: None,
        error: None,
        review: None,
        revision: None,
        conflicts: Vec::new(),
    };
    let a = external_actions(&paused, false, false, false, false);
    assert_eq!(a.state, ExternalStateKind::Paused);
    assert!(a.can_resume);
    assert!(a.can_update_credentials);
    assert!(!a.can_sync_now);
    assert!(!a.can_pause);
    assert!(!external_actions(&paused, true, false, false, false).can_resume);
    assert!(!external_actions(&paused, true, false, false, false).can_update_credentials);
    assert!(!external_actions(&paused, false, true, false, false).can_update_credentials);

    let mut paused_locked = paused;
    paused_locked.locked = true;
    let a = external_actions(&paused_locked, false, false, false, false);
    assert_eq!(a.state, ExternalStateKind::Paused);
    assert!(a.can_resume);
    assert!(a.can_update_credentials);
    assert!(a.can_unlock);
    assert!(!a.can_pause);
    assert!(!a.can_sync_now);
}

#[test]
fn pause_while_busy_and_credential_update_guards() {
    let mut enabled_busy = ExternalSyncStatus {
        provider: Some(ExternalSyncProvider::WebDav),
        enabled: true,
        busy: true,
        locked: false,
        remembered: false,
        last_success: None,
        error: None,
        review: None,
        revision: None,
        conflicts: Vec::new(),
    };

    // Auto-sync busy: pause remains explicitly available; other actions stay blocked.
    let a = external_actions(&enabled_busy, false, false, false, false);
    assert_eq!(a.state, ExternalStateKind::Busy);
    assert!(a.can_pause);
    assert!(!a.can_sync_now);
    assert!(!a.can_resume);
    assert!(!a.can_update_credentials);
    assert!(!a.can_unlock);
    assert!(!a.can_review);
    assert!(!a.can_disconnect);

    // Manual SyncNow / Unlock / Resolve in flight (op_busy = true): pause still available.
    enabled_busy.locked = true;
    let a = external_actions(&enabled_busy, false, true, false, false);
    assert_eq!(a.state, ExternalStateKind::Busy);
    assert!(a.can_pause);
    assert!(!a.can_unlock);
    assert!(!a.can_disconnect);

    // Waiting to pause: distinct state, duplicate pause rejected, all other actions blocked.
    let a = external_actions(&enabled_busy, false, true, true, false);
    assert_eq!(a.state, ExternalStateKind::Pausing);
    assert!(!a.can_pause);
    assert!(!a.can_sync_now);
    assert!(!a.can_resume);
    assert!(!a.can_update_credentials);
    assert!(!a.can_unlock);
    assert!(!a.can_review);
    assert!(!a.can_disconnect);

    // Disconnect remains mutually exclusive with pause.
    let a = external_actions(&enabled_busy, false, true, false, true);
    assert!(!a.can_pause);
    assert!(!a.can_disconnect);

    // State machine: stale op and stale poll after pause commit are flagged and rejected.
    let mut ext = External {
        status: Some(ExternalSyncStatus {
            provider: Some(ExternalSyncProvider::WebDav),
            enabled: true,
            busy: false,
            locked: true,
            ..ExternalSyncStatus::default()
        }),
        ..External::default()
    };
    assert!(ext.can_request_pause());
    let (op_seq, pause_commit_at_start) = ext.begin_op(ExternalActiveOp::Unlock);
    assert!(ext.can_request_pause());
    let poll_before_pause = ext.begin_poll();
    let pause_seq = ext.begin_pause();
    assert!(!ext.can_request_pause());
    assert!(ext.is_busy());
    // Concurrent op error is preserved when pause finishes.
    ext.pause_op_error = Some("transport_failed".into());
    assert!(!ext.finish_pause(pause_seq.wrapping_add(1), true));
    assert!(ext.finish_pause(pause_seq, true));
    assert!(!ext.pause_pending);
    assert!(!ext.accept_poll(poll_before_pause));
    assert_eq!(ext.finish_op(op_seq, pause_commit_at_start), Some(true));
    assert!(!ext.is_busy());
    assert_eq!(
        ext.pause_op_error,
        Some(gpui::SharedString::from("transport_failed"))
    );
    // Disconnect rejects pause request.
    let (disc_seq, disc_commit) = ext.begin_op(ExternalActiveOp::Disconnect);
    assert!(ext.is_disconnecting());
    assert!(!ext.can_request_pause());
    assert_eq!(ext.finish_op(disc_seq, disc_commit), Some(false));
}

#[test]
fn defaults_and_stale_callback_guards_fail_closed() {
    let mut ext = External::default();
    assert_eq!(ext.selected_provider, None);
    assert!(!ext.remember);
    assert!(!ext.consent_checked);
    assert!(!ext.consent_given);
    assert!(!ext.review_checked);

    let poll1 = ext.begin_poll();
    let poll2 = ext.begin_poll();
    assert!(!ext.accept_poll(poll1));
    assert!(ext.accept_poll(poll2));

    let poll3 = ext.begin_poll();
    let (op1, op1_pause) = ext.begin_op(ExternalActiveOp::SyncNow);
    let (op2, op2_pause) = ext.begin_op(ExternalActiveOp::SyncNow);
    assert_eq!(ext.finish_op(op1, op1_pause), None);
    assert_eq!(ext.finish_op(op2, op2_pause), Some(false));
    // Poll started before op finished is discarded.
    assert!(!ext.accept_poll(poll3));

    ext.remember = true;
    ext.consent_checked = true;
    ext.consent_given = true;
    ext.review_checked = true;
    ext.leave();
    assert!(!ext.remember);
    assert!(!ext.consent_checked);
    assert!(!ext.consent_given);
    assert!(!ext.review_checked);
    assert_eq!(ext.selected_provider, None);
}

#[test]
fn error_mapping_reuses_shared_reasons_and_handles_external_codes() {
    assert_eq!(external_error_key("password_confirmation_mismatch"), None);
    assert_eq!(external_error_key("secure_storage_denied"), None);
    assert_eq!(external_error_key("consent_required"), None);
    assert_eq!(external_error_key("unknown_raw_detail"), None);
    assert_eq!(
        external_error_key("official_sync_enabled"),
        Some("desktop.extSyncOfficialActiveHint")
    );
    assert_eq!(
        external_error_key("private_repo_required"),
        Some("desktop.extSyncErrPrivateRepo")
    );
    assert_eq!(
        external_error_key("stale_review"),
        Some("desktop.extSyncErrStaleReview")
    );
}

fn conflict(id: &str, kind: &str, reason: &str, sensitive: bool) -> ExternalConflict {
    ExternalConflict {
        id: id.into(),
        kind: kind.into(),
        reason: reason.into(),
        sensitive,
        local_ms: Some(1_709_164_800_000),
        remote_ms: Some(1_709_251_200_000),
    }
}

#[test]
fn per_item_conflict_mixed_bulk_fill_pagination_and_incomplete_guard() {
    let items: Vec<ExternalConflict> = (0..12)
        .map(|i| {
            conflict(
                &format!("opaque-id-{i}"),
                if i % 2 == 0 {
                    "dictionary"
                } else {
                    "provider_credentials"
                },
                if i % 3 == 0 {
                    "both_modified"
                } else if i % 3 == 1 {
                    "delete_modify"
                } else {
                    "no_common_baseline"
                },
                i % 2 == 1,
            )
        })
        .collect();

    let mut ext = External::default();
    ext.begin_review("tok-1".into(), items.clone());
    assert!(!ext.review_complete());
    assert!(!ext.review_can_submit());
    assert_eq!(conflict_counts(&items, &ext.review_choices), (0, 0, 0));

    // Partial selection blocks submit.
    assert!(ext.set_item_choice("opaque-id-0", ExternalChoice::Local));
    ext.review_checked = true;
    assert!(!ext.review_complete());
    assert!(!ext.review_can_submit());
    assert_eq!(
        validate_resolve_choices(&items, &ext.review_choices),
        Err("sync_conflict_choice_required")
    );

    // Bulk fill populates all pages and clears confirmation checkbox.
    assert!(ext.fill_all_choices(ExternalChoice::Remote));
    assert!(!ext.review_checked);
    assert!(ext.review_complete());
    assert!(!ext.review_can_submit());
    assert_eq!(conflict_counts(&items, &ext.review_choices), (12, 0, 12));

    // Single-item override across pages produces mixed choices and resets checkbox.
    ext.review_checked = true;
    ext.review_page = 99;
    assert_eq!(
        ext.clamped_review_page(),
        (12usize).div_ceil(REVIEW_PAGE_SIZE) - 1
    );
    assert!(ext.set_item_choice("opaque-id-11", ExternalChoice::Local));
    assert!(!ext.review_checked);
    assert_eq!(conflict_counts(&items, &ext.review_choices), (12, 1, 11));
    assert_eq!(
        validate_resolve_choices(&items, &ext.review_choices),
        Ok(())
    );
    ext.review_checked = true;
    assert!(ext.review_can_submit());

    // Unknown choice IDs are rejected as stale.
    assert!(!ext.set_item_choice("unknown-id", ExternalChoice::Local));
    let mut tampered = BTreeMap::new();
    tampered.insert("unknown-id".into(), ExternalChoice::Local);
    assert_eq!(
        validate_resolve_choices(&items, &tampered),
        Err("stale_review")
    );
}

#[test]
fn stale_review_clears_choices_and_no_conflict_mode_stays_separate() {
    let items = vec![
        conflict("opaque-a", "dictionary", "both_modified", false),
        conflict("opaque-b", "history", "delete_modify", true),
    ];
    let mut ext = External::default();
    ext.begin_review("tok-live".into(), items.clone());
    assert!(ext.fill_all_choices(ExternalChoice::Local));
    ext.review_checked = true;
    ext.review_page = 1;

    let live = ExternalSyncStatus {
        provider: Some(ExternalSyncProvider::S3),
        enabled: true,
        busy: false,
        locked: false,
        remembered: false,
        last_success: None,
        error: None,
        review: Some("tok-live".into()),
        revision: Some("rev-1".into()),
        conflicts: items.clone(),
    };
    assert!(review_matches(&live, "tok-live", &items));

    let mut locked = live.clone();
    locked.locked = true;
    assert!(!review_matches(&locked, "tok-live", &items));

    let mut token_changed = live.clone();
    token_changed.review = Some("tok-new".into());
    assert!(!review_matches(&token_changed, "tok-live", &items));

    let mut conflict_changed = live;
    conflict_changed.conflicts.pop();
    assert!(!review_matches(&conflict_changed, "tok-live", &items));

    ext.invalidate_review();
    assert!(ext.review_stale);
    assert!(ext.review_choices.is_empty());
    assert!(!ext.review_checked);
    assert_eq!(ext.review_page, 0);
    assert!(!ext.review_can_submit());

    // No-conflict initial confirmation mode rejects resolve-items and confirms directly
    // without requiring a meaningless local/remote tie-breaker.
    assert_eq!(
        validate_resolve_choices(&[], &BTreeMap::new()),
        Err("stale_review")
    );
    ext.begin_review("tok-empty".into(), Vec::new());
    assert!(ext.review_complete());
    assert!(!ext.review_can_submit());
    ext.review_checked = true;
    assert!(ext.review_can_submit());
    assert_eq!(
        super::ExternalOp::Resolve {
            review: "tok-empty".into(),
            choice: ExternalChoice::Local,
        }
        .success_key(),
        "desktop.extSyncMergedToast"
    );
    assert_eq!(
        super::ExternalOp::ResolveItems {
            review: "tok-items".into(),
            choices: BTreeMap::new(),
        }
        .success_key(),
        "desktop.extSyncResolvedToast"
    );

    // Duplicate or empty conflict IDs fail closed immediately.
    ext.begin_review(
        "tok-dup".into(),
        vec![
            conflict("same", "dictionary", "both_modified", false),
            conflict("same", "dictionary", "both_modified", false),
        ],
    );
    assert!(ext.review_stale);
    assert!(!ext.review_can_submit());
}

#[test]
fn sensitive_redaction_allowlists_and_timestamp_boundaries() {
    let lang = Language::new("en");
    let sensitive = conflict(
        "secret-opaque-id-999",
        "provider_credentials",
        "unknown_raw",
        true,
    );
    assert_eq!(
        conflict_category_key("provider_credentials"),
        "cloudSyncE2ee.categories.provider_credentials"
    );
    assert_eq!(
        conflict_category_key("raw_unlisted_kind"),
        "cloudSyncE2ee.categories.other"
    );
    assert_eq!(
        conflict_reason_key("both_modified"),
        "cloudSyncE2ee.conflictReasons.both_modified"
    );
    assert_eq!(
        conflict_reason_key("delete_modify"),
        "cloudSyncE2ee.conflictReasons.delete_modify"
    );
    assert_eq!(
        conflict_reason_key("no_common_baseline"),
        "cloudSyncE2ee.conflictReasons.no_common_baseline"
    );
    assert_eq!(
        conflict_reason_key("secret_reason_detail"),
        "cloudSyncE2ee.conflictReasons.other"
    );

    let utc = jiff::tz::TimeZone::UTC;
    let sens_local = conflict_time_display(lang, &sensitive, ExternalChoice::Local, utc.clone());
    let sens_remote = conflict_time_display(lang, &sensitive, ExternalChoice::Remote, utc.clone());
    assert_eq!(sens_local, lang.t("desktop.extSyncTimeUnknown"));
    assert_eq!(sens_remote, lang.t("desktop.extSyncTimeUnknown"));
    assert!(!sens_local.contains("2024"));
    assert!(!sens_local.contains("secret-opaque-id-999"));

    // Leap day, cross-day in local timezone, DST transition, and invalid epochs.
    let leap_ms = jiff::Timestamp::from_millisecond(1_709_164_800_000)
        .unwrap()
        .as_millisecond();
    assert_eq!(
        format_conflict_time_in_tz(Some(leap_ms), utc.clone()),
        Some("2024-02-29 00:00".into())
    );
    let tokyo = jiff::tz::TimeZone::get("Asia/Tokyo").unwrap();
    assert_eq!(
        format_conflict_time_in_tz(Some(leap_ms - 60_000), tokyo),
        Some("2024-02-29 08:59".into())
    );
    let ny = jiff::tz::TimeZone::get("America/New_York").unwrap();
    // 2024-03-10T06:59:00Z -> 01:59 EST; +2 min -> 03:01 EDT.
    let pre_dst = "2024-03-10T06:59:00Z"
        .parse::<jiff::Timestamp>()
        .unwrap()
        .as_millisecond();
    assert_eq!(
        format_conflict_time_in_tz(Some(pre_dst), ny.clone()),
        Some("2024-03-10 01:59".into())
    );
    assert_eq!(
        format_conflict_time_in_tz(Some(pre_dst + 120_000), ny),
        Some("2024-03-10 03:01".into())
    );
    for invalid in [None, Some(0), Some(-1), Some(i64::MIN), Some(i64::MAX)] {
        assert_eq!(format_conflict_time_in_tz(invalid, utc.clone()), None);
    }

    // Verify camelCase JSON contract matches Lead's Core schema.
    let json = r#"{"id":"opaque-1","kind":"style_packs","reason":"delete_modify","sensitive":true,"localMs":1709164800000,"remoteMs":null}"#;
    let decoded: ExternalConflict = serde_json::from_str(json).unwrap();
    assert_eq!(decoded.id, "opaque-1");
    assert_eq!(decoded.kind, "style_packs");
    assert_eq!(decoded.reason, "delete_modify");
    assert!(decoded.sensitive);
    assert_eq!(decoded.local_ms, Some(1_709_164_800_000));
    assert_eq!(decoded.remote_ms, None);

    // Verify all new extSync keys exist in every desktop locale.
    for (code, _) in crate::locale::LANGUAGES {
        let l = Language::new(code);
        for key in [
            "desktop.extSyncReviewBannerCount",
            "desktop.extSyncReviewItemsDesc",
            "desktop.extSyncReviewNoConflictsTitle",
            "desktop.extSyncReviewNoConflictsDesc",
            "desktop.extSyncMergedToast",
            "desktop.extSyncFillAllLocal",
            "desktop.extSyncFillAllRemote",
            "desktop.extSyncSelectionSummary",
            "desktop.extSyncRemainingHint",
            "desktop.extSyncAllSelectedHint",
            "desktop.extSyncTimeLocal",
            "desktop.extSyncTimeRemote",
            "desktop.extSyncTimeUnknown",
            "desktop.extSyncSensitiveBadge",
            "desktop.extSyncSensitiveRisk",
            "desktop.extSyncChoiceShortLocal",
            "desktop.extSyncChoiceShortRemote",
            "desktop.extSyncReviewItemsCheck",
            "desktop.extSyncReviewNoConflictsCheck",
            "desktop.extSyncErrChoicesRequired",
            "desktop.extSyncReviewStaleHint",
            "desktop.extSyncStatePausing",
            "desktop.extSyncPausePending",
            "desktop.extSyncPausePendingShort",
            "desktop.extSyncPauseWhileBusyDesc",
            "desktop.extSyncUpdateCredsAction",
            "desktop.extSyncUpdateCredsTitle",
            "desktop.extSyncUpdateCredsDesc",
            "desktop.extSyncUpdateCredsCheck",
            "desktop.extSyncUpdateCredsSubmit",
            "desktop.extSyncCredentialsUpdatedToast",
            "desktop.extSyncErrTargetMismatch",
        ] {
            assert!(l.find(key).is_some(), "missing {key} for {code}");
        }
    }
}

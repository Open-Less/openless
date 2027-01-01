use super::*;
use crate::{testing::TestDataDir, BackendConfig, BackendDependencies, InMemoryCredentialStore};
use std::sync::Arc;

fn backend(dir: &TestDataDir) -> OpenLessBackend {
    configured(dir, BackendDependencies::unsupported())
}

fn configured(dir: &TestDataDir, mut deps: BackendDependencies) -> OpenLessBackend {
    deps.credential_store = Arc::new(InMemoryCredentialStore::default());
    OpenLessBackend::new(
        BackendConfig {
            data_dir: dir.path().to_owned(),
            ..Default::default()
        },
        deps,
    )
    .unwrap()
}

fn inputs(draft: &ProviderDraft) -> ProviderFields {
    draft
        .inputs()
        .map(|(key, raw)| (key, SecretValue::new(raw)))
        .collect()
}

#[tokio::test]
async fn edits_reject_invalid_input_without_touching_storage_and_normalize_only_on_save() {
    let dir = TestDataDir::new("provider-validation");
    let core = backend(&dir);
    let mut draft = core
        .create_provider_draft(Kind::Llm, DesktopPlatform::MacOs)
        .await
        .unwrap();
    let id = draft.scope().id().unwrap().to_string();
    let mut fields = inputs(&draft);
    draft.mark_change("ark.endpoint");
    fields.remove("ark.endpoint");
    assert_eq!(
        draft.prepare_save(&fields).err(),
        Some(FieldError::MissingInput)
    );
    fields.insert("ark.endpoint", SecretValue::new("https://user@host/"));
    assert_eq!(
        draft.prepare_save(&fields).err(),
        Some(FieldError::Endpoint)
    );
    assert!(draft.has_changes() && !draft.saving());
    assert!(read(&core, Some(&id), "ark.endpoint")
        .await
        .unwrap()
        .is_none());
    fields.insert("ark.endpoint", SecretValue::new(" https://host/v1 "));
    fields.insert("ark.request_format", SecretValue::new("messages"));
    fields.insert(
        "ark.extra_headers",
        SecretValue::new(r#"{"anthropic-version":"2023"}"#),
    );
    assert_eq!(
        draft.prepare_save(&fields).err(),
        Some(FieldError::ProtocolHeaderConflict)
    );
    fields.insert("ark.extra_headers", SecretValue::new(""));
    let key = llm_protocol::CONTEXT_WINDOW_ACCOUNT;
    draft.mark_change(key);
    fields.insert(key, SecretValue::new("61"));
    assert_eq!(
        draft.prepare_save(&fields).err(),
        Some(FieldError::ContextWindow)
    );
    fields.insert(key, SecretValue::new(" 05 "));
    let edit = draft.prepare_save(&fields).unwrap().unwrap();
    draft.mark_change("name");
    fields.insert("name", SecretValue::new("late edit"));
    draft.accept_save(core.save_provider_edit(edit).await.unwrap());
    assert_eq!(draft.saved_value("ark.endpoint"), "https://host/v1");
    assert_eq!(
        read(&core, Some(&id), key)
            .await
            .unwrap()
            .unwrap()
            .expose_secret(),
        "5"
    );
    let pending = draft.prepare_save(&fields).unwrap().unwrap();
    draft.accept_save(core.save_provider_edit(pending).await.unwrap());
    assert_eq!(
        core.list_channels(Kind::Llm).await.unwrap()[0].name,
        "late edit"
    );
    assert!(!draft.has_changes() && !draft.saving());
}

#[tokio::test]
async fn conflicting_edit_preserves_newer_value_and_retries_accept_prior_success() {
    let dir = TestDataDir::new("provider-race");
    let core = backend(&dir);
    let mut draft = core
        .create_provider_draft(Kind::Llm, DesktopPlatform::Linux)
        .await
        .unwrap();
    let id = draft.scope().id().unwrap().to_owned();
    core.record_channel_test(Kind::Llm, id.clone(), true, Some(20), None)
        .await
        .unwrap();
    let mut fields = inputs(&draft);
    fields.insert("ark.endpoint", SecretValue::new("https://local.invalid"));
    fields.insert("ark.model_id", SecretValue::new("local"));
    draft.mark_change("ark.endpoint");
    draft.mark_change("ark.model_id");
    let edit = draft.prepare_save(&fields).unwrap().unwrap();
    write(&core, Some(&id), "ark.model_id", "external".into())
        .await
        .unwrap();
    let Err(error) = core.save_provider_edit(edit).await else {
        panic!("stale write")
    };
    assert_eq!(error.code, BackendErrorCode::Busy);
    assert_eq!(
        read(&core, Some(&id), "ark.model_id")
            .await
            .unwrap()
            .unwrap()
            .expose_secret(),
        "external"
    );
    assert_eq!(
        read(&core, Some(&id), "ark.endpoint")
            .await
            .unwrap()
            .unwrap()
            .expose_secret(),
        "https://local.invalid"
    );
    draft.retry_save();
    write(&core, Some(&id), "ark.model_id", "local".into())
        .await
        .unwrap();
    let edit = draft.prepare_save(&fields).unwrap().unwrap();
    draft.accept_save(core.save_provider_edit(edit).await.unwrap());
    assert!(!draft.has_changes());
    assert!(core.list_channels(Kind::Llm).await.unwrap()[0]
        .last_test
        .is_none());
}

#[tokio::test]
async fn switched_channel_rejects_late_checks_and_destructive_or_stale_writes() {
    use crate::domains::{ProviderApi, ProviderCheckResult, ProviderModelsResult, ProviderRequest};
    use futures_util::future::BoxFuture;
    struct DelayedCheck(Arc<tokio::sync::Notify>);
    impl ProviderApi for DelayedCheck {
        fn validate(
            &self,
            _: ProviderRequest,
        ) -> BoxFuture<'static, Result<ProviderCheckResult, BackendError>> {
            let resume = self.0.clone();
            Box::pin(async move {
                resume.notified().await;
                Ok(ProviderCheckResult { ok: true })
            })
        }
        fn list_models(
            &self,
            _: ProviderRequest,
        ) -> BoxFuture<'static, Result<ProviderModelsResult, BackendError>> {
            unreachable!()
        }
    }
    let dir = TestDataDir::new("provider-replaced");
    let mut deps = BackendDependencies::unsupported();
    let resume = Arc::new(tokio::sync::Notify::new());
    deps.services.provider = Arc::new(DelayedCheck(resume.clone()));
    let core = configured(&dir, deps);
    let mut draft = core
        .create_provider_draft(Kind::Llm, DesktopPlatform::Linux)
        .await
        .unwrap();
    let target = core.list_channels(Kind::Llm).await.unwrap().remove(0);
    let mut fields = inputs(&draft);
    fields.insert("ark.model_id", SecretValue::new("stale"));
    draft.mark_change("ark.model_id");
    let edit = draft.prepare_save(&fields).unwrap().unwrap();
    let mut check = std::pin::pin!(core.check_channel(Kind::Llm, target.clone(), false));
    assert!(futures_util::poll!(&mut check).is_pending());
    core.set_channel_provider_type(Kind::Llm, target.id.clone(), "custom".into())
        .await
        .unwrap();
    resume.notify_one();
    let result = check.await.unwrap();
    assert!(matches!(result, ChannelCheck::Changed));
    assert!(core
        .delete_matching_channel(Kind::Llm, target)
        .await
        .is_err());
    assert!(core.save_provider_edit(edit).await.is_err());
    let rows = core.channel_directory().await.unwrap();
    assert!(rows.llm[0].model.is_empty());
    assert!(rows.llm[0].value.last_test.is_none());
}

#[tokio::test]
async fn suite_migration_skips_proxies_and_never_overwrites_an_existing_suite() {
    let dir = TestDataDir::new("provider-suite");
    let core = backend(&dir);
    let create = |name: &str| core.create_channel(Kind::Llm, "deepseek".into(), name.into());
    let proxy = create("proxy").await.unwrap();
    write(
        &core,
        Some(&proxy),
        "ark.endpoint",
        "https://api.deepseek.com.example.invalid/v1".into(),
    )
    .await
    .unwrap();
    write(&core, Some(&proxy), "ark.api_key", "proxy-value".into())
        .await
        .unwrap();
    core.prepare_deepseek_pipeline().await.unwrap();
    assert!(read(&core, None, deepseek_suite::CONFIG_ACCOUNT)
        .await
        .unwrap()
        .is_none());
    let direct = create("direct").await.unwrap();
    write(&core, Some(&direct), "ark.api_key", "direct-value".into())
        .await
        .unwrap();
    core.prepare_deepseek_pipeline().await.unwrap();
    write(
        &core,
        Some(&direct),
        "ark.api_key",
        "different-value".into(),
    )
    .await
    .unwrap();
    core.prepare_deepseek_pipeline().await.unwrap();
    let suite = core
        .load_provider_draft(ProviderTarget::existing(ProviderScope::Suite))
        .await
        .unwrap();
    assert_eq!(suite.saved_value("suite.key"), "direct-value");
    assert!(!inputs(&suite).contains_key(deepseek_suite::CONFIG_ACCOUNT));
    let snapshot = serde_json::to_string(&core.snapshot()).unwrap();
    assert!(!snapshot.contains("direct-value"));
}

#[tokio::test]
async fn first_volcengine_edit_persists_the_displayed_auth_mode() {
    let dir = TestDataDir::new("provider-auth-default");
    let core = backend(&dir);
    let mut draft = core
        .create_provider_draft(Kind::Asr, DesktopPlatform::MacOs)
        .await
        .unwrap();
    let mut fields = inputs(&draft);
    assert_eq!(fields["volcengine.auth_mode"].expose_secret(), "api_key");
    fields.insert("volcengine.api_key", SecretValue::new("fixture-value"));
    draft.mark_change("volcengine.api_key");
    let edit = draft.prepare_save(&fields).unwrap().unwrap();
    draft.accept_save(core.save_provider_edit(edit).await.unwrap());
    assert_eq!(
        read(&core, draft.scope().id(), "volcengine.auth_mode")
            .await
            .unwrap()
            .unwrap()
            .expose_secret(),
        "api_key"
    );
}

#[tokio::test]
async fn provider_switch_keeps_the_user_endpoint_and_explicit_context_window() {
    let dir = TestDataDir::new("provider-switch");
    let core = backend(&dir);
    let mut draft = core
        .create_provider_draft(Kind::Llm, DesktopPlatform::Linux)
        .await
        .unwrap();
    let mut fields = inputs(&draft);
    for (key, text) in [
        ("ark.endpoint", "https://custom.invalid/v1"),
        (llm_protocol::CONTEXT_WINDOW_ACCOUNT, "15"),
    ] {
        fields.insert(key, SecretValue::new(text));
        draft.mark_change(key);
    }
    let edit = draft.prepare_save(&fields).unwrap().unwrap();
    draft.accept_save(core.save_provider_edit(edit).await.unwrap());
    let ProviderSwitch::Reopen {
        target,
        failed: false,
    } = core
        .switch_provider(draft.target().clone(), "custom".into(), "Custom".into())
        .await
    else {
        panic!("failed to switch")
    };
    let reloaded = core.load_provider_draft(target).await.unwrap();
    assert_eq!(reloaded.scope().provider_id(), "custom");
    assert_eq!(reloaded.saved_value("name"), "Custom");
    assert_eq!(
        reloaded.saved_value("ark.endpoint"),
        "https://custom.invalid/v1"
    );
    assert_eq!(
        reloaded.saved_value(llm_protocol::CONTEXT_WINDOW_ACCOUNT),
        "15"
    );
}

#[test]
fn reorder_and_failover_keep_enabled_groups_and_matching_approvals() {
    use crate::shared_types::BackupChannel;
    let row = |id: &str, provider: &str, enabled: bool, order| Channel {
        value: ChannelSummary {
            id: id.into(),
            name: id.into(),
            provider_type: provider.into(),
            enabled,
            order,
            last_test: None,
        },
        model: String::new(),
    };
    let mut directory = ChannelDirectory {
        llm: vec![
            row("main", "openai", true, 0),
            row("alt", "deepseek", true, 1),
            row("off", "openai", false, 2),
        ],
        ..Default::default()
    };
    let platform = DesktopPlatform::MacOs;
    let mut prefs = crate::UserPreferences::default();
    prefs.llm_failover_channels.push(BackupChannel {
        id: "alt".into(),
        provider_type: "old".into(),
    });
    let choices = directory.backups(platform, Kind::Llm, &prefs);
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].1.id, "alt");
    assert!(!choices[0].2);
    prefs.llm_failover_channels[0].provider_type = "deepseek".into();
    assert!(directory.backups(platform, Kind::Llm, &prefs)[0].2);
    assert_eq!(
        directory.move_channel(platform, Kind::Llm, "off", "main"),
        None
    );
    assert_eq!(
        directory
            .move_channel(platform, Kind::Llm, "alt", "main")
            .unwrap(),
        ["alt", "main", "off"]
    );
}

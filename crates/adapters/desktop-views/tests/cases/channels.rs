use super::*;

#[test]
fn provider_test_errors_and_models_are_scoped_to_the_selected_channel() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.services");
    h.see("Cloud ASR");
    h.click("settings.channels.verify");
    h.expect(|c| matches!(c, Command::Providers(ProviderCommand::Probe(ChannelId(32)))));
    h.see("settings.providers.errors.authFailed");
    h.click("settings.channels.edit");
    h.click("settings.providers.fetchModels");
    h.expect(|c| {
        matches!(
            c,
            Command::ChannelDraft {
                action: DraftAction::ListModels,
                channel: Channel {
                    id: ChannelId(32),
                    ..
                },
                ..
            }
        )
    });
    h.choose("settings.providers.modelLabel", "New ASR");
    h.click("settings.channels.done");
    h.expect(|c|matches!(c,Command::ChannelDraft{action:DraftAction::Save,expected_revision:Revision(14),channel,..} if channel.id==ChannelId(32)&&matches!(&channel.target,ChannelTarget::Cloud(v) if v.model==Some(ProviderModelId("new".into())))));
}

#[test]
fn rejected_monitor_and_account_requests_can_be_retried_without_reopening() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("settings.generalPages.recordingTitle");
    *h.core.reject.lock().unwrap() = Some(CommandError::PermissionDenied);
    h.click("settings.recording.monitor");
    h.see("emptyStates.failed.permissionTitle");
    h.click("settings.recording.monitor");
    h.expect(|c| matches!(c, Command::Dictation(DictationCommand::MonitorMicrophone)));
    h.click("modal.sections.services");
    h.click_nth("settings.channels.add", 1);
    *h.core.reject.lock().unwrap() = Some(CommandError::Unavailable);
    h.click("siwc.addAccount");
    h.see("common.operationFailed");
    h.click("siwc.addAccount");
    h.see("sample@example.invalid");
}

#[test]
fn channel_reordering_uses_visible_role_group_on_pointer_and_keyboard() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.services");
    h.drag("Cloud ASR", "Cloud LLM");
    assert!(!h.submitted(|c| matches!(c, Command::Providers(ProviderCommand::MoveChannel { .. }))));
    h.drag("Cloud ASR", "Backup ASR");
    h.expect(|c| {
        matches!(
            c,
            Command::Providers(ProviderCommand::MoveChannel {
                channel: ChannelId(32),
                target: ChannelId(34),
                expected_revision: Revision(14)
            })
        )
    });
    h.tab_to("Backup ASR");
    h.input(Input::Key(Key::Up));
    h.expect(|c| {
        matches!(
            c,
            Command::Providers(ProviderCommand::MoveChannel {
                channel: ChannelId(34),
                target: ChannelId(32),
                expected_revision: Revision(14)
            })
        )
    });
}

#[test]
fn editing_endpoint_after_delayed_models_cannot_replace_current_draft() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.services");
    h.click("settings.channels.edit");
    let gate = h.defer();
    h.click("settings.providers.fetchModels");
    h.edit(
        "settings.providers.baseUrlLabel",
        "https://other.invalid/v1",
    );
    h.release(gate);
    assert!(!h.visible("settings.providers.modelLabel"));
}

#[test]
fn new_channel_probes_current_draft_and_does_not_require_a_name() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.services");
    h.click("settings.channels.add");
    h.edit("settings.channels.nameLabel", "");
    h.edit(
        "settings.providers.baseUrlLabel",
        "https://custom.invalid/v1",
    );
    h.edit("settings.providers.apiKeyLabel", "temporary");
    h.click("settings.providers.fetchModels");
    h.choose("settings.providers.modelLabel", "New ASR");
    h.click("settings.channels.advanced");
    h.click("settings.providers.asrAdvancedEnableDdcLabel");
    h.click("settings.channels.testConnection");
    h.expect(|c|matches!(c,Command::ChannelDraft{action:DraftAction::Probe,channel,secret:Some(ProviderSecret::ApiKey(input)),..} if channel.name.is_empty()&&*input.0==*b"temporary"&&matches!(&channel.target,ChannelTarget::Cloud(v)if v.advanced.enable_ddc&&v.endpoint.as_deref()==Some("https://custom.invalid/v1"))));
    h.click("settings.channels.done");
    h.expect(|c|matches!(c,Command::ChannelDraft{action:DraftAction::Save,channel,..}if channel.name.is_empty()));
}

#[test]
fn changing_service_drops_old_input_and_reopened_channel_rejects_delayed_results() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.services");
    h.click("settings.channels.edit");
    let gate = h.defer();
    h.click("settings.providers.fetchModels");
    h.click("common.cancel");
    h.click("settings.channels.edit");
    h.release(gate);
    assert!(!h.visible("settings.providers.modelLabel"));
    h.edit("settings.providers.apiKeyLabel", "private");
    h.edit(
        "settings.providers.baseUrlLabel",
        "https://different.invalid/v1",
    );
    h.click("settings.channels.testConnection");
    h.expect(|c|matches!(c,Command::ChannelDraft{action:DraftAction::Probe,channel,secret:None,..} if matches!(&channel.target,ChannelTarget::Cloud(c) if c.credential.is_none())));
}

#[test]
fn realtime_omni_headers_are_secret_and_bailian_capabilities_are_distinct() {
    let mut h = Harness::open();
    h.core.pipeline.replace(Pipeline::Multimodal);
    h.event(EventPayload::Changed(Feature::Providers));
    h.click("shell.footer.settings");
    h.click("modal.sections.services");
    h.click("settings.channels.add");
    h.click("settings.channels.advanced");
    h.choose(
        "settings.providers.realtimeOptions.authLabel",
        "settings.providers.realtimeOptions.headers",
    );
    h.choose(
        "settings.providers.realtimeOptions.effortLabel",
        "settings.providers.realtimeOptions.medium",
    );
    assert!(!h.visible("settings.providers.temperatureLabel"));
    h.edit(
        "settings.providers.secureHeaders",
        r#"{"X-Test":"synthetic"}"#,
    );
    h.click("settings.channels.testConnection");
    h.expect(|c|matches!(c,Command::ChannelDraft{action:DraftAction::Probe,secret:Some(ProviderSecret::ApiKey(v)),channel,..} if *v.0==*br#"{"X-Test":"synthetic"}"#&&matches!(&channel.target,ChannelTarget::Cloud(cloud)if cloud.advanced.headers.is_empty()&&cloud.advanced.realtime.auth_mode==RealtimeAuthMode::Headers&&cloud.advanced.realtime.reasoning_effort==RealtimeEffort::Medium)));
    h.click("common.cancel");
    h.core.pipeline.replace(Pipeline::Traditional);
    h.event(EventPayload::Changed(Feature::Providers));
    h.click("settings.channels.add");
    h.choose(
        "settings.channels.providerLabel",
        "settings.providers.presets.asrBailian",
    );
    h.click("settings.channels.advanced");
    h.choose(
        "settings.providers.bailianProtocolLabel",
        "settings.providers.bailianProtocolOptions.qwen-realtime",
    );
    assert!(!h.visible("settings.providers.asrAdvancedEnableDdcLabel"));
    h.click("settings.channels.testConnection");
    h.expect(|c|matches!(c,Command::ChannelDraft{channel,secret:None,..} if matches!(&channel.target,ChannelTarget::Cloud(c)if c.advanced.bailian_protocol==BailianProtocol::QwenRealtime)));
}

#[test]
fn nested_advanced_form_focus_is_reachable_and_tracks_the_scroll_target() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.services");
    h.click("settings.channels.add");
    h.click("settings.channels.advanced");
    h.tab_to("settings.channels.done");
    h.require_scroll();
    h.input(Input::Key(Key::Escape));
    h.see("settings.providers.pipelineModeLabel");
}

#[test]
fn credential_changes_require_a_fresh_key_and_allow_explicit_optional_auth() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.services");
    h.click("Cloud LLM");
    h.edit("settings.providers.apiKeyLabel", "previous");
    h.edit(
        "settings.providers.baseUrlLabel",
        "https://other.invalid/v1",
    );
    h.click("settings.channels.done");
    assert!(!h.submitted(|c| matches!(
        c,
        Command::ChannelDraft {
            action: DraftAction::Save,
            ..
        }
    )));
    h.see("settings.providers.reenterCredential");
    h.edit("settings.providers.apiKeyLabel", "for previous headers");
    h.click("settings.channels.advanced");
    h.click("settings.providers.extraHeadersLabel");
    h.edit("settings.argumentName", "X-Catalog");
    h.edit("settings.argumentValue", "sample");
    h.click("settings.channels.testConnection");
    h.expect(|c|matches!(c,Command::ChannelDraft{action:DraftAction::Probe,secret:None,channel,..} if matches!(&channel.target,ChannelTarget::Cloud(c) if c.credential.is_none() && c.advanced.headers==[("X-Catalog".to_string(),"sample".to_string())])));
    h.click("settings.channels.done");
    assert!(!h.submitted(|c| matches!(
        c,
        Command::ChannelDraft {
            action: DraftAction::Save,
            ..
        }
    )));
    h.edit("settings.providers.apiKeyLabel", "replacement");
    h.click("settings.channels.done");
    h.expect(|c|matches!(c,Command::ChannelDraft{action:DraftAction::Save,secret:Some(ProviderSecret::ApiKey(key)),..} if &*key.0==b"replacement"));
    h.click("Cloud LLM");
    h.edit("settings.providers.apiKeyLabel", "old destination");
    h.choose(
        "settings.channels.providerLabel",
        "settings.providers.presets.lmstudio",
    );
    h.click("settings.channels.done");
    h.expect(|c|matches!(c,Command::ChannelDraft{action:DraftAction::Save,channel,secret:None,..} if matches!(&channel.target,ChannelTarget::Cloud(c) if c.service.0=="lmstudio"&&c.credential.is_none())));
}

#[test]
fn dual_auth_reopens_without_secret_material_and_rotates_as_a_pair() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.services");
    h.click("settings.channels.add");
    h.edit("settings.channels.nameLabel", "Speech");
    h.choose(
        "settings.providers.volcengineAuthModeLabel",
        "settings.providers.volcengineAuthModeAppIdToken",
    );
    h.edit("settings.providers.volcengineAppKeyLabel", "first");
    h.edit("settings.providers.volcengineAccessKeyLabel", "second");
    h.click("settings.channels.done");
    h.expect(|c|matches!(c,Command::ChannelDraft{action:DraftAction::Save,channel,secret:Some(ProviderSecret::Volcengine{..}),..}if matches!(&channel.target,ChannelTarget::Cloud(c)if c.advanced.volc_dual_auth)));
    h.event(EventPayload::Changed(Feature::Providers));
    h.click("Speech");
    assert_eq!(
        h.value("settings.providers.volcengineAuthModeLabel")
            .as_deref(),
        Some("settings.providers.volcengineAuthModeAppIdToken")
    );
    h.see("settings.providers.volcengineAccessKeyLabel");
    h.click("settings.channels.testConnection");
    h.expect(|c|matches!(c,Command::ChannelDraft{action:DraftAction::Probe,secret:None,channel,..}if matches!(&channel.target,ChannelTarget::Cloud(c)if c.advanced.volc_dual_auth)));
    h.edit("settings.providers.volcengineAppKeyLabel", "rotated");
    h.click("settings.channels.done");
    h.see("settings.providers.reenterCredential");
    h.edit("settings.providers.volcengineAccessKeyLabel", "access");
    h.click("settings.channels.done");
    h.expect(|c|matches!(c,Command::ChannelDraft{action:DraftAction::Save,secret:Some(ProviderSecret::Volcengine{app_key,access_key,..}),..} if &*app_key.0==b"rotated" && &*access_key.0==b"access"));
}

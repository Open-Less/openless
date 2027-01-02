use super::*;

#[test]
fn browser_account_models_attach_only_to_the_current_language_channel() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.services");
    h.click_nth("settings.channels.add", 1);
    assert!(!h.visible("settings.providers.apiKeyLabel"));
    assert!(!h.visible("settings.providers.baseUrlLabel"));
    h.click("siwc.addAccount");
    assert!(
        h.effects()
            .iter()
            .any(|e| matches!(e,Effect::OpenUrl(url) if url=="https://example.invalid/login"))
    );
    h.see("sample@example.invalid");
    let staged = h.last_id();
    assert!(h.disabled("siwc.refreshModels"));
    h.see("siwc.saveToRefresh");
    h.click_nth("siwc.refreshModels", 0);
    assert!(!h.submitted(|c| matches!(c, Command::Providers(ProviderCommand::Account(_)))));
    h.see("sample@example.invalid");
    h.click("siwc.disconnect");
    h.expect(|c|matches!(c,Command::Providers(ProviderCommand::DiscardSignIn(key)) if key.account_channel().is_some_and(|id|*key==credentials::CredentialRef::provider_generation(id,Generation(staged.0)))));
    assert!(!h.submitted(|c| matches!(c, Command::Providers(ProviderCommand::SignOut(_)))));
    assert!(!h.visible("sample@example.invalid"));
    h.choose(
        "settings.channels.providerLabel",
        "settings.providers.presets.codexOAuth",
    );
    h.click("siwc.addAccount");
    h.click_nth("siwc.refreshModels", 0);
    let saved = h.last_id();
    h.choose("settings.providers.modelLabel", "Plan model");
    h.click("settings.channels.done");
    assert!(!h.submitted(|c|matches!(c,Command::Providers(ProviderCommand::DiscardSignIn(key)) if key.account_channel().is_some_and(|id|*key==credentials::CredentialRef::provider_generation(id,Generation(saved.0))))));
    h.event(EventPayload::Changed(Feature::Providers));
    h.click_nth("settings.channels.edit", 3);
    h.see("sample@example.invalid");
    h.click("siwc.refreshModels");
    h.choose("settings.providers.modelLabel", "Updated model");
    h.click("siwc.disconnect");
    h.expect(|c| matches!(c, Command::Providers(ProviderCommand::SignOut(_))));
    assert!(!h.visible("sample@example.invalid"));
    h.expect(|c|matches!(c,Command::ChannelDraft{action:DraftAction::Save,channel,..} if matches!(&channel.target,ChannelTarget::Cloud(cloud) if cloud.service.0=="codex_oauth"&&cloud.credential.as_ref().is_some_and(|key|key.account_channel()==Some(channel.id))&&cloud.model.as_ref().is_some_and(|model|model.0=="model-1"))));
}

#[test]
fn late_saves_and_sign_in_grants_are_scoped_to_the_editor_that_requested_them() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.services");
    h.click("settings.channels.edit");
    h.edit("settings.providers.apiKeyLabel", "SYNTHETIC");
    let gate = h.defer();
    h.click("settings.channels.done");
    h.expect(|c|matches!(c,Command::ChannelDraft{action:DraftAction::Save,secret:Some(ProviderSecret::ApiKey(value)),..} if &*value.0==b"SYNTHETIC"));
    h.click("common.cancel");
    h.click("settings.channels.edit");
    h.edit("settings.channels.nameLabel", "Updated");
    h.release(gate);
    assert_eq!(
        h.value("settings.channels.nameLabel").as_deref(),
        Some("Updated")
    );
    h.click("common.cancel");
    h.click_nth("settings.channels.add", 1);
    h.click("siwc.addAccount");
    h.click("common.cancel");
    h.expect(|c|matches!(c,Command::Providers(ProviderCommand::DiscardSignIn(r)) if r.account_channel().is_some()));
}

#[test]
fn closing_an_unsaved_account_after_refresh_disposes_the_staged_grant() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.services");
    h.click_nth("settings.channels.add", 1);
    h.click("siwc.addAccount");
    let staged = h.last_id();
    h.click_nth("siwc.refreshModels", 0);
    h.see("sample@example.invalid");
    h.input(Input::Key(Key::Escape));
    h.expect(|c|matches!(c,Command::Providers(ProviderCommand::DiscardSignIn(key)) if key.account_channel().is_some_and(|id|*key==credentials::CredentialRef::provider_generation(id,Generation(staged.0)))));
    assert!(h.core.saved_channel.get().is_none());
}

fn staged_channel() -> Harness {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.services");
    h.click_nth("settings.channels.add", 1);
    h.click("siwc.addAccount");
    h.choose("settings.providers.modelLabel", "Plan model");
    h
}

#[test]
fn cancelled_reauthorization_preserves_the_original_grant_and_selection_through_save() {
    let mut h = staged_channel();
    let first = h.last_id();
    let waiting = h.defer();
    h.click("siwc.reauthorize");
    h.see("siwc.states.authorizing");
    assert!(h.disabled("settings.channels.done"));
    h.click_nth("settings.channels.done", 0);
    assert!(h.core.saved_channel.get().is_none());
    h.click("siwc.cancel");
    h.release(waiting);
    h.see("sample@example.invalid");
    assert_eq!(
        h.value("settings.providers.modelLabel").as_deref(),
        Some("Plan model")
    );
    h.click("settings.channels.done");
    let saved = h
        .core
        .saved_channel
        .get()
        .expect("original grant still valid");
    assert!(
        matches!(saved.target,ChannelTarget::Cloud(c)if c.credential==Some(credentials::CredentialRef::provider_generation(saved.id,Generation(first.0))) && c.model==Some(ProviderModelId("model-1".into())))
    );
    h.event(EventPayload::Changed(Feature::Providers));
    h.click_nth("settings.channels.edit", 3);
    h.see("sample@example.invalid");
    h.core.accounts.lock().unwrap().switch_plan();
    h.click("siwc.reauthorize");
    h.see("second@example.invalid");
    h.click("common.cancel");
    h.click_nth("settings.channels.edit", 3);
    h.see("sample@example.invalid");
    assert_eq!(
        h.value("settings.providers.modelLabel").as_deref(),
        Some("Updated model")
    );
}

#[test]
fn plan_replacement_invalidates_an_unavailable_model_and_disposes_only_obsolete_grants() {
    let mut h = staged_channel();
    let late = h.defer_finish();
    h.click("siwc.reauthorize");
    let obsolete = h.last_id();
    h.click("siwc.cancel");
    h.expect(|c| matches!(c,Command::Cancel(id) if *id==obsolete));
    h.see("sample@example.invalid");
    assert_eq!(
        h.value("settings.providers.modelLabel").as_deref(),
        Some("Plan model")
    );
    h.core.accounts.lock().unwrap().switch_plan();
    h.click("siwc.reauthorize");
    let current = h.last_finish();
    h.release(late);
    assert_eq!(h.core.accounts.lock().unwrap().staged_count(), 1);
    h.see("second@example.invalid");
    assert!(!h.visible("sample@example.invalid"));
    assert!(h.disabled("settings.channels.done"));
    assert_eq!(h.value("settings.providers.modelLabel"), None);
    h.choose("settings.providers.modelLabel", "Second model");
    h.click("settings.channels.done");
    let saved = h
        .core
        .saved_channel
        .get()
        .expect("current staged account must still be valid");
    assert!(
        matches!(saved.target,ChannelTarget::Cloud(c)if c.credential==Some(credentials::CredentialRef::provider_generation(saved.id,Generation(current.0))) && c.model==Some(ProviderModelId("model-2".into())))
    );
    assert_eq!(h.core.accounts.lock().unwrap().staged_count(), 0);
}

#[test]
fn closing_during_finish_discards_the_late_grant_and_cannot_replace_the_next_editor() {
    let mut h = staged_channel();
    let late = h.defer_finish();
    h.core.accounts.lock().unwrap().switch_plan();
    h.click("siwc.reauthorize");
    let finish = h.last_id();
    h.host(openless_desktop_views::HostEvent::Close(Surface::Main));
    h.expect(|c| matches!(c,Command::Cancel(id)if *id==finish));
    h.host(openless_desktop_views::HostEvent::Reactivated);
    h.click_nth("settings.channels.add", 1);
    h.click("siwc.addAccount");
    h.release(late);
    h.see("sample@example.invalid");
    assert!(!h.visible("second@example.invalid"));
    assert_eq!(h.core.accounts.lock().unwrap().staged_count(), 1);
    h.click("common.cancel");
    assert_eq!(h.core.accounts.lock().unwrap().staged_count(), 0);
    assert!(h.core.saved_channel.get().is_none());
}

#[test]
fn failed_publication_requires_fresh_authorization_and_clears_stale_identity() {
    let mut h = staged_channel();
    h.core.accounts.lock().unwrap().fail_save = true;
    h.click("settings.channels.done");
    assert!(!h.visible("sample@example.invalid"));
    assert!(!h.visible("settings.providers.modelLabel"));
    assert!(h.disabled("settings.channels.done"));
    assert!(h.core.saved_channel.get().is_none());
    h.click("siwc.addAccount");
    h.choose("settings.providers.modelLabel", "Plan model");
    h.click("settings.channels.done");
    assert!(h.core.saved_channel.get().is_some());
}

#[test]
fn branded_authorization_presets_and_help_keep_provider_identity_private() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.services");
    h.click_nth("settings.channels.add", 1);
    h.see("settings.channels.providerDocs settings.providers.presets.chatgptSiwc");
    h.click("common.cancel");
    h.click("settings.channels.add");
    h.see("settings.channels.providerDocs settings.providers.presets.asrVolcengine");
}

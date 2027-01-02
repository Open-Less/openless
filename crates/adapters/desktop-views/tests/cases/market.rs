use super::*;

#[test]
fn marketplace_queries_and_oauth_keep_private_results_in_the_sign_in_dialog() {
    let mut h = Harness::open();
    h.route("nav.group.style", "nav.marketplace");
    h.edit("marketplace.searchPlaceholder", "text");
    h.expect(|c|matches!(c,Command::Marketplace(MarketplaceCommand::Browse(query)) if query.search.as_deref()==Some("text")));
    h.click("marketplace.oauth.loginBtn");
    h.see("QX12");
    h.click("common.copy");
    assert!(
        h.effects()
            .iter()
            .any(|e| matches!(e,Effect::Copy(s) if s=="QX12"))
    );
    h.click("marketplace.oauth.openBrowserBtn");
    assert!(
        h.effects()
            .iter()
            .any(|e| matches!(e,Effect::OpenUrl(url) if url=="https://example.invalid/device"))
    );
    h.input(Input::Key(Key::Escape));
    h.click("marketplace.oauth.cancelConfirmStop");
    h.expect(|c| {
        matches!(
            c,
            Command::Marketplace(MarketplaceCommand::CancelSignIn(DeviceFlowId(5)))
        )
    });
    assert!(!h.visible("QX12"));
}

#[test]
fn previous_marketplace_replies_do_not_cross_accounts() {
    let mut h = Harness::open();
    let user = |name: &str| {
        Some(MarketplaceAccount {
            id: MarketplaceAccountId(name.into()),
            username: name.into(),
        })
    };
    h.core.account.replace(user("A"));
    h.route("nav.group.style", "nav.marketplace");
    h.click("marketplace.sortLiked");
    h.see("Pack A");
    let gate = h.defer();
    h.edit("marketplace.searchPlaceholder", "delayed");
    h.core.account.replace(None);
    h.event(EventPayload::Changed(Feature::Marketplace));
    h.core.account.replace(user("B"));
    h.event(EventPayload::Changed(Feature::Marketplace));
    h.release(gate);
    assert!(!h.visible("Pack A"));
    h.see("Pack B");
}

#[test]
fn marketplace_detail_like_refreshes_without_reopening() {
    let mut h = Harness::open();
    h.core.account.replace(Some(MarketplaceAccount {
        id: MarketplaceAccountId("alice".into()),
        username: "Alice".into(),
    }));
    h.route("nav.group.style", "nav.marketplace");
    h.see("@Alice · v1.3.0");
    h.click("Pack Alice");
    h.see("Sample prompt with complete instructions");
    h.click("marketplace.downloadZipBtn");
    assert!(h.effects().iter().any(|e|matches!(e,Effect::Save(openless_desktop_views::Export::Style,data) if data==b"isolated-style-archive")));
    assert!(!h.submitted(|c| matches!(c, Command::Marketplace(MarketplaceCommand::Download(_)))));
    h.click("marketplace.installBtn");
    h.expect(
        |c| matches!(c,Command::Marketplace(MarketplaceCommand::Download(id)) if id.0=="alice"),
    );
    assert!(!h.effects().iter().any(|e| matches!(e, Effect::Save(..))));
    h.click("marketplace.likes 0");
    h.see("marketplace.likes 1");
    h.click("marketplace.likes 1");
    h.see("marketplace.likes 0");
}

#[test]
fn draft_style_export_and_publication_wait_for_saved_matching_prompts() {
    let mut h = Harness::open();
    h.core.account.replace(Some(MarketplaceAccount {
        id: MarketplaceAccountId("writer".into()),
        username: "W".into(),
    }));
    h.event(EventPayload::Changed(Feature::Marketplace));
    h.route("nav.group.style", "nav.polishMode");
    h.click("style.pack.selectionTab");
    h.click("style.pack.edit");
    h.edit(
        "style.pack.selectionPromptHint",
        "Instructions for selection",
    );
    h.edit(
        "style.pack.dictationPromptHint",
        "Instructions for dictation",
    );
    let gate = h.defer();
    h.click("style.pack.exportZip");
    h.see("style.pack.exportDirtyFirst");
    assert!(!h.submitted(|c| matches!(
        c,
        Command::Knowledge(KnowledgeCommand::Update(_) | KnowledgeCommand::ExportStyle(_))
    )));
    h.click("desktop.saveAndExport");
    h.expect(|c|matches!(c,Command::Knowledge(KnowledgeCommand::Update(k)) if matches!(&k.changes[..],[KnowledgeChange::SaveStyle(s)] if s.document.selection_prompt.as_deref()==Some("Instructions for selection")&&s.document.instruction=="Instructions for dictation")));
    assert!(!h.submitted(|c| matches!(c, Command::Knowledge(KnowledgeCommand::ExportStyle(_)))));
    h.release(gate);
    h.expect(|c| {
        matches!(
            c,
            Command::Knowledge(KnowledgeCommand::ExportStyle(StyleId(43)))
        )
    });
    h.see("style.pack.fieldName");
    assert_eq!(
        h.value("style.pack.dictationPromptHint").as_deref(),
        Some("Instructions for dictation")
    );
    h.edit("style.pack.fieldName", "Updated name");
    let gate = h.defer();
    h.click("style.pack.publishMarketplace");
    assert!(!h.visible("marketplace.uploadTitle"));
    h.release(gate);
    h.see("marketplace.uploadTitle");
}

#[test]
fn marketplace_late_public_details_do_not_replace_a_newer_author() {
    let mut h = Harness::open();
    let account = |name: &str| {
        Some(MarketplaceAccount {
            id: MarketplaceAccountId(name.to_lowercase()),
            username: name.into(),
        })
    };
    h.core.account.replace(account("Alice"));
    h.route("nav.group.style", "nav.marketplace");
    let wait = h.defer();
    h.click("Pack Alice");
    h.core.account.replace(account("Zoe"));
    h.event(EventPayload::Changed(Feature::Marketplace));
    h.release(wait);
    assert!(!h.visible("Sample prompt with complete instructions"));
    h.see("Pack Zoe");
    h.click("Pack Zoe");
    h.see("Sample prompt with complete instructions");
}

#[test]
fn logged_out_likes_offer_a_return_to_public_listings_without_sign_in() {
    let mut h = Harness::open();
    h.route("nav.group.style", "nav.marketplace");
    h.click("marketplace.sortLiked");
    h.see("emptyStates.noAccess.marketplaceLikedSignInTitle");
    h.see("emptyStates.noAccess.signInGithub");
    h.click("emptyStates.noAccess.backToMarketplace");
    h.see("emptyStates.firstUse.marketplaceCatalogTitle");
    assert!(!h.submitted(|c| matches!(c, Command::Marketplace(MarketplaceCommand::BeginSignIn))));
}

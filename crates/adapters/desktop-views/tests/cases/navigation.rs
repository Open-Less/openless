use super::*;

#[test]
fn keyboard_navigation_expands_groups_and_restores_dialog_focus() {
    let mut h = Harness::open();
    h.see("overview.title");
    h.tab_to("nav.history");
    h.input(Input::Key(Key::Enter));
    h.see("history.title");
    h.click("desktop.notifications");
    h.see("desktop.notificationsEmpty");
    h.input(Input::Key(Key::Escape));
    assert!(h.focused("desktop.notifications"));
    for (group, routes) in [
        (
            "nav.group.style",
            [
                ("nav.polishMode", "style.pack.title"),
                ("nav.marketplace", "marketplace.title"),
                ("appStyles.title", "appStyles.currentDefault"),
            ],
        ),
        (
            "nav.group.tools",
            [
                ("nav.corrections", "vocab.corrections.title"),
                ("nav.translation", "translation.title"),
                ("nav.quickNote", "quickNote.title"),
            ],
        ),
    ] {
        if !h.visible(routes[0].0) {
            h.click(group);
        }
        for (nav, title) in routes {
            h.click(nav);
            h.see(title);
        }
        h.click(group);
        assert!(!h.visible(routes[0].0));
    }
    h.click("nav.vocab");
    h.see("vocab.title");
    h.click("shell.footer.usage");
    h.see("ledger.daily");
    h.see("ledger.rate");
    h.see("78");
    h.see("163");
    h.click("shell.footer.settings");
    h.see("modal.searchPlaceholder");
    h.edit("modal.searchPlaceholder", "microphone");
    h.see("settings.recording.microphoneLabel");
    h.click("settings.recording.microphoneLabel");
    h.see("settings.recording.microphoneDesc");
    h.click("uiRefinement.back");
    h.see("ledger.daily");
    h.click("ledger.services");
    h.see("Cloud ASR");
    h.see("ledger.cache");
}

#[test]
fn appearance_and_sidebar_controls_save_the_selected_native_preferences() {
    let mut h = Harness::open();
    h.click("nav.group.style");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..}) if settings.desktop.typography.sidebar_groups==[true,false]));
    h.click("shell.footer.settings");
    h.click("modal.sections.appearance");
    h.click("uiRefinement.scrollbarsAlways");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..})if settings.desktop.typography.scrollbar_visibility==ScrollbarVisibility::Always));
    h.click("uiRefinement.wide");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..})if settings.desktop.typography.width==ReadingWidth::Wide));
    h.choose("uiRefinement.family", "uiRefinement.fontCjk");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..})if settings.desktop.typography.fonts.body==FontFamily::Cjk&&settings.desktop.typography.fonts.numbers==FontFamily::Cjk&&settings.desktop.typography.fonts.code==FontFamily::Mono));
}

#[test]
fn folded_style_navigation_announces_visibility_and_ignores_stale_child_presses() {
    let mut h = Harness::open();
    h.click("nav.group.style");
    assert_eq!(h.disclosure("nav.group.style"), Some(true));
    let late = h.delayed_click("nav.marketplace");
    h.click("nav.group.style");
    assert_eq!(h.disclosure("nav.group.style"), Some(false));
    assert!(!h.visible("nav.marketplace"));
    late(&mut h);
    h.see("overview.title");
    h.tab_to("nav.group.style");
    h.input(Input::Key(Key::Enter));
    h.input(Input::Key(Key::Tab));
    assert!(h.focused("nav.polishMode"));
}

#[test]
fn page_and_editor_shortcuts_respect_visible_scope() {
    use openless_desktop_ui_kit::Shortcut as Cmd;
    let mut h = Harness::open();
    for (i, label) in [
        "overview.title",
        "history.title",
        "vocab.title",
        "style.pack.title",
        "marketplace.title",
        "appStyles.currentDefault",
        "vocab.corrections.title",
        "translation.title",
        "quickNote.title",
    ]
    .iter()
    .enumerate()
    {
        h.input(Input::Shortcut(Cmd::Navigate(i as u8 + 1)));
        h.see(label);
    }
    h.input(Input::Shortcut(Cmd::Usage));
    h.see("ledger.daily");
    h.input(Input::Shortcut(Cmd::Navigate(3)));
    h.input(Input::Shortcut(Cmd::New));
    h.see("vocab.newWordInputPlaceholder");
    h.input(Input::Shortcut(Cmd::Navigate(4)));
    h.see("vocab.newWordInputPlaceholder");
    h.edit("vocab.newWordInputPlaceholder", "Alpine");
    h.input(Input::Shortcut(Cmd::CommandEnter));
    h.expect(|c|matches!(c, Command::Knowledge(KnowledgeCommand::Update(k)) if matches!(&k.changes[..],[KnowledgeChange::SaveVocabulary(v)] if v.term=="Alpine")));
    h.input(Input::Shortcut(Cmd::Navigate(4)));
    h.input(Input::Shortcut(Cmd::New));
    h.see("style.pack.editorTitle");
    h.edit("style.pack.fieldName", "Meeting");
    h.edit("style.pack.dictationPromptHint", "First");
    h.input(Input::Shortcut(Cmd::Save));
    h.see("style.pack.editorTitle");
    h.edit("style.pack.dictationPromptHint", "Next");
    h.input(Input::Shortcut(Cmd::CommandEnter));
    h.expect(|c|matches!(c,Command::Knowledge(KnowledgeCommand::Update(k)) if k.expected_revision==Revision(85) && matches!(&k.changes[..],[KnowledgeChange::SaveStyle(p)] if p.document.instruction=="Next")));
    h.input(Input::Key(Key::Escape));
    assert!(!h.visible("style.pack.editorTitle"));
}

#[test]
fn settings_filter_commands_and_channel_editor_respect_modal_priority() {
    use openless_desktop_ui_kit::Shortcut as Cmd;
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.shortcuts");
    h.input(Input::Shortcut(Cmd::Find));
    assert!(h.focused("uiRefinement.shortcutsSearch"));
    h.input(Input::Key(Key::Search));
    assert!(h.focused("modal.searchPlaceholder"));
    h.edit("modal.searchPlaceholder", "settings.advancedPages");
    h.input(Input::Key(Key::Down));
    assert!(h.focused("modal.searchPlaceholder"));
    h.input(Input::Key(Key::Enter));
    h.see("settings.recording.polishStrategyEnabledLabel");
    h.click("modal.sections.services");
    h.input(Input::Shortcut(Cmd::New));
    h.see("settings.channels.createTitle");
    h.input(Input::Shortcut(Cmd::Navigate(1)));
    h.see("settings.channels.createTitle");
    h.input(Input::Key(Key::Escape));
    h.see("settings.providers.pipelineModeLabel");
}

#[test]
fn gallery_commands_are_modal_and_the_demonstrations_change_only_preview_state() {
    use openless_desktop_ui_kit::Shortcut as Cmd;
    let mut h = Harness::open();
    h.input(Input::Shortcut(Cmd::Gallery));
    h.see("gallery.tokens");
    h.see("gallery.colors");
    h.input(Input::Shortcut(Cmd::Navigate(2)));
    h.see("gallery.colors");
    h.click("gallery.icons");
    h.click("gallery.replay");
    h.click("gallery.random");
    h.see("1657");
    h.click("gallery.disclose");
    assert!(!h.visible("gallery.disclosureBody"));
    h.click("gallery.controls");
    h.edit("gallery.input", "输入示例");
    h.click("gallery.balanced");
    h.click("gallery.toggle");
    h.click("gallery.feedback");
    h.click("gallery.confirm");
    h.click("common.cancel");
    h.click("gallery.confirm");
    h.click("common.delete");
    h.see("gallery.confirmed");
    h.click("gallery.skeleton");
    h.see("gallery.empty");
    h.input(Input::Shortcut(Cmd::Gallery));
    h.see("overview.title");
    assert!(!h.submitted(|c| matches!(
        c,
        Command::Lifecycle(LifecycleCommand::ProposeSettings { .. }) | Command::History(_)
    )));
}
#[test]
fn tuning_changes_current_preview_and_export_until_reset() {
    use openless_desktop_ui_kit::Shortcut as Cmd;
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.advanced");
    h.click("settings.debug.title");
    h.click("motion.tuning");
    let copy = |h: &mut Harness| {
        h.click("common.copy");
        h.effects()
            .into_iter()
            .find_map(|e| {
                if let Effect::Copy(t) = e {
                    Some(t)
                } else {
                    None
                }
            })
            .unwrap()
    };
    let first = copy(&mut h);
    h.slide_demo("motion.speed", 0.9);
    assert!(!h.disabled("motion.reset"));
    h.slide_demo("motion.squash", 0.5);
    let modified = copy(&mut h);
    assert_ne!(modified, first);
    h.click("motion.replay");
    h.click("motion.reset");
    assert_eq!(copy(&mut h), first);
    h.input(Input::Shortcut(Cmd::MotionTuning));
    assert!(!h.visible("motion.speed"));
    h.click("gallery.open");
    h.see("gallery.tokens");
    h.input(Input::Key(Key::Escape));
    h.see("motion.tuning");
}

use openless_core::{OpenLessBackend, SessionId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranslationOption {
    pub id: String,
    pub selected: bool,
}

fn sole_working_matches_canonical(candidate: &str, working_languages: &[String]) -> bool {
    if working_languages.len() != 1 {
        return false;
    }
    match openless_core::language_catalog::native_language_name(&working_languages[0]) {
        Some(working) => working == candidate,
        None => working_languages[0].trim() == candidate,
    }
}

/// Builds deduplicated, Core-selectable translation target choices while preserving
/// the user's configured target order first, then ensuring the active target is listed,
/// followed by valid working languages and the remaining catalog entries.
pub fn translation_options(
    current_target: &str,
    configured_targets: &[String],
    working_languages: &[String],
    catalog_native_names: &[String],
) -> Vec<TranslationOption> {
    let canonical = |raw: &str| openless_core::language_catalog::native_language_name(raw);
    let current = canonical(current_target);
    let mut seen: Vec<String> = Vec::new();
    let mut push = |raw: &str| {
        let Some(name) = canonical(raw) else {
            return;
        };
        if !openless_core::style_packs::translation_effective(true, &name, working_languages)
            || sole_working_matches_canonical(&name, working_languages)
        {
            return;
        }
        if !seen.iter().any(|existing| existing == &name) {
            seen.push(name);
        }
    };
    for target in configured_targets {
        push(target);
    }
    if let Some(ref active) = current {
        push(active);
    }
    for working in working_languages {
        push(working);
    }
    for name in catalog_native_names {
        push(name);
    }
    seen.into_iter()
        .map(|name| TranslationOption {
            selected: current.as_deref() == Some(name.as_str()),
            id: name,
        })
        .collect()
}

/// Only mutable choices for the current recording can be offered to a host.
pub fn recording_languages(
    core: &OpenLessBackend,
    session: SessionId,
) -> Option<Vec<TranslationOption>> {
    let target = core
        .dictation_translation_target()
        .filter(|target| target.session_id == session && target.mutable)?;
    let (configured, _) = core.list_translation_targets();
    let catalog = openless_core::language_catalog::catalog_entries()
        .into_iter()
        .map(|(_, name)| name)
        .collect::<Vec<_>>();
    Some(translation_options(
        &target.target_language,
        &configured,
        &target.working_languages,
        &catalog,
    ))
}

pub struct StyleOptions {
    pub epoch: u64,
    pub choices: Vec<StyleChoice>,
}

pub struct StyleChoice {
    pub pack: openless_core::StylePack,
    pub selected: bool,
}

pub fn recording_styles(
    core: &OpenLessBackend,
    session: SessionId,
    skip_auto: bool,
    request_session: Option<SessionId>,
) -> Option<StyleOptions> {
    let (target, epoch, enabled) = core.dictation_style_target_with_epoch()?;
    if !enabled || !skip_auto {
        return None;
    }
    style_options(target, epoch, session, request_session)
}

fn style_options(
    target: openless_core::DictationStyleTarget,
    epoch: u64,
    session: SessionId,
    request_session: Option<SessionId>,
) -> Option<StyleOptions> {
    if target.session_id != session || !target.mutable || !target.skip_auto_style {
        return None;
    }
    if request_session.is_some_and(|id| {
        id != session || target.selection != openless_core::DictationStyleSelection::SkipAuto
    }) {
        return None;
    }
    let enabled = target
        .available_styles
        .into_iter()
        .filter(|s| s.enabled)
        .collect::<Vec<_>>();
    let preferred = target
        .polish_style_pack_id
        .as_ref()
        .filter(|id| request_session.is_some() && enabled.iter().any(|s| s.id == **id));
    let selected = preferred.or(target.style_pack_id.as_ref());
    let choices = enabled
        .into_iter()
        .map(|pack| StyleChoice {
            selected: selected == Some(&pack.id),
            pack,
        })
        .collect();
    Some(StyleOptions { epoch, choices })
}

pub fn dispatch<T>(
    core: &OpenLessBackend,
    session_id: SessionId,
    open: bool,
    style: bool,
    operation: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    if open
        && !style
        && !core
            .dictation_translation_target()
            .is_some_and(|active| active.mutable && active.session_id == session_id)
    {
        return Err("recording_translation_required".into());
    }
    operation()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Vec<String> {
        vec![
            "简体中文".into(),
            "繁体中文".into(),
            "English".into(),
            "日本語".into(),
            "한국어".into(),
            "Français".into(),
        ]
    }

    #[test]
    fn default_user_lists_english_selected_and_excludes_sole_working_language() {
        let options = translation_options("English", &[], &["简体中文".into()], &catalog());
        assert_eq!(
            options.first(),
            Some(&TranslationOption {
                id: "English".into(),
                selected: true,
            })
        );
        assert!(options.iter().any(|o| o.id == "繁体中文" && !o.selected));
        assert!(options.iter().any(|o| o.id == "日本語" && !o.selected));
        assert!(!options.iter().any(|o| o.id == "简体中文"));
    }

    #[test]
    fn configured_order_is_preserved_and_aliases_deduplicate() {
        let options = translation_options(
            "en",
            &[
                "日本語".into(),
                "en".into(),
                "English".into(),
                "한국어".into(),
            ],
            &["简体中文".into(), "English".into()],
            &catalog(),
        );
        let ids: Vec<&str> = options.iter().map(|o| o.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "日本語",
                "English",
                "한국어",
                "简体中文",
                "繁体中文",
                "Français"
            ]
        );
        assert_eq!(
            options
                .iter()
                .filter(|o| o.selected)
                .map(|o| o.id.as_str())
                .collect::<Vec<_>>(),
            vec!["English"]
        );
    }

    #[test]
    fn current_target_missing_from_configured_is_still_included_and_selected() {
        let options = translation_options(
            "English",
            &["日本語".into()],
            &["简体中文".into()],
            &catalog(),
        );
        assert_eq!(options[0].id, "日本語");
        assert!(!options[0].selected);
        assert_eq!(options[1].id, "English");
        assert!(options[1].selected);
    }

    #[test]
    fn sole_working_alias_is_excluded_and_invalid_entries_are_ignored() {
        let options = translation_options(
            "unknown-lang",
            &["".into(), "bogus".into(), "繁體中文".into()],
            &["zh-CN".into()],
            &catalog(),
        );
        assert!(!options.iter().any(|o| o.id == "简体中文"));
        assert_eq!(options[0].id, "繁体中文");
        assert!(options.iter().any(|o| o.id == "English"));
        assert!(options.iter().all(|o| !o.selected));
    }

    #[test]
    fn recording_menu_uses_only_enabled_styles_and_its_own_session() {
        use openless_core::{DictationStyleSelection, DictationStyleTarget};
        let session = SessionId::new();
        let pack = |id: &str, enabled| openless_core::StylePack {
            id: id.into(),
            enabled,
            ..openless_core::builtin_intent_pack()
        };
        let mut target = DictationStyleTarget {
            session_id: session,
            selection: DictationStyleSelection::SkipAuto,
            skip_auto_style: true,
            style_pack_id: Some("current".into()),
            style_pack_name: None,
            polish_style_pack_id: Some("polish".into()),
            available_styles: vec![
                pack("current", true),
                pack("off", false),
                pack("polish", true),
            ],
            mutable: true,
        };
        let options = style_options(target.clone(), 42, session, Some(session)).unwrap();
        assert_eq!(options.epoch, 42);
        assert_eq!(options.choices.len(), 2);
        assert!(options.choices[1].selected);
        let local = style_options(target.clone(), 43, session, None).unwrap();
        assert!(local.choices[0].selected);
        target.polish_style_pack_id = Some("off".into());
        assert!(
            style_options(target.clone(), 44, session, Some(session))
                .unwrap()
                .choices[0]
                .selected
        );
        assert!(style_options(target.clone(), 45, session, Some(SessionId::new())).is_none());
        target.selection = DictationStyleSelection::Automatic;
        assert!(style_options(target.clone(), 46, session, Some(session)).is_none());
        target.mutable = false;
        assert!(style_options(target, 47, session, None).is_none());
    }
}

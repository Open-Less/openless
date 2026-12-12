use super::*;
use crate::ime_transaction::FieldKind;

const NOW: u64 = 1_800_000_000;
const POLICY: PrivacyPolicy = PrivacyPolicy {
    field: FieldKind::Normal,
    allow_personalization: true,
};
const BUDGET: VoiceBudget = VoiceBudget {
    max_words: 128,
    max_bytes: 8192,
};

fn term(text: &str, reading: &str) -> ContextTerm {
    ContextTerm {
        text: text.into(),
        readings: vec![reading.into()],
    }
}
fn dict(phrase: &str, hits: u64, enabled: bool) -> DictionaryEntry {
    DictionaryEntry {
        id: phrase.into(),
        phrase: phrase.into(),
        note: Some("private note".into()),
        enabled,
        hits,
        created_at: String::new(),
    }
}
fn names(hub: &mut LexiconHub) {
    hub.update_contacts_context(vec![ContactContext {
        name: term("欧阳", "ou'yang"),
        nickname: Some(term("区阳", "ou'yang")),
        note: None,
    }])
    .unwrap();
}
fn event(title: ContextTerm, time: u64) -> CalendarContext {
    CalendarContext {
        starts_at_unix_secs: time,
        title,
        location: None,
    }
}

#[test]
fn four_layers_share_one_result_but_keep_provenance_and_spelling() {
    let mut hub = LexiconHub::default();
    names(&mut hub);
    hub.update_dictionary(
        vec![dict("欧阳", 0, true), dict("Disabled", 99, false)],
        BTreeMap::new(),
    )
    .unwrap();
    hub.update_calendar_context(
        vec![
            event(term("欧阳", "ou'yang"), NOW),
            event(term("欧扬", "ou'yang"), NOW),
        ],
        NOW,
    )
    .unwrap();
    let mut learned = LearnedTerms::default();
    learned.add("欧阳", 100);
    learned.add("欧洋", 100);
    for query in ["ouyang", "ou'yang", "oy"] {
        let hits = hub.recall(POLICY, query, &learned, NOW);
        assert_eq!(
            hits.iter()
                .map(|h| (&*h.text, h.source))
                .collect::<Vec<_>>(),
            vec![
                ("欧阳", Source::Dictionary),
                ("欧洋", Source::Learned),
                ("区阳", Source::Contacts),
                ("欧扬", Source::Calendar),
            ]
        );
        assert_eq!(
            hits[0].sources,
            [
                Source::Dictionary,
                Source::Learned,
                Source::Contacts,
                Source::Calendar
            ]
        );
    }
    let hits = hub.export_voice_hotwords(POLICY, &learned, NOW, BUDGET);
    assert_eq!(hits.len(), 4);
    assert_eq!(hits[0].text, "欧阳");
    hub.clear_external_context(ExternalContext::Contacts);
    let hits = hub.export_voice_hotwords(POLICY, &learned, NOW, BUDGET);
    assert_eq!(hits.len(), 3);
    assert_eq!(
        hits[0].sources,
        [Source::Dictionary, Source::Learned, Source::Calendar]
    );
    hub.clear_external_context(ExternalContext::All);
    let hits = hub.export_voice_hotwords(POLICY, &learned, NOW, BUDGET);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].sources, [Source::Dictionary, Source::Learned]);
}

#[test]
fn calendar_window_is_symmetric_inclusive_and_prunes_each_pronunciation() {
    let mut hub = LexiconHub::default();
    let w = CALENDAR_WINDOW_SECS;
    hub.update_calendar_context(
        vec![
            event(term("过去", "guo'qu"), NOW - w),
            event(term("将来", "jiang'lai"), NOW + w),
            event(term("更远", "geng'yuan"), NOW + w + 1),
            event(term("太早", "tai'zao"), NOW - w - 1),
            event(term("重名", "zhong'ming"), NOW - w),
            event(term("重名", "chong'ming"), NOW + 3600),
        ],
        NOW,
    )
    .unwrap();
    let learned = LearnedTerms::default();
    let voice = |hub: &LexiconHub, time| hub.export_voice_hotwords(POLICY, &learned, time, BUDGET);
    let start = voice(&hub, NOW);
    assert_eq!(start.len(), 3);
    assert_eq!(start[0].text, "重名");
    assert_eq!(start[1].strength, 1);
    assert_eq!(start[2].strength, 1);
    assert_eq!(voice(&hub, NOW + 3600)[0].strength, start[0].strength + 1);
    assert_eq!(voice(&hub, NOW + 7200)[0].strength, start[0].strength);
    assert!(hub.recall(POLICY, "zm", &learned, NOW + 1).is_empty());
    assert!(hub.expire_calendar(NOW + 1));
    assert!(!hub.calendar.index.contains_key("zm"));
    assert_eq!(hub.recall(POLICY, "cm", &learned, NOW + 1).len(), 1);
    assert_eq!(voice(&hub, NOW + 1).len(), 2);
    assert!(hub.expire_calendar(NOW + 2 * w + 1));
    assert!(hub.calendar.index.is_empty());
    assert!(voice(&hub, NOW + 2 * w + 1).is_empty());
}

#[test]
fn voice_priority_and_utf8_budget_are_independent_hard_caps() {
    let mut hub = LexiconHub::default();
    names(&mut hub);
    hub.update_dictionary(
        vec![
            dict("Abc", 50, true),
            dict("abc", 30, true),
            dict("单字", 10, true),
        ],
        BTreeMap::new(),
    )
    .unwrap();
    let mut learned = LearnedTerms::default();
    learned.add("hot", 30_000);
    let words = |max_words, max_bytes| {
        hub.export_voice_hotwords(
            POLICY,
            &learned,
            NOW,
            VoiceBudget {
                max_words,
                max_bytes,
            },
        )
        .into_iter()
        .map(|h| h.text)
        .collect::<Vec<_>>()
    };
    assert_eq!(words(2, 1024), ["Abc", "单字"]);
    assert_eq!(words(5, 6), ["Abc", "hot"]);
    assert!(words(0, 8192).is_empty());
    assert!(words(128, 0).is_empty());
    hub.update_dictionary(
        (0..200)
            .map(|i| dict(&format!("{i:03}{}", "x".repeat(97)), 1, true))
            .collect(),
        BTreeMap::new(),
    )
    .unwrap();
    let result = words_unbounded(&hub, &learned);
    assert!(result.iter().map(|h| h.text.len()).sum::<usize>() <= MAX_VOICE_BYTES);
    hub.update_dictionary(
        (0..200)
            .map(|i| dict(&format!("w{i:03}"), 1, true))
            .collect(),
        BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(words_unbounded(&hub, &learned).len(), MAX_VOICE_WORDS);
}
fn words_unbounded(hub: &LexiconHub, learned: &LearnedTerms) -> Vec<LexiconHit> {
    hub.export_voice_hotwords(
        POLICY,
        learned,
        NOW,
        VoiceBudget {
            max_words: usize::MAX,
            max_bytes: usize::MAX,
        },
    )
}

#[test]
fn invalid_updates_are_atomic_and_sensitive_policy_does_not_recall_private_terms() {
    use crate::ime_scene::{Scene, ScenePolicy};
    let mut hub = LexiconHub::default();
    names(&mut hub);
    assert_eq!(
        hub.update_contacts_context(vec![ContactContext {
            name: term("other", "invalid reading"),
            nickname: None,
            note: None
        }]),
        Err(Error::InvalidTerm)
    );
    assert!(
        serde_json::from_str::<ContactContext>(r#"{"name":{"text":"Name"},"phone":"123"}"#)
            .is_err()
    );
    let mut learned = LearnedTerms::default();
    learned.add("欧洋", 100);
    assert_eq!(hub.recall(POLICY, "oy", &learned, NOW).len(), 3);
    let scene_policies = [Scene::Unknown, Scene::Password, Scene::Otp, Scene::Payment]
        .map(|s| ScenePolicy::resolve(s, POLICY).privacy(POLICY));
    for policy in scene_policies.into_iter().chain([
        PrivacyPolicy {
            field: FieldKind::Password,
            ..POLICY
        },
        PrivacyPolicy {
            allow_personalization: false,
            ..POLICY
        },
    ]) {
        assert!(hub.recall(policy, "oy", &learned, NOW).is_empty());
        assert!(
            hub.export_voice_hotwords(policy, &learned, NOW, BUDGET)
                .is_empty()
        );
    }
}

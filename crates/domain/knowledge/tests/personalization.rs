use futures::executor::block_on;
use openless_domain_knowledge::*;
use openless_knowledge_contract::*;
use openless_values::*;
use std::sync::Mutex;

fn document() -> StyleDocument {
    StyleDocument {
        name: "Concise".into(),
        description: "For reports".into(),
        instruction: "Preserve all technical terms.".into(),
        examples: vec![StyleExample {
            input: "I mean, yes".into(),
            output: "Yes".into(),
        }],
        output_language: Some(LanguageTag("en-US".into())),
    }
}
fn state() -> KnowledgeState {
    KnowledgeState {
        revision: Revision(4),
        active_style: None,
        styles: vec![],
        routing_rules: vec![],
        vocabulary: vec![],
        vocabulary_presets: vec![],
        corrections: vec![],
        suggestions: vec![],
    }
}

struct Memory(Mutex<KnowledgeState>);
impl KnowledgeStore for Memory {
    fn load(&self) -> BoxFuture<'_, Result<KnowledgeState, KnowledgeStoreError>> {
        Box::pin(async { Ok(self.0.lock().unwrap().clone()) })
    }
    fn commit(
        &self,
        request: KnowledgeCommit,
    ) -> BoxFuture<'_, Result<KnowledgeState, KnowledgeStoreError>> {
        Box::pin(async move {
            let mut s = self.0.lock().unwrap();
            if request.expected_revision != s.revision {
                return Err(KnowledgeStoreError::Conflict {
                    current: s.revision,
                });
            }
            for change in request.changes {
                match change {
                    KnowledgeChange::SaveStyle(p) => {
                        s.styles.retain(|v| v.id != p.id);
                        s.styles.push(p)
                    }
                    KnowledgeChange::DeleteStyle(id) => s.styles.retain(|v| v.id != id),
                    KnowledgeChange::SelectStyle(id) => s.active_style = id,
                    KnowledgeChange::DeleteRoutingRule(id) => {
                        s.routing_rules.retain(|r| r.id != id)
                    }
                    KnowledgeChange::AddSuggestion(item) => s.suggestions.push(item),
                    KnowledgeChange::RemoveSuggestion(id) => {
                        s.suggestions.retain(|item| item.id != id)
                    }
                    KnowledgeChange::SaveCorrection(rule) => s.corrections.push(rule),
                    KnowledgeChange::SaveVocabulary(entry) => s.vocabulary.push(entry),
                    other => panic!("unexpected mutation {other:?}"),
                }
            }
            s.revision.0 += 1;
            Ok(s.clone())
        })
    }
}

#[test]
fn portable_style_import_edit_switch_and_delete() {
    block_on(async {
        let store = Memory(Mutex::new(state()));
        let library = Library::new(&store);
        let defaults = library.seed(Revision(4)).await.unwrap();
        assert_eq!(defaults.styles.len(), 5);
        let archive = StyleArchive.encode(&document()).unwrap();
        let imported = library.import(defaults.revision, &archive).await.unwrap();
        let custom = imported
            .styles
            .iter()
            .find(|p| p.document.name == "Concise")
            .unwrap();
        assert_eq!(custom.document, document());
        let mut edited = custom.clone();
        edited.document.name = "Meeting".into();
        let saved = library
            .update(KnowledgeCommit {
                expected_revision: imported.revision,
                changes: vec![
                    KnowledgeChange::SaveStyle(edited.clone()),
                    KnowledgeChange::SelectStyle(Some(edited.id)),
                ],
            })
            .await
            .unwrap();
        assert_eq!(
            StyleArchive
                .decode(&library.export(edited.id).await.unwrap())
                .unwrap(),
            edited.document
        );
        let switched = library.cycle(saved.revision).await.unwrap();
        assert_eq!(switched.active_style, Some(defaults.styles[0].id));
        let deleted = library
            .update(KnowledgeCommit {
                expected_revision: switched.revision,
                changes: vec![KnowledgeChange::DeleteStyle(edited.id)],
            })
            .await
            .unwrap();
        assert_eq!(deleted.styles, defaults.styles);
        assert!(
            matches!(library.import(imported.revision,&archive).await,Err(LibraryError::Store(KnowledgeStoreError::Conflict{current})) if current==deleted.revision)
        );
        assert_eq!(store.load().await.unwrap(), deleted);
    })
}

#[test]
fn archive_rejects_unsafe_references_unknown_versions_and_oversize_before_import() {
    use std::io::{Cursor, Write};
    use zip::{ZipWriter, write::SimpleFileOptions};
    for (version, prompt, error) in [
        (2, "prompt.md", StyleExchangeError::UnsupportedVersion),
        (1, "../prompt.md", StyleExchangeError::InvalidDocument),
    ] {
        let mut file = ZipWriter::new(Cursor::new(vec![]));
        let manifest = serde_json::json!({
            "schemaVersion":version,"name":"Brief","description":"",
            "promptFile":prompt,"examplesFile":"examples.json"
        });
        for (name, data) in [
            ("manifest.json", manifest.to_string()),
            (prompt, "Summarize.".into()),
            ("examples.json", "[]".into()),
        ] {
            file.start_file(name, SimpleFileOptions::default()).unwrap();
            file.write_all(data.as_bytes()).unwrap();
        }
        assert_eq!(
            StyleArchive.decode(&file.finish().unwrap().into_inner()),
            Err(error)
        );
    }
    let mut large = document();
    large.instruction = "a".repeat(65537);
    assert_eq!(
        StyleArchive.encode(&large),
        Err(StyleExchangeError::InvalidDocument)
    );
}

#[test]
fn routes_respect_domain_boundaries_priority_browser_and_one_session_skip() {
    let mut s = state();
    s.styles = (1..=3)
        .map(|i| StylePack {
            id: StyleId(i),
            document: document(),
        })
        .collect();
    s.active_style = Some(StyleId(1));
    let browser = ApplicationId("browser".into());
    s.routing_rules = vec![
        StyleRoutingRule {
            id: StyleRuleId(1),
            destination: StyleDestination::Application(browser.clone()),
            style: StyleId(2),
            enabled: true,
            priority: 10,
        },
        StyleRoutingRule {
            id: StyleRuleId(2),
            destination: StyleDestination::BrowserScene {
                browser: Some(browser),
                domain: "Example.org".into(),
            },
            style: StyleId(3),
            enabled: true,
            priority: 1,
        },
    ];
    for (app, domain, skip, expected) in [
        ("browser", "news.example.org", false, 3),
        ("browser", "example.org", true, 1),
        ("browser", "notexample.org", false, 2),
        ("other", "example.org", false, 1),
        ("browser", "EXAMPLE.ORG.", false, 3),
    ] {
        assert_eq!(route(&s, app, Some(domain), skip), Some(StyleId(expected)));
    }
    s.routing_rules[1].enabled = false;
    assert_eq!(
        route(&s, "browser", Some("example.org"), false),
        Some(StyleId(2))
    );
}

#[test]
fn manual_edit_creates_reviewable_rules_and_respects_presets() {
    block_on(async {
        let store = Memory(Mutex::new(state()));
        let library = Library::new(&store);
        let s = library
            .observe(
                Revision(4),
                "Use OpenLes today",
                "Use OpenLess today",
                12,
                None,
            )
            .await
            .unwrap();
        let suggestion = s
            .suggestions
            .iter()
            .find(|s| matches!(&s.change, SuggestedChange::Correction { .. }))
            .expect("correction offered alongside vocabulary");
        let review = library
            .review(s.revision, suggestion.id, true)
            .await
            .unwrap();
        assert_eq!(review.source, *suggestion);
        assert_eq!(
            review.applied,
            Some(KnowledgeChange::SaveCorrection(
                review.state.corrections[0].clone()
            ))
        );
        let accepted = review.state;
        assert_eq!(accepted.corrections[0].original, "OpenLes");
        assert_eq!(accepted.corrections[0].replacement, "OpenLess");
        assert_eq!(accepted.suggestions.len(), 1);
        let dismissed = library
            .review(accepted.revision, accepted.suggestions[0].id, false)
            .await
            .unwrap();
        assert!(dismissed.applied.is_none());
        let dismissed = dismissed.state;
        assert!(dismissed.suggestions.is_empty() && dismissed.vocabulary.is_empty());
        let pending = library
            .observe(dismissed.revision, "try ", "try Ferris", 10, None)
            .await
            .unwrap();
        let mut s = library
            .review(pending.revision, pending.suggestions[0].id, true)
            .await
            .unwrap()
            .state;
        assert_eq!(active_terms(&s, None), vec!["Ferris"]);
        s.vocabulary_presets.push(VocabularyPreset {
            id: VocabularyPresetId(1),
            name: "Rust".into(),
            entries: vec![s.vocabulary[0].id],
            enabled: false,
        });
        assert!(active_terms(&s, None).is_empty());
        s.vocabulary_presets[0].enabled = true;
        assert_eq!(active_terms(&s, None), vec!["Ferris"]);
        assert_eq!(
            correct(&s, "OpenLes vs OpenLesX", None),
            "OpenLess vs OpenLesX"
        );
    })
}

#[test]
fn changed_numbers_secrets_negation_and_distant_cursor_do_not_teach() {
    block_on(async {
        let store = Memory(Mutex::new(state()));
        let lib = Library::new(&store);
        for (before, after, cursor) in [
            ("cost 20", "cost 21", 7),
            ("token=abc", "token=xyz", 9),
            ("api key: abc", "api key: xyz", 12),
            ("use foo", "use !!!", 7),
            ("I do approve", "I do not approve", 8),
            ("wrong", "right", 100),
            ("stay", "stay", 1),
        ] {
            assert_eq!(
                lib.observe(Revision(4), before, after, cursor, None)
                    .await
                    .unwrap(),
                state()
            );
        }
        let s = lib
            .observe(Revision(4), "使用声卡", "使用显卡", 3, None)
            .await
            .unwrap();
        assert!(s.suggestions.iter().any(|item|matches!(&item.change,SuggestedChange::Correction{original,replacement,..} if original=="声" && replacement=="显")));
    })
}

#[test]
fn imports_release_archive_with_nested_content_and_ignores_local_identity() {
    use std::io::{Cursor, Write};
    use zip::{ZipWriter, write::SimpleFileOptions};
    let mut file = ZipWriter::new(Cursor::new(vec![]));
    file.add_directory("content/", SimpleFileOptions::default())
        .unwrap();
    let manifest = serde_json::json!({
        "schemaVersion":1, "id":"builtin.raw","name":"Release", "description":"Portable",
        "version":"1.0.0", "baseMode":"light", "tags":[],
        "promptFile":"content/PROMPT.MD","examplesFile":"content/examples.json"
    });
    for (name, data) in [
        ("manifest.json", manifest.to_string()),
        ("content/PROMPT.MD", "Keep it short".into()),
        (
            "content/examples.json",
            r#"[{"title":"Edited","input":"uh yes","output":"yes"}]"#.into(),
        ),
    ] {
        file.start_file(name, SimpleFileOptions::default()).unwrap();
        file.write_all(data.as_bytes()).unwrap();
    }
    let archive = file.finish().unwrap().into_inner();
    block_on(async {
        let store = Memory(Mutex::new(state()));
        let library = Library::new(&store);
        let defaults = library.seed(Revision(4)).await.unwrap();
        let imported = library.import(defaults.revision, &archive).await.unwrap();
        assert_eq!(imported.styles.len(), 6);
        assert_eq!(imported.styles[0], defaults.styles[0]);
        assert_eq!(imported.active_style, defaults.active_style);
        let style = &imported.styles[5].document;
        assert_eq!(style.instruction, "Keep it short");
        assert_eq!(style.examples[0].output, "yes");
    });
}

#[test]
fn marketplace_archive_carries_listing_tags_and_omits_routing() {
    use std::io::Cursor;
    let bytes = StyleArchive
        .encode_tagged(&document(), &["work".into(), "tech".into()])
        .unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let listing: serde_json::Value =
        serde_json::from_reader(archive.by_name("manifest.json").unwrap()).unwrap();
    assert_eq!(listing["tags"], serde_json::json!(["work", "tech"]));
    assert_eq!(listing["name"], "Concise");
    assert!(listing.get("routingRules").is_none());
}

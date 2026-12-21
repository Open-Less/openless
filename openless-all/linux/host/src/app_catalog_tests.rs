use super::*;
use openless_core::app_style_routing::InputApp;

#[test]
fn classification_is_explicit_offline_idempotent_and_respects_remote_categories() {
    super::super::platform_policy::install();
    let mut catalog = AppCatalog::default();
    enrich(&mut catalog);
    let first = catalog.clone();
    enrich(&mut catalog);
    assert_eq!(catalog, first);
    for (program, category) in [
        ("code", "coding"),
        ("firefox", "browser"),
        ("org.mozilla.Thunderbird", "email"),
        ("soffice.bin", "office"),
        ("obsidian", "writing"),
        ("signal-desktop", "chat"),
    ] {
        let app = InputApp {
            id: format!("linux:{program}"),
            name: "User renamed this application".into(),
        };
        assert_eq!(catalog.client_for(&app).unwrap().category, category);
    }
    assert!(catalog
        .client_for(&InputApp {
            id: "linux:unknown".into(),
            name: "Visual Studio Code".into()
        })
        .is_none());
    assert!(catalog
        .client_for(&InputApp {
            id: "linux:my-code-helper".into(),
            name: "code".into()
        })
        .is_none());
    let mut remote: AppCatalog = serde_json::from_str(include_str!(
        "../../../app/crates/openless-core/tests/fixtures/app-catalog.json"
    ))
    .unwrap();
    remote.clients[0].category = "office".into();
    remote.clients[0].name = "Remote name".into();
    remote.clients[0].prompt_guidance = "Remote guidance".into();
    enrich(&mut remote);
    let app = InputApp {
        id: "linux:code".into(),
        name: "code".into(),
    };
    let matched = remote.client_for(&app).unwrap();
    assert_eq!(matched.category, "office");
    assert_eq!(matched.name, "Remote name");
    assert_eq!(matched.prompt_guidance, "Remote guidance");
    let first = remote.clone();
    enrich(&mut remote);
    assert_eq!(remote, first);
}

use openless_desktop_host::catalog;
use openless_domain_lifecycle::Platform;

#[test]
fn installed_styles_and_foreground_applications_follow_the_selected_host() {
    for (platform, id) in [
        (Platform::MacOs, "com.openai.chat"),
        (Platform::Windows, "chatgpt.exe"),
        (Platform::Linux, "chatgpt"),
    ] {
        let catalog = catalog(platform).unwrap();
        assert!(
            catalog
                .applications
                .iter()
                .any(|app| app.application.0 == id
                    && app.catalog_id == "chatgpt"
                    && app.category == "coding")
        );
        assert!(
            catalog
                .presets
                .iter()
                .any(|preset| preset.name == "开发与 AI"
                    && preset.terms.iter().any(|(_, term)| term == "GitHub"))
        );
        assert!(!catalog.structured.document.instruction.trim().is_empty());
        assert!(!catalog.formal.document.examples.is_empty());
    }
}

#[test]
fn sync_requires_fresh_consent_for_the_localized_storage_and_recovery_notice() {
    let notice = openless_desktop_host::sync_disclosure().unwrap();
    assert!(notice.revision.0 > 1);
    let english = notice.localized("en");
    assert!(english.contains("Provider keys stay local by default"));
    assert!(english.contains("HTTPS WebDAV") && english.contains("recovery phrase"));
    let chinese = notice.localized("zh-CN");
    assert!(chinese.contains("服务密钥默认只留在本机"));
    assert!(chinese.contains("HTTPS WebDAV") && chinese.contains("恢复词"));
    assert_eq!(notice.localized("zh-TW"), chinese);
    assert_eq!(notice.localized("fr"), english);
}

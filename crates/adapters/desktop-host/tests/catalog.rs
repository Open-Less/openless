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
        assert!(!catalog.structured.document.instruction.trim().is_empty());
        assert!(!catalog.formal.document.examples.is_empty());
    }
}

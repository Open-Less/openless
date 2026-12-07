//! Reviewed Linux identifiers. No matching against display names, arbitrary
//! substrings, window titles or Windows executable names.
use openless_core::app_catalog::{
    AppCatalog, AppCatalogEnricher, CatalogCategory, CatalogClient, ClientIdentifiers,
};

#[derive(Debug)]
pub struct LinuxCatalogEnricher;

impl AppCatalogEnricher for LinuxCatalogEnricher {
    fn enrich(&self, catalog: &mut AppCatalog) {
        enrich(catalog);
    }
}

pub fn enrich(catalog: &mut AppCatalog) {
    if catalog.schema_version == 0 {
        catalog.schema_version = 1;
        catalog.reviewed_at = "bundled-linux-v1".into();
    }
    for (id, name, english) in [
        ("coding", "编程", "Programming"),
        ("chat", "聊天", "Chat"),
        ("email", "邮件", "Email"),
        ("writing", "写作与笔记", "Writing and notes"),
        ("office", "办公", "Office"),
        ("browser", "浏览器", "Browser"),
    ] {
        if !catalog.categories.iter().any(|category| category.id == id) {
            catalog.categories.push(CatalogCategory {
                id: id.into(),
                name: english.into(),
                prompt_guidance: String::new(),
                details: std::collections::BTreeMap::from([(
                    "labels".into(),
                    serde_json::json!({ "en": english, "zh-CN": name }),
                )]),
            });
        }
    }
    for (id, name, category, programs, desktops) in [
        (
            "vscode",
            "Visual Studio Code",
            "coding",
            &["code", "code-insiders", "code-oss"] as &[&str],
            &["code", "code-insiders", "code-oss"] as &[&str],
        ),
        ("vscodium", "VSCodium", "coding", &["codium"], &["codium"]),
        (
            "jetbrains-idea",
            "IntelliJ IDEA",
            "coding",
            &["idea", "jetbrains-idea"],
            &["jetbrains-idea", "jetbrains-idea-ce"],
        ),
        (
            "jetbrains-pycharm",
            "PyCharm",
            "coding",
            &["pycharm", "jetbrains-pycharm"],
            &["jetbrains-pycharm", "jetbrains-pycharm-ce"],
        ),
        ("kate", "Kate", "coding", &["kate"], &["org.kde.kate"]),
        (
            "sublime-text",
            "Sublime Text",
            "coding",
            &["sublime_text"],
            &["sublime_text"],
        ),
        (
            "google-chrome",
            "Google Chrome",
            "browser",
            &["google-chrome", "google-chrome-stable"],
            &["google-chrome", "com.google.Chrome"],
        ),
        (
            "chromium",
            "Chromium",
            "browser",
            &["chromium", "chromium-browser"],
            &["chromium", "chromium-browser", "org.chromium.Chromium"],
        ),
        (
            "firefox",
            "Firefox",
            "browser",
            &["firefox", "firefox-esr"],
            &["firefox", "firefox-esr", "org.mozilla.firefox"],
        ),
        (
            "brave",
            "Brave",
            "browser",
            &["brave", "brave-browser"],
            &["brave-browser", "com.brave.Browser"],
        ),
        (
            "microsoft-edge",
            "Microsoft Edge",
            "browser",
            &["microsoft-edge", "microsoft-edge-stable"],
            &["microsoft-edge", "com.microsoft.Edge"],
        ),
        (
            "thunderbird",
            "Thunderbird",
            "email",
            &["thunderbird"],
            &["thunderbird", "org.mozilla.Thunderbird"],
        ),
        (
            "evolution",
            "Evolution",
            "email",
            &["evolution"],
            &["org.gnome.Evolution"],
        ),
        ("kmail", "KMail", "email", &["kmail"], &["org.kde.kmail2"]),
        (
            "libreoffice-writer",
            "LibreOffice Writer",
            "office",
            &["libreoffice-writer"],
            &["libreoffice-writer"],
        ),
        (
            "libreoffice-calc",
            "LibreOffice Calc",
            "office",
            &["libreoffice-calc"],
            &["libreoffice-calc"],
        ),
        (
            "libreoffice",
            "LibreOffice",
            "office",
            &["soffice", "soffice.bin", "libreoffice"],
            &["org.libreoffice.LibreOffice", "libreoffice-startcenter"],
        ),
        (
            "onlyoffice",
            "ONLYOFFICE",
            "office",
            &["desktopeditors", "onlyoffice-desktopeditors"],
            &["onlyoffice-desktopeditors", "org.onlyoffice.desktopeditors"],
        ),
        (
            "obsidian",
            "Obsidian",
            "writing",
            &["obsidian"],
            &["obsidian", "md.obsidian.Obsidian"],
        ),
        (
            "joplin",
            "Joplin",
            "writing",
            &["joplin", "joplin-desktop"],
            &["joplin", "net.cozic.joplin_desktop"],
        ),
        (
            "gedit",
            "Text Editor",
            "writing",
            &["gedit", "gnome-text-editor"],
            &["org.gnome.gedit", "org.gnome.TextEditor"],
        ),
        (
            "telegram",
            "Telegram",
            "chat",
            &["telegram-desktop", "Telegram"],
            &["org.telegram.desktop", "telegramdesktop"],
        ),
        (
            "slack",
            "Slack",
            "chat",
            &["slack"],
            &["slack", "com.slack.Slack"],
        ),
        (
            "discord",
            "Discord",
            "chat",
            &["discord", "Discord"],
            &["discord", "com.discordapp.Discord"],
        ),
        (
            "signal",
            "Signal",
            "chat",
            &["signal-desktop"],
            &["signal-desktop", "org.signal.Signal"],
        ),
        (
            "element",
            "Element",
            "chat",
            &["element-desktop"],
            &["element-desktop", "im.riot.Riot"],
        ),
    ] {
        let identifiers = ClientIdentifiers {
            linux_program_names: programs.iter().map(|name| (*name).into()).collect(),
            linux_desktop_ids: desktops.iter().map(|name| (*name).into()).collect(),
            ..Default::default()
        };
        if let Some(client) = catalog.clients.iter_mut().find(|client| client.id == id) {
            // Remote category, name and guidance always win. Supplement only the
            // explicitly reviewed Linux aliases; never copy a Windows stem.
            for name in identifiers.linux_program_names {
                if !client.identifiers.linux_program_names.contains(&name) {
                    client.identifiers.linux_program_names.push(name);
                }
            }
            for name in identifiers.linux_desktop_ids {
                if !client.identifiers.linux_desktop_ids.contains(&name) {
                    client.identifiers.linux_desktop_ids.push(name);
                }
            }
            if !client.platforms.iter().any(|platform| platform == "linux") {
                client.platforms.push("linux".into());
            }
        } else {
            catalog.clients.push(CatalogClient {
                id: id.into(),
                name: name.into(),
                role: "native".into(),
                category: category.into(),
                platforms: vec!["linux".into()],
                identifiers,
                canonical_client_id: None,
                prompt_guidance: String::new(),
                details: Default::default(),
            });
        }
    }
}

#[cfg(test)]
#[path = "app_catalog_tests.rs"]
mod tests;

use serde::Serialize;
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Capability {
    compiled: bool,
    discoverable: Option<bool>,
    authorized: Option<bool>,
    available: bool,
}
fn fact(
    compiled: bool,
    discoverable: Option<bool>,
    authorized: Option<bool>,
    ready: bool,
) -> Capability {
    Capability {
        compiled,
        discoverable,
        authorized,
        available: compiled && discoverable != Some(false) && authorized != Some(false) && ready,
    }
}
pub fn matrix(access: &crate::TextAccess, shortcuts: &crate::GlobalShortcuts) -> serde_json::Value {
    let plugin = crate::plugin_diagnostics();
    let text = access.status();
    let portal = shortcuts.status();
    let remote = crate::remote_desktop::status();
    let flatpak = crate::sandbox_secret::sandboxed();
    serde_json::json!({
        "fcitx5":fact(true,plugin["daemonRunning"].as_bool(),None,plugin["insertionReady"]==true),
        "atspi":fact(true,None,text["enabled"].as_bool(),text["targetAvailable"]==true),
        "globalShortcuts":fact(true,None,portal["enabled"].as_bool(),portal["enabled"]==true),
        "remoteDesktopKeyboard":fact(true,None,remote["enabled"].as_bool(),remote["enabled"]==true&&text["targetAvailable"]==true),
        "ibusEngine":fact(true,None,None,false),
        "extForeignToplevelList":fact(true,None,None,false),
        "xdgActivation":fact(true,None,None,false),
        "sandboxSecrets":fact(true,Some(flatpak),Some(flatpak&&crate::sandbox_secret::ready()),flatpak&&crate::sandbox_secret::ready()),
        "unknownMeansNotProbed":true
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compiled_is_not_permission_or_current_target() {
        assert!(!fact(true, Some(true), Some(false), true).available);
        assert!(!fact(true, Some(false), Some(true), true).available);
        assert!(!fact(true, None, None, false).available);
        assert!(fact(true, Some(true), Some(true), true).available);
        assert!(!fact(false, Some(true), Some(true), true).available);
    }
}

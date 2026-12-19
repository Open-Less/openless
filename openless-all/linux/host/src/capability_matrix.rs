use serde_json::{json, Value};
use std::time::Duration;

fn fact(discoverable: Option<bool>, authorized: Option<bool>, ready: bool) -> Value {
    json!({"compiled": true, "discoverable": discoverable, "authorized": authorized,
        "available": ready && discoverable != Some(false) && authorized != Some(false)})
}

// Keep this order aligned with LinuxTextInserter. A live target is still captured
// afresh for every dictation. Diagnostics must never reserve a target or read text.
fn insertion(data: &Value) -> Value {
    let text = &data["text"];
    let ibus = &data["ibus"];
    let plugin = &data["fcitx"];
    let mut result = json!({
        "fcitx5": fact(plugin["daemonRunning"].as_bool(), None, plugin["insertionReady"] == true),
        "atspi": fact(None, text["enabled"].as_bool(), text["targetAvailable"] == true),
        "ibusEngine": fact(ibus["registered"].as_bool(), None, ibus["selected"] == true),
        "remoteDesktopKeyboard": fact(None, data["portal"]["enabled"].as_bool(), text["enabled"] == true && text["keyboardTargetAvailable"] == true),
        // Synthetic Ctrl+V needs the same portal session plus a clipboard.
        "syntheticCtrlV": fact(None, data["portal"]["enabled"].as_bool(), data["portal"]["enabled"] == true && crate::clipboard_candidates(std::env::var("WAYLAND_DISPLAY").ok().as_deref(), std::env::var("DISPLAY").ok().as_deref(), plugin["insertionReady"] == true).iter().any(|b| *b == crate::ClipboardBackend::Fcitx5 || crate::clipboard_tool_present(*b))),
    });
    // Confirmed order: fcitx5 -> RemoteDesktop -> AT-SPI -> IBus -> Ctrl+V.
    let recommended = ["fcitx5", "remoteDesktopKeyboard", "atspi", "ibusEngine", "syntheticCtrlV"]
        .into_iter()
        .find(|key| result[*key]["available"] == true);
    result["recommendedInsertion"] = json!(recommended);
    result
}

pub fn input_status(access: &crate::TextAccess, shortcuts: &crate::GlobalShortcuts) -> Value {
    let mut data = json!({
        "global": shortcuts.status(), "text": access.status(),
        "fcitx": crate::plugin_diagnostics(), "portal": crate::remote_desktop::status(),
        "ibus": crate::ibus::status(),
    });
    data["insertion"] = insertion(&data);
    data
}

fn portal_interfaces() -> Option<String> {
    let connection = dbus::blocking::Connection::new_session().ok()?;
    let proxy = connection.with_proxy(
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        Duration::from_millis(500),
    );
    let (xml,): (String,) = proxy
        .method_call("org.freedesktop.DBus.Introspectable", "Introspect", ())
        .ok()?;
    Some(xml)
}

pub fn matrix(access: &crate::TextAccess, shortcuts: &crate::GlobalShortcuts) -> Value {
    let mut data = input_status(access, shortcuts);
    let interfaces = portal_interfaces();
    let portal = |name: &str| interfaces.as_ref().map(|xml| xml.contains(name));
    let mut result = data["insertion"].take();
    // Linux advanced-feature declarations. Cursor context and hand-edit
    // observation ride the same verified editable AT-SPI target (plus the
    // fcitx5 surrounding-text leg); clipboard materials ride the native
    // clipboard snapshot collector; streaming raw preview rides the fcitx5
    // committed-target session. `status()` omits the keys entirely when no
    // target/clipboard path exists, and `fact(Some(false), ..)` keeps the
    // claim honest instead of merely optimistic.
    let text_ready = data["text"]["cursorContextAvailable"].as_bool();
    result["cursorContext"] = fact(text_ready.or(data["text"]["enabled"].as_bool()), text_ready, text_ready == Some(true));
    result["editObservation"] = fact(text_ready.or(data["text"]["enabled"].as_bool()), text_ready, text_ready == Some(true));
    result["clipboardMaterials"] = fact(None, data["text"]["clipboardMaterialAvailable"].as_bool(), data["text"]["clipboardMaterialAvailable"].as_bool() == Some(true));
    result["streamingRawPreview"] = fact(data["fcitx"]["daemonRunning"].as_bool(), data["text"]["streamingRawPreviewAvailable"].as_bool(), data["text"]["streamingRawPreviewAvailable"].as_bool() == Some(true));
    result["fcitx5Hotkeys"] = fact(
        data["fcitx"]["daemonRunning"].as_bool(),
        None,
        data["fcitx"]["hotkeysReady"] == true,
    );
    let enabled = data["global"]["enabled"].as_bool();
    result["globalShortcuts"] = fact(
        if enabled == Some(true) {
            Some(true)
        } else {
            portal("org.freedesktop.portal.GlobalShortcuts")
        },
        enabled,
        enabled == Some(true),
    );
    // A live authorized session is stronger evidence than optional introspection.
    let remote = if data["portal"]["enabled"] == true {
        Some(true)
    } else {
        portal("org.freedesktop.portal.RemoteDesktop")
    };
    result["remoteDesktopKeyboard"]["discoverable"] = json!(remote);
    let protocols = crate::foreign_toplevel::protocols();
    let toplevel = protocols.map(|p| p.0);
    let activation = protocols.map(|p| p.1);
    result["extForeignToplevelList"] = fact(toplevel, None, toplevel == Some(true));
    result["xdgActivation"] = fact(activation, None, activation == Some(true));
    let flatpak = crate::sandbox_secret::sandboxed();
    let ready = flatpak && crate::sandbox_secret::ready();
    result["sandboxSecrets"] = fact(Some(flatpak), Some(ready), ready);
    let candidates = crate::clipboard_candidates(
        std::env::var("WAYLAND_DISPLAY").ok().as_deref(),
        std::env::var("DISPLAY").ok().as_deref(),
        data["fcitx"]["loaded"] == true,
    );
    let clipboard: Vec<_> = candidates
        .into_iter()
        .filter(|&backend| {
            backend == crate::ClipboardBackend::Fcitx5 || crate::clipboard_tool_present(backend)
        })
        .map(|backend| backend.as_str())
        .collect();
    result["clipboardCandidates"] = json!(clipboard);
    result["nativeClipboard"] = fact(None, None, crate::clipboard::supported());
    result["unknownMeansNotProbed"] = json!(true);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recommendations_skip_unavailable_and_unauthorized_routes() {
        let mut data = json!({"fcitx":{"daemonRunning":true,"insertionReady":true},
            "text":{"enabled":true,"targetAvailable":true,"keyboardTargetAvailable":true},
            "ibus":{"registered":true,"selected":true},"portal":{"enabled":true}});
        for (expected, group, flag) in [
            ("fcitx5", "fcitx", "daemonRunning"),
            ("remoteDesktopKeyboard", "portal", "enabled"),
            ("atspi", "text", "targetAvailable"),
            ("ibusEngine", "ibus", "selected"),
        ] {
            assert_eq!(insertion(&data)["recommendedInsertion"], expected);
            data[group][flag] = json!(false);
        }
        assert!(insertion(&data)["recommendedInsertion"].is_null());
        assert!(insertion(&Value::Null)["recommendedInsertion"].is_null());
    }
}

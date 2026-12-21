use serde_json::{json, Value};
use std::time::Duration;

fn fact(discoverable: Option<bool>, authorized: Option<bool>, ready: bool) -> Value {
    let probe_state = if ready {
        "verified"
    } else if discoverable == Some(false) || authorized == Some(false) {
        "unavailable"
    } else {
        "failed"
    };
    json!({"compiled": true, "discoverable": discoverable, "authorized": authorized,
        "available": ready && discoverable != Some(false) && authorized != Some(false), "probeState": probe_state})
}

// A live target is still captured
// afresh for every dictation. Diagnostics must never reserve a target or read text.
fn insertion(data: &Value, priority: &[openless_core::LinuxInsertionBackend]) -> Value {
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
    let recommended = openless_core::normalize_linux_insertion_backend_priority(priority)
        .into_iter()
        .map(|backend| match backend {
            openless_core::LinuxInsertionBackend::Fcitx5 => "fcitx5",
            openless_core::LinuxInsertionBackend::RemoteDesktop => "remoteDesktopKeyboard",
            openless_core::LinuxInsertionBackend::AtSpi => "atspi",
            openless_core::LinuxInsertionBackend::Ibus => "ibusEngine",
            openless_core::LinuxInsertionBackend::SyntheticCtrlV => "syntheticCtrlV",
        })
        .find(|key| result[*key]["available"] == true);
    result["recommendedInsertion"] = json!(recommended);
    result
}

pub fn input_status(
    access: &crate::TextAccess,
    shortcuts: &crate::GlobalShortcuts,
    priority: &[openless_core::LinuxInsertionBackend],
) -> Value {
    let mut data = json!({
        "global": shortcuts.status(), "text": access.status(),
        "fcitx": crate::plugin_diagnostics(), "portal": crate::remote_desktop::status(),
        "ibus": crate::ibus::status(),
    });
    data["insertion"] = insertion(&data, priority);
    annotate_connections(&mut data["insertion"]);
    data
}

/// Diagnostics never authorize a portal or select an input method.
fn connection_policy(id: &str) -> (&'static str, &'static str) {
    match id {
        "atspi" => ("automatic", "AT-SPI connects without opening an authorization prompt."),
        "ibusEngine" => ("user", "Enable IBus explicitly, then select the OpenLess engine in your input method settings."),
        "remoteDesktopKeyboard" | "syntheticCtrlV" => ("user", "Requires an explicitly authorized RemoteDesktop session. Diagnostics never restore or request permission."),
        "globalShortcuts" => ("hotkey-manager", "The hotkey manager owns this session. Diagnostics never create another authorization session."),
        "fcitx5" | "fcitx5Hotkeys" => ("external", "Connects to the installed fcitx5 plugin when available. Diagnostics never change the selected input method."),
        _ => ("on-demand", "Checked without reserving a text target. Use depends on session and target support."),
    }
}

fn annotate_connections(result: &mut Value) {
    if let Some(capabilities) = result.as_object_mut() {
        for (id, capability) in capabilities {
            if capability.get("available").is_none() {
                continue;
            }
            let (connection, explanation) = connection_policy(id);
            capability["probe"] = json!("passive");
            capability["connection"] = json!(connection);
            capability["explanation"] = json!(explanation);
        }
    }
}

fn backend_group(ids: impl IntoIterator<Item = &'static str>, selected: Option<&str>) -> Value {
    Value::Array(ids.into_iter().map(|id| {
        let selected = selected == Some(id);
        json!({
            "id": id,
            "available": if selected { Some(true) } else { None },
            "probeState": if selected { "selected" } else { "not-implemented" },
            "explanation": if selected {
                "Selected by the runtime's safe fallback policy for this desktop session."
            } else {
                "Independent probing is not implemented for this backend. Diagnostics are disabled. Runtime checks sources in your configured order when requested and skips failures."
            }
        })
    }).collect())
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

pub fn matrix(
    access: &crate::TextAccess,
    shortcuts: &crate::GlobalShortcuts,
    priority: &[openless_core::LinuxInsertionBackend],
) -> Value {
    let mut data = input_status(access, shortcuts, priority);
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
    result["cursorContext"] = fact(
        text_ready.or(data["text"]["enabled"].as_bool()),
        text_ready,
        text_ready == Some(true),
    );
    result["editObservation"] = fact(
        text_ready.or(data["text"]["enabled"].as_bool()),
        text_ready,
        text_ready == Some(true),
    );
    result["clipboardMaterials"] = fact(
        None,
        data["text"]["clipboardMaterialAvailable"].as_bool(),
        data["text"]["clipboardMaterialAvailable"].as_bool() == Some(true),
    );
    result["streamingRawPreview"] = fact(
        data["fcitx"]["daemonRunning"].as_bool(),
        data["text"]["streamingRawPreviewAvailable"].as_bool(),
        data["text"]["streamingRawPreviewAvailable"].as_bool() == Some(true),
    );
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
    let overlay = match crate::floating_window::floating_backend_for_environment() {
        crate::floating_window::FloatingBackend::WaylandLayerShell => Some("waylandLayerShell"),
        crate::floating_window::FloatingBackend::WaylandXdgToplevel => Some("waylandXdgToplevel"),
        crate::floating_window::FloatingBackend::X11Popup => Some("x11Popup"),
        crate::floating_window::FloatingBackend::Unavailable => None,
    };
    result["backendGroups"] = json!({
        "overlay": backend_group(crate::overlay_backend_priority().get().into_iter().map(|backend| backend.id()), overlay),
        "activeApp": backend_group(crate::active_app_backend_priority().get().into_iter().map(|backend| backend.id()), None),
        "selection": backend_group(crate::selection_backend_priority().get().into_iter().map(|backend| backend.id()), None),
        "overlayFallback": overlay,
        "targetFallback": "Resolved on demand without capturing a target during diagnostics."
    });
    result["unknownMeansNotProbed"] = json!(true);
    annotate_connections(&mut result);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insertion_probe_states_distinguish_verified_unavailable_and_failed() {
        assert_eq!(fact(Some(true), Some(true), true)["probeState"], "verified");
        assert_eq!(fact(Some(false), None, false)["probeState"], "unavailable");
        assert_eq!(fact(None, None, false)["probeState"], "failed");
    }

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
            assert_eq!(insertion(&data, &[])["recommendedInsertion"], expected);
            data[group][flag] = json!(false);
        }
        assert!(insertion(&data, &[])["recommendedInsertion"].is_null());
        assert!(insertion(&Value::Null, &[])["recommendedInsertion"].is_null());
    }
}

#[cfg(test)]
mod priority_tests {
    use super::*;
    use openless_core::LinuxInsertionBackend::{AtSpi, Ibus};

    #[test]
    fn unimplemented_independent_probes_are_never_reported_as_available() {
        let group = backend_group(["first", "selected", "last"], Some("selected"));
        assert_eq!(group[0]["id"], "first");
        assert!(group[0]["available"].is_null());
        assert_eq!(group[0]["probeState"], "not-implemented");
        assert_eq!(group[1]["available"], true);
        assert!(group[2]["available"].is_null());
    }

    #[test]
    fn every_configurable_backend_has_a_diagnostic_entry() {
        let overlay = backend_group(
            openless_core::LinuxOverlayBackend::ALL.map(|backend| backend.id()),
            None,
        );
        let active = backend_group(
            openless_core::LinuxActiveAppBackend::ALL.map(|backend| backend.id()),
            None,
        );
        let selection = backend_group(
            openless_core::LinuxSelectionBackend::ALL.map(|backend| backend.id()),
            None,
        );
        assert_eq!(overlay.as_array().unwrap().len(), 3);
        assert_eq!(active.as_array().unwrap().len(), 4);
        assert_eq!(selection.as_array().unwrap().len(), 3);
        assert!(selection
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["available"].is_null()));
    }

    #[test]
    fn permission_sensitive_backends_remain_user_triggered() {
        let mut result = insertion(&Value::Null, &[]);
        annotate_connections(&mut result);
        for id in ["ibusEngine", "remoteDesktopKeyboard", "syntheticCtrlV"] {
            assert_eq!(result[id]["connection"], "user");
            assert_eq!(result[id]["probe"], "passive");
            assert_eq!(result[id]["available"], false);
        }
        assert_eq!(result["atspi"]["connection"], "automatic");
        assert_eq!(result["fcitx5"]["connection"], "external");
    }

    #[test]
    fn user_order_selects_first_ready_backend_and_falls_back() {
        let mut data = json!({"fcitx":{"daemonRunning":true,"insertionReady":true},
            "text":{"enabled":true,"targetAvailable":true},
            "ibus":{"registered":true,"selected":true}});
        assert_eq!(
            insertion(&data, &[Ibus, AtSpi])["recommendedInsertion"],
            "ibusEngine"
        );
        data["ibus"]["selected"] = json!(false);
        assert_eq!(
            insertion(&data, &[Ibus, AtSpi])["recommendedInsertion"],
            "atspi"
        );
        data["text"]["enabled"] = json!(false);
        assert_eq!(
            insertion(&data, &[Ibus, AtSpi])["recommendedInsertion"],
            "fcitx5"
        );
    }
}

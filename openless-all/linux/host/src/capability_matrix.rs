use serde_json::{json, Value};
use std::time::Duration;

fn fact(discoverable: Option<bool>, authorized: Option<bool>, ready: bool) -> Value {
    // A failed discovery probe dominates: probe failure is neither a
    // denial (`unavailable`) nor evidence about authorization. Only a
    // successful probe may distinguish absent interfaces from live ones.
    let probe_state = if ready {
        "verified"
    } else if discoverable == Some(false) {
        "unavailable"
    } else if discoverable.is_none() {
        "failed"
    } else if authorized == Some(false) {
        // Proven interface (discoverable reached here as Some(true)) with
        // no live session: detected, not a denial and not pending
        // authorization. It may be enabled on demand by explicit action.
        "detected"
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

// Only prerequisite discovery. A selected policy is not an end-to-end test.
fn backend_group(
    ids: impl IntoIterator<Item = &'static str>,
    selected: Option<&str>,
    probe: impl Fn(&str) -> Option<bool>,
) -> Value {
    Value::Array(ids.into_iter().map(|id| {
        let detected = probe(id);
        json!({"id":id, "selected":selected == Some(id), "discoverable":detected,
            "available":detected.filter(|v| !*v),
            "probeState":match detected { Some(true) => "detected", Some(false) => "unavailable", None => "unknown" }})
    }).collect())
}

// None = failed/unknown, Some(empty) = no current owner. Never send a
// request to an activatable destination, including after an owner race.
fn owner_xml(bus: Option<&dbus::blocking::Connection>, name: &str, path: &str) -> Option<String> {
    let bus = bus?;
    let timeout = Duration::from_millis(350);
    let daemon = bus.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", timeout);
    let owner: Result<(String,), _> =
        daemon.method_call("org.freedesktop.DBus", "GetNameOwner", (name,));
    let owner = match owner {
        Ok((owner,)) if owner.starts_with(':') => owner,
        Err(e) if e.name() == Some("org.freedesktop.DBus.Error.NameHasNoOwner") => {
            return Some(String::new())
        }
        _ => return None,
    };
    let (xml,): (String,) = bus
        .with_proxy(owner, path, timeout)
        .method_call("org.freedesktop.DBus.Introspectable", "Introspect", ())
        .ok()?;
    (!xml.is_empty() && xml.len() <= 512 * 1024).then_some(xml)
}

fn provides(xml: Option<&str>, interface: &str, methods: &[&str]) -> Option<bool> {
    let xml = xml?;
    if xml.is_empty() {
        return Some(false);
    }
    let doc = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            nodes_limit: 20000,
            ..Default::default()
        },
    )
    .ok()?;
    let root = doc.root_element();
    if !root.has_tag_name("node") {
        return None;
    }
    let found = root.children().any(|i| {
        i.has_tag_name("interface")
            && i.attribute("name") == Some(interface)
            && methods.iter().all(|m| {
                i.children()
                    .any(|n| n.has_tag_name("method") && n.attribute("name") == Some(*m))
            })
    });
    Some(found)
}

/// Reconcile an authorization-gated capability after discovery.
///
/// Interface presence is only known when introspection succeeded:
/// - `discoverable == Some(true)` with no live session is `detected`:
///   the interface exists and may be enabled on demand by an explicit
///   user action, but diagnostics neither request authorization nor
///   report pending authorization or a denial for the missing session.
///   This also normalizes any legacy `authorization-required` marker.
/// - `discoverable == Some(false)` is an absent interface: `unavailable`.
/// - `discoverable == None` means the probe failed. That is `failed`, not
///   pending authorization and not a denial, and it carries no evidence
///   about authorization, so `authorized` is cleared (unless a live
///   session already proved it) and the capability is not available.
fn reconcile_discoverable_capability(capability: &mut Value) {
    match capability["discoverable"].as_bool() {
        Some(true) if capability["authorized"] == false => {
            capability["probeState"] = json!("detected");
            capability["available"] = json!(false);
        }
        Some(false) => {
            capability["probeState"] = json!("unavailable");
            capability["available"] = json!(false);
        }
        None => {
            // Unknown discovery is never reported available, even if a
            // stale fact claimed readiness or a live-session flag.
            capability["probeState"] = json!("failed");
            capability["available"] = json!(false);
            if capability["authorized"] != true {
                capability["authorized"] = json!(null);
            }
        }
        Some(true) => {}
    }
}

fn env_present(name: &str) -> bool {
    std::env::var(name).is_ok_and(|s| !s.trim().is_empty())
}
fn tool_present(program: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
    std::env::split_paths(&path).any(|dir| {
        dir.is_absolute()
            && std::fs::metadata(dir.join(program))
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}
fn compositor(bus: Option<&dbus::blocking::Connection>, wayland: bool, x11: bool) -> Option<bool> {
    if [
        ("HYPRLAND_INSTANCE_SIGNATURE", "hyprctl"),
        ("NIRI_SOCKET", "niri"),
        ("SWAYSOCK", "swaymsg"),
    ]
    .iter()
    .any(|(key, tool)| env_present(key) && tool_present(tool))
    {
        return Some(true);
    }
    if !wayland && !std::env::var("XDG_SESSION_TYPE").is_ok_and(|v| v == "wayland") {
        return Some(x11);
    }
    if !crate::floating_window::is_gnome_desktop(
        std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref(),
    ) {
        return Some(false);
    }
    let xml = owner_xml(
        bus,
        "org.gnome.Shell.Introspect",
        "/org/gnome/Shell/Introspect",
    );
    provides(
        xml.as_deref(),
        "org.gnome.Shell.Introspect",
        &["GetWindows"],
    )
}

fn overlay_probe(
    id: &str,
    wayland: bool,
    x11: bool,
    snapshot: Option<crate::foreign_toplevel::RegistrySnapshot>,
) -> Option<bool> {
    match id {
        "x11Popup" => Some(!wayland && x11),
        "waylandLayerShell" | "waylandXdgToplevel" if !wayland => Some(false),
        "waylandLayerShell" => snapshot.map(|s| s.compositor && s.layer),
        "waylandXdgToplevel" => snapshot.map(|s| s.compositor && s.xdg),
        _ => None,
    }
}

fn passive_fact(ready: Option<bool>) -> Value {
    match ready {
        Some(ready) => fact(Some(ready), None, ready),
        None => {
            json!({"compiled":true,"discoverable":null,"authorized":null,"available":null,"probeState":"unknown"})
        }
    }
}

pub fn matrix(
    access: &crate::TextAccess,
    shortcuts: &crate::GlobalShortcuts,
    priority: &[openless_core::LinuxInsertionBackend],
) -> Value {
    let mut data = input_status(access, shortcuts, priority);
    let bus = dbus::blocking::Connection::new_session().ok();
    let interfaces = owner_xml(
        bus.as_ref(),
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
    );
    // An inactive portal can still be authorized later by an explicit action.
    let portal = |name: &str| {
        provides(
            interfaces.as_deref().filter(|xml| !xml.is_empty()),
            name,
            &[],
        )
    };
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
    let clipboard_live = data["text"]["clipboardMaterialAvailable"].as_bool();
    result["clipboardMaterials"] = passive_fact(clipboard_live);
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
    result["syntheticCtrlV"]["discoverable"] = json!(remote);
    for id in ["remoteDesktopKeyboard", "syntheticCtrlV", "globalShortcuts"] {
        reconcile_discoverable_capability(&mut result[id]);
    }
    let wayland = env_present("WAYLAND_DISPLAY");
    let x11 = env_present("DISPLAY");
    let registry = wayland
        .then(crate::foreign_toplevel::registry_snapshot)
        .flatten();
    let toplevel = if wayland {
        registry.map(|s| s.toplevel)
    } else {
        Some(false)
    };
    let activation = if wayland {
        registry.map(|s| s.activation)
    } else {
        Some(false)
    };
    result["extForeignToplevelList"] = passive_fact(toplevel);
    result["xdgActivation"] = passive_fact(activation);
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
    result["nativeClipboard"] = passive_fact(clipboard_live);
    let priority = crate::overlay_backend_priority().get();
    let overlay = match crate::floating_window::floating_backend_with_priority(
        wayland.then_some("wayland"),
        x11.then_some("x11"),
        registry.map(|s| s.layer),
        &priority,
    ) {
        crate::floating_window::FloatingBackend::WaylandLayerShell => Some("waylandLayerShell"),
        crate::floating_window::FloatingBackend::WaylandXdgToplevel => Some("waylandXdgToplevel"),
        crate::floating_window::FloatingBackend::X11Popup => Some("x11Popup"),
        crate::floating_window::FloatingBackend::Unavailable => None,
    };
    let plugin = owner_xml(
        bus.as_ref(),
        crate::fcitx5::DESTINATION,
        crate::fcitx5::OBJECT_PATH,
    );
    let fcitx = |methods: &[&str]| provides(plugin.as_deref(), crate::fcitx5::INTERFACE, methods);
    let text = data["text"]["enabled"].as_bool();
    let active = backend_group(
        crate::active_app_backend_priority()
            .get()
            .into_iter()
            .map(|b| b.id()),
        None,
        |id| match id {
            "fcitx5" => fcitx(&["GetFocusedInputProgram"]),
            "atSpi2" => text,
            "foreignToplevel" => toplevel,
            "compositor" => compositor(bus.as_ref(), wayland, x11),
            _ => None,
        },
    );
    let selection = backend_group(
        crate::selection_backend_priority()
            .get()
            .into_iter()
            .map(|b| b.id()),
        None,
        |id| match id {
            "fcitx5" => fcitx(&[
                "CaptureSelectionTarget",
                "ApplySelectionTarget",
                "CaptureFocusedSelectionTarget",
                "ApplyFocusedSelectionTarget",
                "GetSelectionText",
            ]),
            "atSpi2" => text,
            "primary" => Some(
                (wayland && tool_present("wl-paste"))
                    || (x11 && (tool_present("xclip") || tool_present("xsel"))),
            ),
            _ => None,
        },
    );
    let overlays = backend_group(priority.into_iter().map(|b| b.id()), overlay, |id| {
        overlay_probe(id, wayland, x11, registry)
    });
    result["backendGroups"] = json!({
        "overlay": overlays, "activeApp": active, "selection": selection,
        "overlayFallback": overlay,
        "targetFallback": "Resolved on demand without capturing a target during diagnostics."
    });
    result["unknownMeansNotProbed"] = json!(false);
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
        // A failed probe must not masquerade as unavailable/denied merely
        // because no session happens to be live.
        assert_eq!(fact(None, Some(false), false)["probeState"], "failed");
        // A proven interface with no live session is merely detected:
        // not unavailable, not pending authorization, not denied.
        assert_eq!(fact(Some(true), Some(false), false)["probeState"], "detected");
        assert_eq!(fact(Some(true), Some(false), false)["available"], false);
    }

    #[test]
    fn unknown_probe_is_neither_pending_nor_denied_nor_authorized() {
        // Introspection failed (discoverable=None) and no session is live:
        // probe failure, with no evidence about authorization.
        let mut cap = json!({"discoverable": null, "authorized": false,
            "available": false, "probeState": "unavailable"});
        reconcile_discoverable_capability(&mut cap);
        assert_eq!(cap["probeState"], "failed");
        assert!(cap["authorized"].is_null());
        assert_eq!(cap["available"], false);
        // Interface proven present but no session established: detected
        // only (even a legacy authorization-required marker is
        // normalized away) -- never pending, never a denial.
        let mut pending = json!({"discoverable": true, "authorized": false,
            "available": false, "probeState": "authorization-required"});
        reconcile_discoverable_capability(&mut pending);
        assert_eq!(pending["probeState"], "detected");
        assert_eq!(pending["authorized"], false);
        assert_eq!(pending["available"], false);
        // Interface proven absent: unavailable, never pending.
        let mut absent = json!({"discoverable": false, "authorized": false,
            "available": false, "probeState": "failed"});
        reconcile_discoverable_capability(&mut absent);
        assert_eq!(absent["probeState"], "unavailable");
        // A live session with no ready target keeps its evidence and its
        // distinct not-ready state instead of becoming pending/denied.
        let mut live = json!({"discoverable": true, "authorized": true,
            "available": false, "probeState": "failed"});
        reconcile_discoverable_capability(&mut live);
        assert_eq!(live["probeState"], "failed");
        assert_eq!(live["authorized"], true);
    }

    #[test]
    fn recommendations_skip_unavailable_and_unauthorized_routes() {
        let mut data = json!({"fcitx":{"daemonRunning":true,"insertionReady":true},
            "text":{"enabled":true,"targetAvailable":true,"keyboardTargetAvailable":true},
            "ibus":{"registered":true,"selected":true},"portal":{"enabled":true}});
        for (expected, group, flag) in [
            ("fcitx5", "fcitx", "daemonRunning"),
            ("atspi", "text", "targetAvailable"),
            ("ibusEngine", "ibus", "selected"),
            ("remoteDesktopKeyboard", "portal", "enabled"),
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
    fn passive_checks_do_not_claim_runtime_success() {
        let group = backend_group(
            ["first", "selected", "last"],
            Some("selected"),
            |id| match id {
                "first" => Some(false),
                "selected" => Some(true),
                _ => None,
            },
        );
        assert_eq!(group[0]["available"], false);
        assert_eq!(group[1]["selected"], true);
        assert_eq!(group[1]["probeState"], "detected");
        assert!(group[1]["available"].is_null());
        assert_eq!(group[2]["probeState"], "unknown");
        assert!(passive_fact(None)["available"].is_null());
    }
    #[test]
    fn every_configurable_backend_has_a_diagnostic_entry() {
        let overlay = openless_core::LinuxOverlayBackend::ALL.map(|b| b.id());
        let active = openless_core::LinuxActiveAppBackend::ALL.map(|b| b.id());
        let selection = openless_core::LinuxSelectionBackend::ALL.map(|b| b.id());
        assert_eq!((overlay.len(), active.len(), selection.len()), (3, 4, 3));
        for ids in [&overlay[..], &active[..], &selection[..]] {
            let group = backend_group(ids.iter().copied(), None, |_| None);
            assert_eq!(group.as_array().unwrap().len(), ids.len());
            for (index, id) in ids.iter().enumerate() {
                assert_eq!(group[index]["id"], *id);
                assert!(group[index]["available"].is_null());
            }
        }
    }
    #[test]
    fn registry_timeout_and_xwayland_are_not_overlay_successes() {
        assert_eq!(overlay_probe("waylandXdgToplevel", true, true, None), None);
        assert_eq!(overlay_probe("x11Popup", true, true, None), Some(false));
        assert_eq!(overlay_probe("x11Popup", false, true, None), Some(true));
        let registry = crate::foreign_toplevel::RegistrySnapshot {
            compositor: true,
            xdg: true,
            ..Default::default()
        };
        assert_eq!(
            overlay_probe("waylandXdgToplevel", true, true, Some(registry)),
            Some(true)
        );
        assert_eq!(
            overlay_probe("waylandLayerShell", true, true, Some(registry)),
            Some(false)
        );
    }
    #[test]
    fn introspection_matches_exact_interface_and_methods() {
        let xml = Some(
            r#"<node><interface name="plugin"><method name="ReadExtra"/></interface><interface name="other"><method name="Read"/></interface></node>"#,
        );
        assert_eq!(provides(xml, "plugin", &["Read"]), Some(false));
        assert_eq!(provides(xml, "plugin", &["ReadExtra"]), Some(true));
        assert_eq!(provides(Some(""), "plugin", &[]), Some(false));
        assert_eq!(provides(Some("bad"), "plugin", &[]), None);
        assert_eq!(provides(None, "plugin", &[]), None);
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

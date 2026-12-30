use std::{
    collections::HashMap,
    os::fd::AsRawFd,
    time::{Duration, Instant},
};
use wayland_client::{
    protocol::{wl_callback, wl_registry},
    Connection, Dispatch, EventQueue, Proxy, QueueHandle,
};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1 as handle, ext_foreign_toplevel_list_v1 as list,
};
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowIdentity {
    pub identifier: String,
    pub app_id: String,
}
#[derive(Default)]
struct Entry {
    identifier: Option<String>,
    app_id: Option<String>,
    done: bool,
}
impl Entry {
    fn apply(&mut self, event: handle::Event) {
        match event {
            handle::Event::Identifier { identifier } => {
                self.identifier = bounded(identifier);
                self.done = false;
            }
            handle::Event::AppId { app_id } => {
                self.app_id = bounded(app_id);
                self.done = false;
            }
            handle::Event::Done => self.done = true,
            _ => {}
        }
    }
}
#[derive(Default)]
struct State {
    overlay_globals: HashMap<u32, String>,
    activation: Option<u32>,
    global: Option<(u32, u32)>,
    windows: HashMap<wayland_client::backend::ObjectId, Entry>,
    syncs: u32,
    finished: bool,
}
fn bounded(value: String) -> Option<String> {
    (!value.is_empty() && value.len() <= 512 && !value.chars().any(char::is_control))
        .then_some(value)
}
fn collect(entries: impl Iterator<Item = Entry>) -> Vec<WindowIdentity> {
    let mut windows: Vec<_> = entries
        .filter(|entry| entry.done)
        .filter_map(|entry| {
            Some(WindowIdentity {
                identifier: entry.identifier?,
                app_id: entry.app_id?,
            })
        })
        .collect();
    windows.sort_by(|a, b| a.identifier.cmp(&b.identifier));
    windows
}
// Inspect the registry only. Do not mint a launch token or enumerate windows.
pub(crate) fn protocols() -> Option<(bool, bool)> {
    registry_snapshot().map(|s| (s.toplevel, s.activation))
}
#[derive(Clone, Copy, Default)]
pub(crate) struct RegistrySnapshot {
    pub toplevel: bool,
    pub activation: bool,
    pub layer: bool,
    pub xdg: bool,
    pub compositor: bool,
}
pub(crate) fn registry_snapshot() -> Option<RegistrySnapshot> {
    std::env::var_os("WAYLAND_DISPLAY")?;
    let connection = Connection::connect_to_env().ok()?;
    let mut queue = connection.new_event_queue::<State>();
    let qh = queue.handle();
    let _registry = connection.display().get_registry(&qh, ());
    connection.display().sync(&qh, ());
    let mut state = State::default();
    let deadline = Instant::now() + Duration::from_millis(250);
    pump(&connection, &mut queue, &mut state, 1, deadline)?;
    let has = |interface: &str| state.overlay_globals.values().any(|v| v == interface);
    Some(RegistrySnapshot {
        toplevel: state.global.is_some_and(|(_, v)| v > 0),
        activation: state.activation.is_some(),
        layer: has("zwlr_layer_shell_v1"),
        xdg: has("xdg_wm_base"),
        compositor: has("wl_compositor"),
    })
}

pub fn inventory() -> Option<Vec<WindowIdentity>> {
    std::env::var_os("WAYLAND_DISPLAY")?;
    let deadline = Instant::now() + Duration::from_millis(250);
    let connection = Connection::connect_to_env().ok()?;
    let mut queue = connection.new_event_queue::<State>();
    let qh = queue.handle();
    let display = connection.display();
    let registry = display.get_registry(&qh, ());
    display.sync(&qh, ());
    let mut state = State::default();
    pump(&connection, &mut queue, &mut state, 1, deadline)?;
    let (name, version) = state.global?;
    if version == 0 {
        return None;
    }
    let _list: list::ExtForeignToplevelListV1 = registry.bind(name, version.min(1), &qh, ());
    display.sync(&qh, ());
    pump(&connection, &mut queue, &mut state, 2, deadline)?;
    if state.finished {
        return None;
    }
    Some(collect(state.windows.into_values()))
}
fn pump(
    connection: &Connection,
    queue: &mut EventQueue<State>,
    state: &mut State,
    stage: u32,
    deadline: Instant,
) -> Option<()> {
    while state.syncs < stage {
        queue.dispatch_pending(state).ok()?;
        if state.syncs >= stage {
            break;
        }
        connection.flush().ok()?;
        if Instant::now() >= deadline {
            return None;
        }
        if let Some(reader) = queue.prepare_read() {
            let mut fd = libc::pollfd {
                fd: reader.connection_fd().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            if unsafe {
                libc::poll(
                    &mut fd,
                    1,
                    deadline
                        .saturating_duration_since(Instant::now())
                        .as_millis()
                        .min(250) as i32,
                )
            } <= 0
            {
                return None;
            }
            reader.read().ok()?;
        }
    }
    Some(())
}
impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == "xdg_activation_v1" && version > 0 => state.activation = Some(name),
            wl_registry::Event::GlobalRemove { name } if state.activation == Some(name) => {
                state.activation = None;
            }
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == "ext_foreign_toplevel_list_v1" => {
                state.global = Some((name, version))
            }
            wl_registry::Event::GlobalRemove { name }
                if state.global.is_some_and(|(bound, _)| bound == name) =>
            {
                state.global = None;
                state.finished = true;
            }
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if version > 0
                && matches!(
                    interface.as_str(),
                    "zwlr_layer_shell_v1" | "xdg_wm_base" | "wl_compositor"
                ) =>
            {
                state.overlay_globals.insert(name, interface);
            }
            wl_registry::Event::GlobalRemove { name } => {
                state.overlay_globals.remove(&name);
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_callback::WlCallback, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        state.syncs += 1;
    }
}
impl Dispatch<list::ExtForeignToplevelListV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &list::ExtForeignToplevelListV1,
        event: list::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            list::Event::Toplevel { toplevel } => {
                if state.windows.len() < 256 {
                    state.windows.insert(toplevel.id(), Entry::default());
                } else {
                    toplevel.destroy();
                }
            }
            list::Event::Finished => state.finished = true,
            _ => {}
        }
    }
    wayland_client::event_created_child!(State,list::ExtForeignToplevelListV1,[0=>(handle::ExtForeignToplevelHandleV1,())]);
}
impl Dispatch<handle::ExtForeignToplevelHandleV1, ()> for State {
    fn event(
        state: &mut Self,
        proxy: &handle::ExtForeignToplevelHandleV1,
        event: handle::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let handle::Event::Closed = event {
            state.windows.remove(&proxy.id());
            proxy.destroy();
            return;
        }
        let Some(entry) = state.windows.get_mut(&proxy.id()) else {
            return;
        };
        entry.apply(event);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn batches_require_done_and_invalid_updates_cannot_reuse_old_identity() {
        let mut entry = Entry::default();
        entry.apply(handle::Event::Identifier {
            identifier: "stable-id".into(),
        });
        entry.apply(handle::Event::AppId {
            app_id: "org.editor".into(),
        });
        assert!(!entry.done);
        entry.apply(handle::Event::Done);
        assert!(entry.done);
        entry.apply(handle::Event::Title {
            title: "private title".into(),
        });
        assert!(entry.done);
        entry.apply(handle::Event::AppId {
            app_id: "invalid\n".into(),
        });
        assert!(!entry.done);
        entry.apply(handle::Event::Done);
        assert!(collect(std::iter::once(entry)).is_empty());
    }
    #[test]
    fn inventories_have_stable_order_without_inventing_focus() {
        let entries = ["z", "a"].map(|id| Entry {
            identifier: Some(id.into()),
            app_id: Some("org.editor".into()),
            done: true,
        });
        let windows = collect(entries.into_iter());
        assert_eq!(
            windows
                .iter()
                .map(|w| w.identifier.as_str())
                .collect::<Vec<_>>(),
            ["a", "z"]
        );
        assert!(collect(std::iter::empty()).is_empty());
    }
    #[test]
    fn inventory_is_not_focus_and_only_complete_bounded_identities_are_exposed() {
        let entries = vec![
            Entry {
                identifier: Some("one".into()),
                app_id: Some("org.editor".into()),
                done: true,
            },
            Entry::default(),
        ];
        let result = collect(entries.into_iter());
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].app_id, "org.editor");
        let wire = serde_json::to_value(&result).unwrap();
        assert!(wire[0].get("focused").is_none());
        assert!(wire[0].get("title").is_none());
        assert!(bounded("secret\ncaption".into()).is_none());
        assert!(bounded("x".repeat(513)).is_none());
    }
}

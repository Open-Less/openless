//! StatusNotifierItem and DBusMenu method handling and serialization.
use super::*;
use crate::tr_l10n;
use std::collections::HashMap;

pub(super) type IconPixmaps = Vec<(i32, i32, Vec<u8>)>;

pub(super) fn tray_icon_pixmaps() -> Result<IconPixmaps, TrayError> {
    let source = image::load_from_memory(include_bytes!(
        "../../../../../shared/assets/desktop/icon.png"
    ))
    .map_err(|error| TrayError::Worker(format!("tray icon decoding failed: {error}")))?
    .into_rgba8();
    Ok([16, 22, 24, 32, 48, 64, 96, 128]
        .into_iter()
        .map(|size| {
            let resized =
                image::imageops::resize(&source, size, size, image::imageops::FilterType::Lanczos3);
            let mut argb = Vec::with_capacity((size * size * 4) as usize);
            for pixel in resized.pixels() {
                let [r, g, b, a] = pixel.0;
                argb.extend_from_slice(&[a, r, g, b]);
            }
            (size as i32, size as i32, argb)
        })
        .collect())
}

type Properties = HashMap<String, dbus::arg::Variant<Box<dyn dbus::arg::RefArg>>>;

type Children = Vec<dbus::arg::Variant<Box<dyn dbus::arg::RefArg>>>;

fn property<T: dbus::arg::RefArg + 'static>(
    value: T,
) -> dbus::arg::Variant<Box<dyn dbus::arg::RefArg>> {
    dbus::arg::Variant(Box::new(value))
}

fn menu_properties(label: &str) -> Properties {
    HashMap::from([
        ("label".into(), property(label.to_string())),
        ("enabled".into(), property(true)),
        ("visible".into(), property(true)),
    ])
}

struct MenuNode {
    id: i32,
    properties: Properties,
    children: Vec<MenuNode>,
}

impl MenuNode {
    fn contains(&self, id: i32) -> bool {
        self.id == id || self.children.iter().any(|node| node.contains(id))
    }

    fn select(self, id: i32) -> Option<Self> {
        if self.id == id {
            Some(self)
        } else {
            self.children.into_iter().find_map(|node| node.select(id))
        }
    }

    fn layout(mut self, depth: i32, names: &[String]) -> (i32, Properties, Children) {
        filter_menu_properties(&mut self.properties, names);
        let children = if depth == 0 {
            Vec::new()
        } else {
            let next_depth = if depth < 0 { -1 } else { depth - 1 };
            self.children
                .into_iter()
                .map(|node| property(node.layout(next_depth, names)))
                .collect()
        };
        (self.id, self.properties, children)
    }

    fn group_properties(
        mut self,
        ids: &[i32],
        names: &[String],
        entries: &mut Vec<(i32, Properties)>,
    ) {
        if ids.is_empty() || ids.contains(&self.id) {
            filter_menu_properties(&mut self.properties, names);
            entries.push((self.id, self.properties));
        }
        for child in self.children {
            child.group_properties(ids, names, entries);
        }
    }
}

fn filter_menu_properties(properties: &mut Properties, names: &[String]) {
    if !names.is_empty() {
        properties.retain(|name, _| names.contains(name));
    }
}

fn menu_default_property(name: &str) -> Option<dbus::arg::Variant<Box<dyn dbus::arg::RefArg>>> {
    match name {
        "type" | "disposition" => Some(property("normal".to_owned())),
        "label" | "icon-name" | "toggle-type" | "children-display" => Some(property(String::new())),
        "enabled" | "visible" => Some(property(true)),
        "toggle-state" => Some(property(0i32)),
        "icon-data" => Some(property(Vec::<u8>::new())),
        "shortcut" => Some(property(Vec::<Vec<String>>::new())),
        _ => None,
    }
}

fn menu_item(id: i32, properties: Properties, children: Vec<MenuNode>) -> MenuNode {
    MenuNode {
        id,
        properties,
        children,
    }
}

fn menu_tree(state: &TrayMenuState) -> MenuNode {
    let lang = state.lang.unwrap_or(Lang::ZhCn);
    let mut microphone_children = Vec::new();
    let default_selected = state.microphones.iter().all(|device| !device.selected);
    let mut default_props = menu_properties(tr_l10n(lang, "settings.system_default"));
    default_props.insert("toggle-type".into(), property("checkmark".to_string()));
    default_props.insert("toggle-state".into(), property(i32::from(default_selected)));
    microphone_children.push(menu_item(FIRST_MICROPHONE_ID, default_props, Vec::new()));
    for (index, device) in state.microphones.iter().take(MAX_MICROPHONES).enumerate() {
        let mut props = menu_properties(&device.name);
        props.insert("toggle-type".into(), property("checkmark".to_string()));
        props.insert("toggle-state".into(), property(i32::from(device.selected)));
        if device.is_default {
            props.insert("x-openless-default".into(), property(true));
        }
        microphone_children.push(menu_item(
            FIRST_MICROPHONE_ID + index as i32 + 1,
            props,
            Vec::new(),
        ));
    }
    let mut styles_children = Vec::new();
    for (index, style) in state.styles.iter().enumerate() {
        let mut props = menu_properties(&style.name);
        props.insert("toggle-type".into(), property("checkmark".to_string()));
        props.insert("toggle-state".into(), property(i32::from(style.active)));
        styles_children.push(menu_item(FIRST_STYLE_ID + index as i32, props, Vec::new()));
    }
    let mut styles_props = menu_properties(tr_l10n(lang, "tray.style"));
    styles_props.insert("children-display".into(), property("submenu".to_string()));
    let mut microphone_props = menu_properties(tr_l10n(lang, "settings.microphone"));
    microphone_props.insert("children-display".into(), property("submenu".to_string()));
    let separator = HashMap::from([("type".into(), property("separator".to_string()))]);
    menu_item(
        0,
        HashMap::new(),
        vec![
            menu_item(
                SHOW_ID,
                menu_properties(tr_l10n(lang, "tray.show")),
                Vec::new(),
            ),
            menu_item(
                PREVIOUS_STYLE_ID,
                menu_properties(tr_l10n(lang, "tray.previous_style")),
                Vec::new(),
            ),
            menu_item(STYLES_ID, styles_props, styles_children),
            menu_item(MICROPHONES_ID, microphone_props, microphone_children),
            menu_item(SEPARATOR_ID, separator, Vec::new()),
            menu_item(
                QUIT_ID,
                menu_properties(tr_l10n(lang, "tray.quit")),
                Vec::new(),
            ),
        ],
    )
}

fn menu_error(message: &dbus::Message, name: &str, text: &std::ffi::CStr) -> dbus::Message {
    message.error(
        &dbus::strings::ErrorName::new(name).expect("valid static D-Bus error name"),
        text,
    )
}

pub(super) fn handle_method_call(
    message: &dbus::Message,
    menu: &Arc<Mutex<TrayMenuState>>,
    commands: &mpsc::Sender<TrayCommand>,
    icon: &IconPixmaps,
    command_waker: &std::thread::Thread,
) -> Option<dbus::Message> {
    let reply = dispatch_method_call(message, menu, commands, icon, command_waker);
    if message.get_no_reply() {
        None
    } else {
        reply
    }
}

fn dispatch_method_call(
    message: &dbus::Message,
    menu: &Arc<Mutex<TrayMenuState>>,
    commands: &mpsc::Sender<TrayCommand>,
    icon: &IconPixmaps,
    command_waker: &std::thread::Thread,
) -> Option<dbus::Message> {
    use dbus::arg::Variant;

    let Some(path) = message.path().map(|value| value.to_string()) else {
        return dbus::channel::default_reply(message);
    };
    let explicit_interface = message.interface().map(|value| value.to_string());
    let Some(member) = message.member().map(|value| value.to_string()) else {
        return dbus::channel::default_reply(message);
    };
    let interface = match (path.as_str(), explicit_interface.as_deref()) {
        (ITEM_PATH, None) => ITEM_INTERFACE,
        (MENU_PATH, None) => MENU_INTERFACE,
        (_, Some(value)) => value,
        (_, None) => return dbus::channel::default_reply(message),
    };

    if interface == DBUS_INTROSPECTABLE && member == "Introspect" {
        return Some(match path.as_str() {
            "/" => message.method_return().append1(ROOT_INTROSPECTION_XML),
            ITEM_PATH => message.method_return().append1(ITEM_INTROSPECTION_XML),
            MENU_PATH => message.method_return().append1(MENU_INTROSPECTION_XML),
            _ => menu_error(
                message,
                "org.freedesktop.DBus.Error.UnknownObject",
                c"Unknown tray object path",
            ),
        });
    }
    if path == ITEM_PATH && interface == ITEM_INTERFACE {
        match member.as_str() {
            "Activate" => {
                if commands.send(TrayCommand::ShowMain).is_ok() {
                    command_waker.unpark();
                }
                return Some(message.method_return());
            }
            "SecondaryActivate" | "ContextMenu" => {
                return Some(message.method_return());
            }
            _ => return dbus::channel::default_reply(message),
        }
    }
    if path == MENU_PATH && interface == MENU_INTERFACE {
        match member.as_str() {
            "GetLayout" => {
                let Ok((parent, depth, names)) = message.read3::<i32, i32, Vec<String>>() else {
                    return Some(menu_error(
                        message,
                        "org.freedesktop.DBus.Error.InvalidArgs",
                        c"Expected parent ID, recursion depth and property names",
                    ));
                };
                if depth < -1 {
                    return Some(menu_error(
                        message,
                        "org.freedesktop.DBus.Error.InvalidArgs",
                        c"Recursion depth must be -1 or nonnegative",
                    ));
                }
                let state = menu.lock().unwrap_or_else(|poison| poison.into_inner());
                let Some(node) = menu_tree(&state).select(parent) else {
                    return Some(menu_error(
                        message,
                        "com.canonical.dbusmenu.Error.InvalidMenuItem",
                        c"Unknown menu item",
                    ));
                };
                return Some(
                    message
                        .method_return()
                        .append2(state.revision, node.layout(depth, &names)),
                );
            }
            "GetGroupProperties" => {
                let Ok((ids, names)) = message.read2::<Vec<i32>, Vec<String>>() else {
                    return Some(menu_error(
                        message,
                        "org.freedesktop.DBus.Error.InvalidArgs",
                        c"Expected item IDs and property names",
                    ));
                };
                let state = menu.lock().unwrap_or_else(|poison| poison.into_inner());
                let mut entries = Vec::new();
                menu_tree(&state).group_properties(&ids, &names, &mut entries);
                return Some(message.method_return().append1(entries));
            }
            "GetProperty" => {
                let Ok((id, name)) = message.read2::<i32, String>() else {
                    return Some(menu_error(
                        message,
                        "org.freedesktop.DBus.Error.InvalidArgs",
                        c"Expected item ID and property name",
                    ));
                };
                let state = menu.lock().unwrap_or_else(|poison| poison.into_inner());
                let Some(mut node) = menu_tree(&state).select(id) else {
                    return Some(menu_error(
                        message,
                        "com.canonical.dbusmenu.Error.InvalidMenuItem",
                        c"Unknown menu item",
                    ));
                };
                return Some(
                    match node
                        .properties
                        .remove(&name)
                        .or_else(|| menu_default_property(&name))
                    {
                        Some(value) => message.method_return().append1(value),
                        None => menu_error(
                            message,
                            "com.canonical.dbusmenu.Error.UnknownProperty",
                            c"Unknown menu property",
                        ),
                    },
                );
            }
            "Event" => {
                let Ok((id, event, _data, _timestamp)) =
                    message.read4::<i32, String, Variant<Box<dyn dbus::arg::RefArg>>, u32>()
                else {
                    return Some(menu_error(
                        message,
                        "org.freedesktop.DBus.Error.InvalidArgs",
                        c"Expected item ID, event type, data and timestamp",
                    ));
                };
                if event == "clicked" {
                    if let Some(command) = menu
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .command_for_id(id)
                    {
                        if commands.send(command).is_ok() {
                            command_waker.unpark();
                        }
                    }
                }
                return Some(message.method_return());
            }
            "EventGroup" => {
                type MenuEvent = (i32, String, Variant<Box<dyn dbus::arg::RefArg>>, u32);
                let Ok(events) = message.read1::<Vec<MenuEvent>>() else {
                    return Some(menu_error(
                        message,
                        "org.freedesktop.DBus.Error.InvalidArgs",
                        c"Expected menu events",
                    ));
                };
                let state = menu.lock().unwrap_or_else(|poison| poison.into_inner());
                let tree = menu_tree(&state);
                let mut errors = Vec::new();
                for (id, event, _, _) in events {
                    if !tree.contains(id) {
                        errors.push(id);
                        continue;
                    }
                    if event == "clicked" {
                        if let Some(command) = state.command_for_id(id) {
                            if commands.send(command).is_ok() {
                                command_waker.unpark();
                            }
                        }
                    }
                }
                return Some(message.method_return().append1(errors));
            }
            "AboutToShow" => {
                let Ok(id) = message.read1::<i32>() else {
                    return Some(menu_error(
                        message,
                        "org.freedesktop.DBus.Error.InvalidArgs",
                        c"Expected item ID",
                    ));
                };
                let state = menu.lock().unwrap_or_else(|poison| poison.into_inner());
                return Some(if menu_tree(&state).contains(id) {
                    message.method_return().append1(false)
                } else {
                    menu_error(
                        message,
                        "com.canonical.dbusmenu.Error.InvalidMenuItem",
                        c"Unknown menu item",
                    )
                });
            }
            "AboutToShowGroup" => {
                let Ok(ids) = message.read1::<Vec<i32>>() else {
                    return Some(menu_error(
                        message,
                        "org.freedesktop.DBus.Error.InvalidArgs",
                        c"Expected item IDs",
                    ));
                };
                let state = menu.lock().unwrap_or_else(|poison| poison.into_inner());
                let tree = menu_tree(&state);
                let errors: Vec<i32> = ids.into_iter().filter(|id| !tree.contains(*id)).collect();
                return Some(message.method_return().append2(Vec::<i32>::new(), errors));
            }
            _ => return dbus::channel::default_reply(message),
        }
    }
    if interface == DBUS_PROPERTIES && member == "Get" {
        let Ok((requested_interface, name)) = message.read2::<String, String>() else {
            return Some(menu_error(
                message,
                "org.freedesktop.DBus.Error.InvalidArgs",
                c"Expected interface name and property name",
            ));
        };
        return Some(match path.as_str() {
            ITEM_PATH if requested_interface == ITEM_INTERFACE => {
                match item_property(&requested_interface, &name, icon) {
                    Some(value) => message.method_return().append1(value),
                    None => menu_error(
                        message,
                        "org.freedesktop.DBus.Error.UnknownProperty",
                        c"Unknown StatusNotifierItem property",
                    ),
                }
            }
            MENU_PATH if requested_interface == MENU_INTERFACE => {
                match menu_property(&requested_interface, &name) {
                    Some(value) => message.method_return().append1(value),
                    None => menu_error(
                        message,
                        "org.freedesktop.DBus.Error.UnknownProperty",
                        c"Unknown dbusmenu property",
                    ),
                }
            }
            ITEM_PATH | MENU_PATH => menu_error(
                message,
                "org.freedesktop.DBus.Error.UnknownInterface",
                c"Unknown interface for tray object",
            ),
            _ => menu_error(
                message,
                "org.freedesktop.DBus.Error.UnknownObject",
                c"Unknown tray object path",
            ),
        });
    }
    if interface == DBUS_PROPERTIES && member == "GetAll" {
        let Ok(requested_interface) = message.read1::<String>() else {
            return Some(menu_error(
                message,
                "org.freedesktop.DBus.Error.InvalidArgs",
                c"Expected interface name",
            ));
        };
        return Some(match path.as_str() {
            ITEM_PATH
                if requested_interface.is_empty() || requested_interface == ITEM_INTERFACE =>
            {
                message.method_return().append1(item_properties(icon))
            }
            MENU_PATH
                if requested_interface.is_empty() || requested_interface == MENU_INTERFACE =>
            {
                message.method_return().append1(menu_properties_all())
            }
            ITEM_PATH | MENU_PATH => menu_error(
                message,
                "org.freedesktop.DBus.Error.UnknownInterface",
                c"Unknown interface for tray object",
            ),
            _ => menu_error(
                message,
                "org.freedesktop.DBus.Error.UnknownObject",
                c"Unknown tray object path",
            ),
        });
    }
    dbus::channel::default_reply(message)
}

fn item_property(
    interface: &str,
    name: &str,
    icon: &IconPixmaps,
) -> Option<dbus::arg::Variant<Box<dyn dbus::arg::RefArg>>> {
    if interface != ITEM_INTERFACE {
        return None;
    }
    match name {
        "Category" => Some(property("ApplicationStatus".to_string())),
        "Id" => Some(property("openless".to_string())),
        "Title" => Some(property("OpenLess".to_string())),
        "Status" => Some(property("Active".to_string())),
        "IconName" | "OverlayIconName" | "AttentionIconName" | "AttentionMovieName"
        | "IconThemePath" => Some(property(String::new())),
        "IconPixmap" => Some(property(icon.clone())),
        "OverlayIconPixmap" | "AttentionIconPixmap" => Some(property(IconPixmaps::new())),
        "WindowId" => Some(property(0u32)),
        "ToolTip" => Some(property((
            String::new(),
            IconPixmaps::new(),
            "OpenLess".to_owned(),
            String::new(),
        ))),
        "Menu" => Some(property(
            dbus::Path::new(MENU_PATH).expect("static D-Bus path"),
        )),
        "ItemIsMenu" => Some(property(false)),
        _ => None,
    }
}

fn item_properties(icon: &IconPixmaps) -> Properties {
    [
        "Category",
        "Id",
        "Title",
        "Status",
        "IconName",
        "IconPixmap",
        "IconThemePath",
        "WindowId",
        "OverlayIconName",
        "OverlayIconPixmap",
        "AttentionIconName",
        "AttentionIconPixmap",
        "AttentionMovieName",
        "ToolTip",
        "Menu",
        "ItemIsMenu",
    ]
    .into_iter()
    .filter_map(|name| item_property(ITEM_INTERFACE, name, icon).map(|value| (name.into(), value)))
    .collect()
}

fn menu_property(
    interface: &str,
    name: &str,
) -> Option<dbus::arg::Variant<Box<dyn dbus::arg::RefArg>>> {
    if interface != MENU_INTERFACE {
        return None;
    }
    match name {
        "Version" => Some(property(3u32)),
        "TextDirection" => Some(property("ltr".to_string())),
        "Status" => Some(property("normal".to_string())),
        "IconThemePath" => Some(property(Vec::<String>::new())),
        _ => None,
    }
}

fn menu_properties_all() -> Properties {
    ["Version", "TextDirection", "Status", "IconThemePath"]
        .into_iter()
        .filter_map(|name| menu_property(MENU_INTERFACE, name).map(|value| (name.into(), value)))
        .collect()
}

const ROOT_INTROSPECTION_XML: &str = r#"<node>
 <node name="StatusNotifierItem"/>
 <node name="MenuBar"/>
</node>"#;

const ITEM_INTROSPECTION_XML: &str = r#"<node>
 <interface name="org.freedesktop.DBus.Peer">
  <method name="Ping"/>
  <method name="GetMachineId"><arg type="s" direction="out"/></method>
 </interface>
 <interface name="org.freedesktop.DBus.Introspectable">
  <method name="Introspect"><arg type="s" direction="out"/></method>
 </interface>
 <interface name="org.freedesktop.DBus.Properties">
  <method name="Get"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="out"/></method>
  <method name="GetAll"><arg type="s" direction="in"/><arg type="a{sv}" direction="out"/></method>
 </interface>
 <interface name="org.kde.StatusNotifierItem">
  <property name="Category" type="s" access="read"/>
  <property name="Id" type="s" access="read"/>
  <property name="Title" type="s" access="read"/>
  <property name="Status" type="s" access="read"/>
  <property name="WindowId" type="u" access="read"/>
  <property name="IconName" type="s" access="read"/>
  <property name="IconPixmap" type="a(iiay)" access="read"/>
  <property name="IconThemePath" type="s" access="read"/>
  <property name="OverlayIconName" type="s" access="read"/>
  <property name="OverlayIconPixmap" type="a(iiay)" access="read"/>
  <property name="AttentionIconName" type="s" access="read"/>
  <property name="AttentionIconPixmap" type="a(iiay)" access="read"/>
  <property name="AttentionMovieName" type="s" access="read"/>
  <property name="ToolTip" type="(sa(iiay)ss)" access="read"/>
  <property name="ItemIsMenu" type="b" access="read"/>
  <property name="Menu" type="o" access="read"/>
  <signal name="NewTitle"/>
  <signal name="NewIcon"/>
  <signal name="NewOverlayIcon"/>
  <signal name="NewAttentionIcon"/>
  <signal name="NewToolTip"/>
  <signal name="NewStatus"><arg type="s"/></signal>
  <method name="Activate"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
  <method name="SecondaryActivate"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
  <method name="ContextMenu"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
 </interface>
</node>"#;

const MENU_INTROSPECTION_XML: &str = r#"<node>
 <interface name="org.freedesktop.DBus.Peer">
  <method name="Ping"/>
  <method name="GetMachineId"><arg type="s" direction="out"/></method>
 </interface>
 <interface name="org.freedesktop.DBus.Introspectable">
  <method name="Introspect"><arg type="s" direction="out"/></method>
 </interface>
 <interface name="org.freedesktop.DBus.Properties">
  <method name="Get"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="out"/></method>
  <method name="GetAll"><arg type="s" direction="in"/><arg type="a{sv}" direction="out"/></method>
 </interface>
 <interface name="com.canonical.dbusmenu">
  <property name="Version" type="u" access="read"/>
  <property name="TextDirection" type="s" access="read"/>
  <property name="Status" type="s" access="read"/>
  <property name="IconThemePath" type="as" access="read"/>
  <method name="GetLayout"><arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="as" direction="in"/><arg type="u" direction="out"/><arg type="(ia{sv}av)" direction="out"/></method>
  <method name="GetGroupProperties"><arg type="ai" direction="in"/><arg type="as" direction="in"/><arg type="a(ia{sv})" direction="out"/></method>
  <method name="GetProperty"><arg type="i" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="out"/></method>
  <method name="EventGroup"><arg type="a(isvu)" direction="in"/><arg type="ai" direction="out"/></method>
  <method name="AboutToShowGroup"><arg type="ai" direction="in"/><arg type="ai" direction="out"/><arg type="ai" direction="out"/></method>
  <signal name="LayoutUpdated"><arg type="u"/><arg type="i"/></signal>
  <signal name="ItemsPropertiesUpdated"><arg type="a(ia{sv})"/><arg type="a(ias)"/></signal>
  <method name="Event"><arg type="i" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="in"/><arg type="u" direction="in"/></method>
  <method name="AboutToShow"><arg type="i" direction="in"/><arg type="b" direction="out"/></method>
 </interface>
</node>"#;

//! Main-thread ownership of AppKit's accessibility elements for a custom-drawn window.
#![cfg(target_os = "macos")]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ffi::{CString, c_char, c_void};
use std::ptr::{self, NonNull};

#[repr(C)]
struct Entry {
    id: u64,
    role: u32,
    label: *const c_char,
    value: *const c_char,
    frame: [f32; 4],
    enabled: bool,
    focused: bool,
    checked: bool,
    expanded: bool,
}
unsafe extern "C" {
    fn ol_application_menu();
    fn ol_titlebar_drag(view: *mut c_void);
    fn ol_window_visible(view: *mut c_void, visible: bool) -> bool;
    fn ol_ax_create(
        view: *mut c_void,
        owner: *const c_void,
        send: extern "C" fn(*const c_void, u64, i32),
    ) -> *mut c_void;
    fn ol_ax_present(tree: *mut c_void, nodes: *const Entry, count: usize);
    fn ol_ax_release(tree: *mut c_void);
}

/// Change the ordering of a live AppKit window without closing its content view.
pub fn set_window_visible(window: &impl HasWindowHandle, visible: bool) -> bool {
    let Ok(handle) = window.window_handle() else {
        return false;
    };
    let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
        return false;
    };
    // The view belongs to the borrowed handle for the duration of this call.
    unsafe { ol_window_visible(raw.ns_view.as_ptr(), visible) }
}

/// Install standard responder-chain actions on the application thread.
pub fn install_application_menu() {
    // AppKit enforces main-thread ownership in the bridge.
    unsafe { ol_application_menu() };
}

/// Forward the original mouse-down event on the window's custom drag surface.
pub fn drag_titlebar(window: &impl HasWindowHandle) {
    if let Ok(handle) = window.window_handle()
        && let RawWindowHandle::AppKit(raw) = handle.as_raw()
    {
        // The borrowed AppKit view is live through the synchronous call.
        unsafe { ol_titlebar_drag(raw.ns_view.as_ptr()) };
    }
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Group,
    Button,
    Toggle,
    TextField,
    Secure,
    Dropdown,
    Text,
    Status,
    Progress,
    Image,
    Slider,
    Disclosure,
}
pub struct Node {
    pub id: u64,
    pub role: Role,
    pub label: String,
    pub value: Option<String>,
    pub frame: [f32; 4],
    pub enabled: bool,
    pub focused: bool,
    pub checked: bool,
    pub expanded: bool,
}
pub enum Action {
    Press,
    Increment,
    Decrement,
}
type Handler = Box<dyn Fn(u64, Action)>;
pub struct Tree {
    native: NonNull<c_void>,
    _handler: Box<Handler>,
}
extern "C" fn dispatch(owner: *const c_void, id: u64, action: i32) {
    if owner.is_null() {
        return;
    }
    // The weak NSAccessibilityElement owner is invalidated before the Rust
    // handler is dropped. Both creation and callbacks are main-thread only.
    let handler = unsafe { &*owner.cast::<Handler>() };
    handler(
        id,
        match action {
            1 => Action::Increment,
            -1 => Action::Decrement,
            _ => Action::Press,
        },
    )
}
impl Tree {
    pub fn attach(
        window: &impl HasWindowHandle,
        handler: impl Fn(u64, Action) + 'static,
    ) -> Option<Self> {
        let RawWindowHandle::AppKit(window) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        let handler: Box<Handler> = Box::new(Box::new(handler));
        // AppKit stores a weak reference to the supplied view. The retained
        // tree token is owned by this instance until Drop.
        let native = NonNull::new(unsafe {
            ol_ax_create(
                window.ns_view.as_ptr(),
                std::ptr::from_ref(&*handler).cast(),
                dispatch,
            )
        })?;
        Some(Self {
            native,
            _handler: handler,
        })
    }
    pub fn present(&self, nodes: &[Node]) {
        let mut strings = Vec::with_capacity(nodes.len() * 2);
        let mut intern = |text: &str| {
            let text = CString::new(text.replace('\0', "�")).expect("NUL removed");
            let ptr = text.as_ptr();
            strings.push(text);
            ptr
        };
        let entries = nodes
            .iter()
            .map(|node| Entry {
                id: node.id,
                role: node.role as u32,
                label: intern(&node.label),
                value: if node.role == Role::Secure {
                    ptr::null()
                } else {
                    node.value.as_deref().map_or(ptr::null(), &mut intern)
                },
                frame: node.frame,
                enabled: node.enabled,
                focused: node.focused,
                checked: node.checked,
                expanded: node.expanded,
            })
            .collect::<Vec<_>>();
        // Strings are copied into AppKit objects synchronously.
        unsafe {
            ol_ax_present(self.native.as_ptr(), entries.as_ptr(), entries.len());
        }
    }
}
impl Drop for Tree {
    fn drop(&mut self) {
        unsafe { ol_ax_release(self.native.as_ptr()) }
    }
}

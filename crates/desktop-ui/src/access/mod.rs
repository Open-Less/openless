mod menu;
pub(crate) use menu::{
    Choice, Menu, MenuTrigger, dismiss_menu, focus_after_dismissing_menu, menu_key,
};
mod platform;
mod toggle;
pub use toggle::Toggle;

use accesskit::{
    Action, ActionData, ActionHandler, ActionRequest, ActivationHandler, Node, NodeId, Rect, Role,
    TreeId, TreeInfo, TreeUpdate,
};
use gpui::{
    AnyWindowHandle, App, Bounds, ClickEvent, Div, Element, ElementId, Focusable, Global,
    KeyboardClickEvent, Pixels, SharedString, Stateful, Window, canvas, prelude::*,
};
use gpui_component::input::InputState;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

const ROOT: NodeId = NodeId(0);
thread_local! {
    static ACTIVE: Cell<usize> = const { Cell::new(0) };
}
fn active() -> bool {
    ACTIVE.get() > 0
}

pub(crate) fn is_active() -> bool {
    active()
}

#[derive(Clone)]
struct Handlers(async_channel::Sender<Signal>);

enum Signal {
    Activate,
    Action(ActionRequest),
    #[cfg(target_os = "linux")]
    Deactivate,
}
impl ActivationHandler for Handlers {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        let _ = self.0.try_send(Signal::Activate);
        None
    }
}
impl ActionHandler for Handlers {
    fn do_action(&mut self, request: ActionRequest) {
        if request.target_tree == TreeId::ROOT {
            let _ = self.0.try_send(Signal::Action(request));
        }
    }
}
#[cfg(target_os = "linux")]
impl accesskit::DeactivationHandler for Handlers {
    fn deactivate_accessibility(&mut self) {
        let _ = self.0.try_send(Signal::Deactivate);
    }
}

type Callback = Rc<dyn Fn(ActionRequest, &mut Window, &mut App)>;

struct Item {
    id: Option<ElementId>,
    stable_id: bool,
    bounds: Bounds<Pixels>,
    node: Node,
    callback: Option<Callback>,
    focused: bool,
}

#[derive(Default)]
struct Snapshot {
    items: Vec<Item>,
    nodes: HashMap<NodeId, Node>,
    actions: HashMap<NodeId, Callback>,
    requests: VecDeque<ActionRequest>,
    focus: Option<NodeId>,
}

struct Bridge {
    enabled: Cell<bool>,
    surface: RefCell<platform::Surface>,
    snapshot: RefCell<Snapshot>,
    _closed: gpui::Subscription,
}
impl Bridge {
    fn set_enabled(&self, enabled: bool) {
        if self.enabled.replace(enabled) != enabled {
            ACTIVE.set(if enabled {
                ACTIVE.get() + 1
            } else {
                ACTIVE.get() - 1
            });
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.set_enabled(false);
    }
}

#[derive(Default)]
struct Bridges(HashMap<AnyWindowHandle, Bridge>);
impl Global for Bridges {}

pub fn attach(w: &mut Window, cx: &mut App) {
    let window = w.window_handle();
    if cx
        .try_global::<Bridges>()
        .is_some_and(|bridges| bridges.0.contains_key(&window))
    {
        return;
    }
    let (sender, inbox) = async_channel::bounded(64);
    let Some(surface) = platform::Surface::new(w, sender) else {
        return;
    };
    let closed = cx.on_window_closed(move |cx| {
        if !cx.windows().contains(&window) {
            cx.global_mut::<Bridges>().0.remove(&window);
        }
    });
    cx.default_global::<Bridges>().0.insert(
        window,
        Bridge {
            enabled: Cell::new(false),
            surface: RefCell::new(surface),
            snapshot: RefCell::default(),
            _closed: closed,
        },
    );
    cx.spawn(async move |cx| {
        while let Ok(signal) = inbox.recv().await {
            if window
                .update(cx, |_, w, cx| {
                    let Some(bridge) = cx
                        .try_global::<Bridges>()
                        .and_then(|bridges| bridges.0.get(&window))
                    else {
                        return;
                    };
                    let mut snapshot = bridge.snapshot.borrow_mut();
                    match signal {
                        Signal::Activate => {
                            bridge.set_enabled(true);
                            *snapshot = Snapshot::default();
                        }
                        #[cfg(target_os = "linux")]
                        Signal::Deactivate => {
                            bridge.set_enabled(false);
                            *snapshot = Snapshot::default();
                        }
                        Signal::Action(request) => {
                            if !snapshot.actions.contains_key(&request.target_node)
                                || snapshot.requests.len() >= 32
                            {
                                return;
                            }
                            snapshot.requests.push_back(request);
                        }
                    }
                    w.refresh();
                })
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
}

pub fn activation(w: &Window, cx: &App) {
    if let Some(bridge) = bridge(w, cx) {
        bridge.surface.borrow_mut().focus(w);
    }
}

fn focus_window(w: &Window, cx: &mut App) {
    if !w.is_window_active() {
        w.activate_window();
        cx.activate(true);
    }
}

fn bridge<'a>(w: &Window, cx: &'a App) -> Option<&'a Bridge> {
    cx.try_global::<Bridges>()?
        .0
        .get(&w.window_handle())
        .filter(|b| b.enabled.get())
}

fn rect(bounds: Bounds<Pixels>, scale: f32) -> Rect {
    let px = |n: Pixels| f64::from(f32::from(n) * scale);
    Rect::new(
        px(bounds.left()),
        px(bounds.top()),
        px(bounds.right()),
        px(bounds.bottom()),
    )
}

fn hash(key: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    hasher.finish()
}

impl Snapshot {
    fn finish(&mut self, w: &Window, scope: u64) -> Option<TreeUpdate> {
        let mut parent = Node::new(Role::Window);
        parent.set_label("OpenLess");
        parent.set_bounds(rect(
            Bounds::new(gpui::Point::default(), w.viewport_size()),
            w.scale_factor(),
        ));
        let mut current = HashMap::with_capacity(self.items.len() + 1);
        let mut focus = ROOT;
        self.actions.clear();
        for mut item in self.items.drain(..) {
            let node = &mut item.node;
            let mut id = if item.stable_id {
                NodeId(hash((scope, item.id.as_ref(), node.role())))
            } else {
                NodeId(hash((scope, item.id.as_ref(), node.role(), node.label())))
            };
            while id == ROOT || current.contains_key(&id) {
                id.0 = id.0.wrapping_add(1)
            }
            if let Some(callback) = item.callback {
                self.actions.insert(id, callback);
            }
            if item.focused {
                focus = id
            }
            node.set_bounds(rect(item.bounds, w.scale_factor()));
            parent.push_child(id);
            current.insert(id, item.node);
        }
        current.insert(ROOT, parent);
        let initial = self.nodes.is_empty();
        let changes: Vec<_> = current
            .iter()
            .filter(|(id, node)| self.nodes.get(id) != Some(*node))
            .map(|(&id, node)| (id, node.clone()))
            .collect();
        if changes.is_empty() && self.focus == Some(focus) {
            return None;
        }
        self.focus = Some(focus);
        self.nodes = current;
        Some(TreeUpdate {
            nodes: changes,
            tree: initial.then(|| TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus,
        })
    }
}

pub fn root(view: Div, scope: impl Hash) -> Div {
    if !active() {
        return view;
    }
    let scope = hash(scope);
    view.on_children_prepainted(move |_, w, cx| {
        w.defer(cx, move |w, cx| {
            let Some(bridge) = bridge(w, cx) else { return };
            let mut state = bridge.snapshot.borrow_mut();
            let update = state.finish(w, scope);
            let action = state.requests.pop_front().and_then(|req| {
                let target = req.target_node;
                if !state.nodes.get(&target)?.supports_action(req.action) {
                    return None;
                }
                Some((req, state.actions.get(&target)?.clone()))
            });
            if !state.requests.is_empty() {
                w.refresh()
            }
            drop(state);
            let mut surface = bridge.surface.borrow_mut();
            surface.focus(w);
            if let Some(update) = update {
                surface.submit(update)
            }
            drop(surface);
            if let Some((request, action)) = action {
                focus_window(w, cx);
                action(request, w, cx);
            }
        })
    })
}

fn marker(
    f: impl FnOnce(Bounds<Pixels>, &mut Snapshot, &Window, &App) + 'static,
) -> impl IntoElement {
    canvas(
        move |bounds, w, cx| {
            let Some(bridge) = bridge(w, cx) else { return };
            let visible = bounds.intersect(&w.content_mask().bounds);
            if visible.size.width > gpui::px(0.) && visible.size.height > gpui::px(0.) {
                f(
                    w.visual_bounds(visible),
                    &mut bridge.snapshot.borrow_mut(),
                    w,
                    cx,
                );
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

pub fn modal(view: Stateful<Div>) -> Stateful<Div> {
    view.when(active(), |d| d.child(marker(|_, s, _, _| s.items.clear())))
}

pub fn text(view: Div, label: &SharedString, heading: bool) -> Div {
    text_with_description(view, label, heading, None)
}

pub(crate) fn text_with_description(
    view: Div,
    label: &SharedString,
    heading: bool,
    description: Option<&SharedString>,
) -> Div {
    if !active() || label.trim().is_empty() {
        return view;
    }
    let label = label.clone();
    let description = description.cloned();
    view.on_children_prepainted(move |bounds, w, cx| {
        let (Some(bridge), Some(bounds)) = (bridge(w, cx), bounds.first()) else {
            return;
        };
        let bounds = bounds.intersect(&w.content_mask().bounds);
        if bounds.size.width <= gpui::px(0.) || bounds.size.height <= gpui::px(0.) {
            return;
        }
        let mut node = Node::new(if heading { Role::Heading } else { Role::Label });
        node.set_read_only();
        if let Some(detail) = &description {
            node.set_description(detail.as_ref());
        }
        if heading {
            node.set_label(label.as_ref())
        } else {
            node.set_value(label.as_ref())
        }
        bridge.snapshot.borrow_mut().items.push(Item {
            id: None,
            stable_id: false,
            bounds,
            node,
            callback: None,
            focused: false,
        });
    })
}

pub fn status_text(view: Div, label: &SharedString, alert: bool) -> Div {
    if !active() || label.trim().is_empty() {
        return view;
    }
    let label = label.clone();
    view.on_children_prepainted(move |bounds, w, cx| {
        let (Some(bridge), Some(bounds)) = (bridge(w, cx), bounds.first()) else {
            return;
        };
        let bounds = bounds.intersect(&w.content_mask().bounds);
        if bounds.size.width <= gpui::px(0.) || bounds.size.height <= gpui::px(0.) {
            return;
        }
        let mut node = Node::new(if alert { Role::Alert } else { Role::Status });
        node.set_live(accesskit::Live::Polite);
        node.set_label(label.as_ref());
        bridge.snapshot.borrow_mut().items.push(Item {
            id: None,
            stable_id: false,
            bounds,
            node,
            callback: None,
            focused: false,
        });
    })
}

pub fn live_region(id: &'static str, text: SharedString, alert: bool) -> Div {
    let mut el = gpui::div()
        .id(id)
        .absolute()
        .top_0()
        .left_0()
        .size(gpui::px(1.))
        .overflow_hidden();
    if !active() {
        return gpui::div().child(el);
    }
    let elem_id = Some(ElementId::from(id));
    el = el.child(canvas(
        move |bounds, w, cx| {
            let Some(bridge) = bridge(w, cx) else { return };
            let mut node = Node::new(if alert { Role::Alert } else { Role::Status });
            node.set_live(accesskit::Live::Polite);
            node.set_read_only();
            if !text.trim().is_empty() {
                node.set_value(text.as_ref());
            }
            bridge.snapshot.borrow_mut().items.push(Item {
                id: elem_id.clone(),
                stable_id: true,
                bounds: w.visual_bounds(bounds),
                node,
                callback: None,
                focused: false,
            });
        },
        |_, _, _, _| {},
    ));
    gpui::div().child(el)
}

pub trait Accessible {
    fn named(self, name: impl Into<SharedString>) -> Self;
    fn described(self, description: impl Into<SharedString>) -> Self;
    fn checkbox(self, name: impl Into<SharedString>, checked: bool) -> Self;
    fn tab(self, name: impl Into<SharedString>, selected: bool) -> Self;
    fn disclosure(self, name: impl Into<SharedString>, expanded: bool) -> Self;
    fn on_press(self, listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self;
}

fn describe(view: Stateful<Div>, mut node: Node, label: SharedString) -> Stateful<Div> {
    let id = Element::id(&view);
    view.child(marker(move |bounds, state, _, _| {
        node.set_label(label.as_ref());
        node.set_disabled();
        if let Some(index) = state
            .items
            .iter()
            .rposition(|item| item.id == id && item.bounds == bounds && item.node.is_disabled())
        {
            let prev = state.items.remove(index).node;
            if let Some(desc) = prev.description()
                && desc != label.as_ref()
            {
                node.set_description(desc);
            }
        }
        state.items.push(Item {
            id,
            stable_id: false,
            bounds,
            node,
            callback: None,
            focused: false,
        });
    }))
}

impl Accessible for Stateful<Div> {
    fn named(self, name: impl Into<SharedString>) -> Self {
        if !active() {
            return self;
        }
        describe(self, Node::new(Role::Button), name.into())
    }
    fn described(self, description: impl Into<SharedString>) -> Self {
        if !active() {
            return self;
        }
        let desc = description.into();
        if desc.trim().is_empty() {
            return self;
        }
        let id = Element::id(&self);
        self.child(marker(move |bounds, state, _, _| {
            if let Some(item) = state
                .items
                .iter_mut()
                .rev()
                .find(|item| item.id == id && item.bounds == bounds)
            {
                if item.node.label() != Some(desc.as_ref()) {
                    item.node.set_description(desc.as_ref());
                }
            } else {
                let mut node = Node::new(Role::Button);
                node.set_description(desc.as_ref());
                node.set_disabled();
                state.items.push(Item {
                    id,
                    stable_id: false,
                    bounds,
                    node,
                    callback: None,
                    focused: false,
                });
            }
        }))
    }
    fn checkbox(self, name: impl Into<SharedString>, checked: bool) -> Self {
        if !active() {
            return self;
        }
        let mut node = Node::new(Role::CheckBox);
        node.set_toggled(if checked {
            accesskit::Toggled::True
        } else {
            accesskit::Toggled::False
        });
        describe(self, node, name.into())
    }
    fn tab(self, name: impl Into<SharedString>, selected: bool) -> Self {
        if !active() {
            return self;
        }
        let mut node = Node::new(Role::Tab);
        node.set_selected(selected);
        describe(self, node, name.into())
    }
    fn disclosure(self, name: impl Into<SharedString>, expanded: bool) -> Self {
        if !active() {
            return self;
        }
        let mut node = Node::new(Role::Button);
        node.set_expanded(expanded);
        describe(self, node, name.into())
    }
    fn on_press(self, listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        if !active() {
            return self.on_click(listener);
        }
        let listener = Rc::new(listener);
        let press = listener.clone();
        let id = Element::id(&self);
        self.on_click(move |ev, w, cx| listener(ev, w, cx))
            .child(marker(move |bounds, state, _, _| {
                let mut text = Vec::new();
                while state
                    .items
                    .last()
                    .is_some_and(|item| item.id.is_none() && bounds.contains(&item.bounds.center()))
                {
                    let item = state.items.pop().unwrap();
                    if let Some(name) = item.node.label().or_else(|| item.node.value()) {
                        text.push(name.to_owned())
                    }
                }
                let mut node = if let Some(index) = state.items.iter().rposition(|item| {
                    item.id == id && item.bounds == bounds && item.node.is_disabled()
                }) {
                    let mut existing = state.items.remove(index).node;
                    if existing.label().is_none() && !text.is_empty() {
                        text.reverse();
                        existing.set_label(text.join(" "));
                    }
                    existing
                } else {
                    if text.is_empty() {
                        return;
                    }
                    text.reverse();
                    let mut node = Node::new(Role::Button);
                    node.set_label(text.join(" "));
                    node
                };
                node.clear_disabled();
                node.add_action(Action::Click);
                if let Some(expanded) = node.is_expanded() {
                    node.add_action(if expanded {
                        Action::Collapse
                    } else {
                        Action::Expand
                    });
                }
                let callback: Callback = Rc::new(move |_, w, cx| {
                    press(
                        &ClickEvent::Keyboard(KeyboardClickEvent {
                            bounds,
                            ..Default::default()
                        }),
                        w,
                        cx,
                    )
                });
                state.items.push(Item {
                    // Keep queued disclosure actions valid when the unread count or label changes.
                    stable_id: id.is_some() && node.is_expanded().is_some(),
                    id,
                    bounds,
                    node,
                    callback: Some(callback),
                    focused: false,
                });
            }))
    }
}

pub fn input(
    view: Div,
    state: &gpui::Entity<InputState>,
    name: impl Into<SharedString>,
    secret: bool,
    disabled: bool,
) -> Div {
    if !active() {
        return view;
    }
    let name = name.into();
    let input = state.clone();
    view.child(marker(move |bounds, s, w, cx| {
        let mut node = Node::new(if secret {
            Role::PasswordInput
        } else {
            Role::TextInput
        });
        node.set_label(name.as_ref());
        let id = Some(ElementId::View(input.entity_id()));
        let focused = input.read(cx).focus_handle(cx).is_focused(w);
        if !secret {
            node.set_value(input.read(cx).value().as_ref());
        }
        let callback = if disabled {
            node.set_disabled();
            None
        } else {
            node.add_action(Action::Focus);
            if !secret {
                node.add_action(Action::SetValue);
            }
            let callback: Callback = Rc::new(move |req, w, cx| {
                input.update(cx, |field, cx| {
                    field.focus(w, cx);
                    if !secret
                        && req.action == Action::SetValue
                        && let Some(ActionData::Value(text)) = req.data
                    {
                        field.set_value(String::from(text), w, cx);
                    }
                });
            });
            Some(callback)
        };
        s.items.push(Item {
            id,
            stable_id: false,
            bounds,
            node,
            callback,
            focused,
        });
    }))
}

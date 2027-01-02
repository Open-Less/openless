//! Associate native controls with measured GPUI geometry without adding layout wrappers.
extern crate futures;
extern crate openless_ax_macos as ax;
use super::*;
use crate::{Role, std::panic::Location};
use futures::{StreamExt, channel::mpsc};
use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    Pixels,
};

pub(super) use ax::{install_application_menu, set_window_visible};

pub(super) fn drag_titlebar(window: &Window) {
    ax::drag_titlebar(window)
}

type Frames = Rc<RefCell<HashMap<Id, [f32; 4]>>>;
pub(super) struct Accessibility {
    bounds: Frames,
    target: Option<Rc<ax::Tree>>,
}
impl Accessibility {
    pub(super) fn attach(window: &mut Window, cx: &mut Context<Surface>) -> Self {
        let (send, mut events) = mpsc::unbounded();
        let tree = ax::Tree::attach(window, move |id, action| {
            let _ = send.unbounded_send((id, action));
        });
        cx.spawn_in(window, async move |view, cx| {
            while let Some((id, action)) = events.next().await {
                if view
                    .update_in(cx, |this, window, cx| match action {
                        ax::Action::Press => this.send(Input::Press(id), window, cx),
                        direction => {
                            if !this.ui.accessibility().iter().any(|item| {
                                item.id == id && item.role == Role::Slider && !item.disabled
                            }) {
                                return;
                            }
                            this.send(Input::Press(id), window, cx);
                            let key = if matches!(direction, ax::Action::Increment) {
                                Key::Right
                            } else {
                                Key::Left
                            };
                            this.send(Input::Key(key), window, cx)
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            bounds: Default::default(),
            target: tree.map(Rc::new),
        }
    }
    pub(super) fn measure(&self, id: Id, child: AnyElement) -> AnyElement {
        Measured {
            child,
            bounds: self.bounds.clone(),
            item: Some(id),
            publication: None,
        }
        .into_any_element()
    }
    pub(super) fn present(&self, child: AnyElement, ui: &Interface) -> AnyElement {
        let Some(tree) = &self.target else {
            return child;
        };
        self.bounds.borrow_mut().clear();
        let nodes = ui
            .accessibility()
            .into_iter()
            .filter(|node| !node.name.is_empty())
            .map(|node| {
                let role = match node.role {
                    Role::Group | Role::Dialog => ax::Role::Group,
                    Role::Button | Role::Playback => ax::Role::Button,
                    Role::Switch | Role::Checkbox => ax::Role::Toggle,
                    Role::Image => ax::Role::Image,
                    Role::CalendarDay | Role::Text => ax::Role::Text,
                    Role::TextField if node.secure => ax::Role::Secure,
                    Role::TextField => ax::Role::TextField,
                    Role::ComboBox => ax::Role::Dropdown,
                    Role::Disclosure => ax::Role::Disclosure,
                    Role::Status => ax::Role::Status,
                    Role::Progress => ax::Role::Progress,
                    Role::Slider => ax::Role::Slider,
                };
                ax::Node {
                    id: node.id,
                    role,
                    label: node.name.to_owned(),
                    value: node.value,
                    enabled: !node.disabled,
                    focused: node.focused,
                    checked: node.checked.unwrap_or(false),
                    expanded: node.expanded.unwrap_or(false),
                    frame: [0.; 4],
                }
            })
            .collect();
        Measured {
            child,
            bounds: self.bounds.clone(),
            item: None,
            publication: Some((tree.clone(), nodes)),
        }
        .into_any_element()
    }
}

struct Measured {
    child: AnyElement,
    bounds: Frames,
    item: Option<Id>,
    publication: Option<(Rc<ax::Tree>, Vec<ax::Node>)>,
}
impl IntoElement for Measured {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for Measured {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(id) = self.item {
            self.bounds.borrow_mut().insert(
                id,
                [
                    bounds.origin.x.into(),
                    bounds.origin.y.into(),
                    bounds.size.width.into(),
                    bounds.size.height.into(),
                ],
            );
        }
        self.child.prepaint(window, cx);
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
        if let Some((tree, mut nodes)) = self.publication.take() {
            let bounds = self.bounds.borrow();
            for node in &mut nodes {
                if let Some(frame) = bounds.get(&node.id) {
                    node.frame = *frame;
                }
            }
            tree.present(&nodes);
        }
    }
}

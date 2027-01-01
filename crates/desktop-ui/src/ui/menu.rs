use crate::{
    access::{Choice, Menu, MenuTrigger},
    shell::Workspace,
    widgets::{HoverExt, dp, icon},
};
use gpui::{prelude::*, *};
use std::rc::Rc;

pub(crate) struct Dropdown {
    id: ElementId,
    label: SharedString,
    name: SharedString,
    icon: Option<&'static str>,
    surface: Option<Hsla>,
    search: Option<SharedString>,
    choices: Vec<Choice>,
}

impl Dropdown {
    pub(crate) fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        entries: Vec<(SharedString, bool)>,
    ) -> Self {
        Self::from_options(
            id,
            label,
            entries
                .into_iter()
                .map(|(title, selected)| (title, selected, None)),
            None,
        )
    }

    pub(crate) fn from_options(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        entries: impl IntoIterator<Item = (SharedString, bool, Option<String>)>,
        search: Option<SharedString>,
    ) -> Self {
        let label = label.into();
        Self {
            id: id.into(),
            name: label.clone(),
            label,
            icon: None,
            surface: None,
            search,
            choices: entries
                .into_iter()
                .map(|(title, checked, search_text)| Choice {
                    title,
                    checked: Some(checked),
                    search_text,
                    divider: false,
                    disabled: false,
                    danger: false,
                    icon: None,
                })
                .collect(),
        }
    }

    pub(crate) fn named(mut self, name: impl Into<SharedString>) -> Self {
        self.name = name.into();
        self
    }

    pub(crate) fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    pub(crate) fn fill(mut self, surface: Hsla) -> Self {
        self.surface = Some(surface);
        self
    }
}

impl Workspace {
    pub(crate) fn dropdown(
        &self,
        picker: Dropdown,
        view: WeakEntity<Self>,
        choose: impl Fn(&mut Self, usize, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        self.menu(
            picker.id,
            picker.name,
            MenuTrigger::Select {
                label: picker.label,
                leading_icon: picker.icon,
                fill: picker.surface.is_some(),
                bg: picker.surface,
            },
            picker.search,
            picker.choices,
            move |i, w, cx| {
                let _ = view.update(cx, |s, cx| choose(s, i, w, cx));
            },
        )
    }

    fn menu(
        &self,
        id: ElementId,
        name: SharedString,
        trigger: MenuTrigger,
        search: Option<SharedString>,
        choices: Vec<Choice>,
        select: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        Menu {
            id,
            name,
            trigger,
            choices,
            palette: self.p,
            anchor: Menu::DEFAULT_ANCHOR,
            search_placeholder: search.unwrap_or_else(|| self.t("vocab.searchPlaceholder")),
            empty_label: self.t("emptyStates.noOptionsAvailable"),
            empty_query_label: self.t("emptyStates.noResults.optionsQuery"),
            select: Rc::new(select),
        }
        .into_any_element()
    }
}

pub(crate) struct MenuEntry<A> {
    action: A,
    title: SharedString,
    glyph: &'static str,
    disabled: bool,
    divider: bool,
    danger: bool,
}
impl<A> MenuEntry<A> {
    pub fn new(action: A, glyph: &'static str, title: SharedString) -> Self {
        Self {
            action,
            glyph,
            title,
            disabled: false,
            divider: false,
            danger: false,
        }
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn divider(mut self, divider: bool) -> Self {
        self.divider = divider;
        self
    }
    pub fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }
}

impl Workspace {
    pub(crate) fn action_menu<A: Copy + 'static>(
        &self,
        id: &'static str,
        hint: SharedString,
        entries: Vec<MenuEntry<A>>,
        cx: &Context<Self>,
        select: impl Fn(&mut Self, A, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let p = self.p;
        let tip_hint = hint.clone();
        self.custom_action_menu(
            id.into(),
            hint,
            entries,
            cx,
            move |open| {
                p.control(id)
                    .size(dp(34.))
                    .rounded_full()
                    .when(open, |d| d.bg(p.hover))
                    .child(icon("more", 16., p.secondary))
                    .hover_label(tip_hint)
            },
            select,
        )
    }
    pub(crate) fn custom_action_menu<A: Copy + 'static>(
        &self,
        id: ElementId,
        hint: SharedString,
        entries: Vec<MenuEntry<A>>,
        cx: &Context<Self>,
        trigger: impl FnOnce(bool) -> Stateful<Div> + 'static,
        select: impl Fn(&mut Self, A, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let view = cx.weak_entity();
        let (actions, choices): (Vec<_>, Vec<_>) = entries
            .into_iter()
            .map(|entry| {
                (
                    entry.action,
                    Choice {
                        title: entry.title,
                        search_text: None,
                        icon: Some(entry.glyph),
                        disabled: entry.disabled,
                        divider: entry.divider,
                        danger: entry.danger,
                        checked: None,
                    },
                )
            })
            .unzip();
        self.menu(
            id,
            hint,
            MenuTrigger::Custom(Box::new(trigger)),
            None,
            choices,
            move |i, w, cx| {
                if let Some(&action) = actions.get(i) {
                    let _ = view.update(cx, |s, cx| select(s, action, w, cx));
                }
            },
        )
    }
}

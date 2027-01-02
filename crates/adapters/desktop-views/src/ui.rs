//! Scene composition and intent routing. Labels never serve as identity.
use crate::{Desktop, Environment, MenuItem, Overlay, Surface};
pub(crate) use openless_desktop_ui_kit::{
    Align, Axis, Button, Control, Dialog, DialogStyle, Id, Intent, Justify, Kind, Layout, Palette,
    Scene, TextStyle, Theme, Tone, Weight,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

type Handler = Rc<dyn Fn(&mut Desktop, Intent)>;
pub(crate) type Targets = HashMap<(Surface, Id), Handler>;

pub(crate) fn identity(key: impl Hash) -> Id {
    let mut h = DefaultHasher::new();
    key.hash(&mut h);
    h.finish() | 1 << 63
}

pub(crate) struct Ui<'a> {
    pub env: &'a Environment,
    pub theme: Theme,
    pub p: Palette,
    pub surface: Surface,
    seq: Cell<Id>,
    pub matches: RefCell<Vec<Id>>,
    scope: Cell<Option<Id>>,
    pub targets: RefCell<Targets>,
}
impl<'a> Ui<'a> {
    pub fn new(env: &'a Environment, theme: Theme, surface: Surface) -> Self {
        Self {
            env,
            theme,
            p: theme.palette(),
            surface,
            seq: Cell::new(0),
            matches: RefCell::default(),
            scope: Cell::new(None),
            targets: RefCell::default(),
        }
    }
    pub fn t(&self, key: &str) -> String {
        match key {
            "history.searchPlaceholder" | "quickNote.searchPlaceholder" => {
                let shortcut = if self.env.platform == crate::Platform::MacOS {
                    "⌘K"
                } else {
                    "Ctrl+K"
                };
                self.fmt(key, &[("shortcut", shortcut.to_owned())])
            }
            "translation.howto.step3" | "translation.target.disabled" => {
                self.fmt(key, &[("shortcut", self.t("shortcut.shift"))])
            }
            _ => self.env.resources.message(key, &[]),
        }
    }
    pub fn fmt(&self, key: &str, args: &[(&str, String)]) -> String {
        self.env.resources.message(key, args)
    }
    pub fn count(&self, key: &str, n: impl ToString) -> String {
        let param = match key {
            "common.durationMillis"
            | "common.durationSeconds"
            | "settings.recording.silenceAutoStopSecondsValue" => "value",
            "marketplace.oauth.expiresIn" => {
                return self.fmt(key, &[("time", self.count("common.durationSeconds", n))]);
            }
            "vaultSync.deviceNumber" => "n",
            "ledger.reads"
            | "ledger.writes"
            | "ledger.calls"
            | "ledger.input"
            | "ledger.output"
            | "ledger.duration"
            | "ledger.asr"
            | "ledger.tts"
            | "localAsr.downloading" => return [self.t(key), n.to_string()].join(" "),
            _ => "count",
        };
        self.fmt(key, &[(param, n.to_string())])
    }
    pub fn scene(&self, root: Control) -> Scene {
        let mut scene = Scene::new(vec![root]);
        scene.accessibility_labels = openless_desktop_ui_kit::AccessibilityLabels {
            enabled: self.t("settings.channels.enabled"),
            disabled: self.t("settings.channels.disabled"),
            playing: self.t("playback.playing"),
            paused: self.t("playback.paused"),
        };
        scene.theme = self.theme;
        scene.reduce_motion = self.env.reduce_motion;
        scene
    }
    pub fn overlay(&self, root: Control, size: [f32; 2], focusable: bool) -> Overlay {
        Overlay {
            scene: self.scene(root),
            size,
            input_regions: vec![[0., 0., size[0], size[1]]],
            focusable,
        }
    }
    pub fn trap(&self, id: Id) {
        self.scope.set(Some(id));
        self.targets.borrow_mut().clear();
    }
    fn bind(&self, id: Id, handler: impl Fn(&mut Desktop, Intent) + 'static) {
        let old = self
            .targets
            .borrow_mut()
            .insert((self.surface, id), Rc::new(handler));
        debug_assert!(
            old.is_none(),
            "duplicate interaction in {:?}: {id}",
            self.surface
        );
    }
    pub fn dismiss(&self, id: Id, action: impl Fn(&mut Desktop) + 'static) {
        self.bind(id, move |d, event| {
            if matches!(event, Intent::Dismiss(_)) {
                action(d)
            }
        })
    }
    pub fn live(
        &self,
        key: impl Hash,
        label: impl Into<String>,
        kind: Kind,
        on: impl Fn(&mut Desktop, Intent) + 'static,
    ) -> Control {
        // A lesson moves between the page and its expanded dialog without remounting the decoder.
        let id = if let Some(scope) = self.scope.get()
            && !matches!(kind, Kind::Tutorial { .. })
        {
            identity((scope, key))
        } else {
            identity(key)
        };
        self.bind(id, on);
        Control::new(id, label, kind)
    }
    pub fn tap(
        &self,
        key: impl Hash,
        label: impl Into<String>,
        kind: Kind,
        on: impl Fn(&mut Desktop) + 'static,
    ) -> Control {
        self.live(key, label, kind, move |d, event| {
            if matches!(event, Intent::Activate(_)) {
                on(d)
            }
        })
    }
    /// Only the displayed browser instructions are shared. Callers own flow and cancellation.
    pub fn verification_code(
        &self,
        flow: impl Hash + Copy,
        uri: &str,
        code: &str,
        expires: openless_facade::WallTimestamp,
        color: u32,
    ) -> (Vec<Control>, Control) {
        let flow = (flow, expires.0);
        if self.env.now >= expires {
            return (
                vec![self.hint("desktop.oauthExpired")],
                self.passive(
                    self.t("marketplace.oauth.openBrowserBtn"),
                    Kind::Button(Button::Primary),
                )
                .active_if(false),
            );
        }
        let remaining = expires
            .0
            .saturating_sub(self.env.now.0)
            .max(0)
            .saturating_add(999)
            / 1000;
        let code = code.to_owned();
        let uri = uri.to_owned();
        let controls = vec![
            self.text(
                self.fmt("marketplace.oauth.browserHint", &[("uri", uri.clone())]),
                13.,
                Weight::Regular,
                color,
            ),
            self.row(vec![
                self.document(&code).grow(),
                self.icon(
                    ("copy-device-code", flow),
                    "common.copy",
                    "copy",
                    move |d| {
                        if d.env.now < expires {
                            d.effects.push(crate::Effect::Copy(code.clone()))
                        }
                    },
                ),
            ]),
            self.text(
                self.count("marketplace.oauth.expiresIn", remaining),
                13.,
                Weight::Regular,
                self.p.muted,
            ),
        ];
        let open = self.tap(
            ("open-device-code", flow),
            self.t("marketplace.oauth.openBrowserBtn"),
            Kind::Button(Button::Primary),
            move |d| {
                if d.env.now < expires {
                    d.effects.push(crate::Effect::OpenUrl(uri.clone()))
                }
            },
        );
        (controls, open)
    }
    pub fn menu(
        &self,
        key: impl Hash,
        label: String,
        checked: bool,
        on: impl Fn(&mut Desktop) + 'static,
    ) -> MenuItem {
        let id = if let Some(scope) = self.scope.get() {
            identity((scope, key))
        } else {
            identity(key)
        };
        self.bind(id, move |d, event| {
            if matches!(event, Intent::Activate(_)) {
                on(d)
            }
        });
        MenuItem {
            id,
            label,
            checked,
            enabled: true,
            children: vec![],
        }
    }
    pub fn button(
        &self,
        key: &'static str,
        variant: Button,
        on: impl Fn(&mut Desktop) + 'static,
    ) -> Control {
        self.tap(key, self.t(key), Kind::Button(variant), on)
    }
    pub fn icon(
        &self,
        key: impl Hash,
        label: &str,
        icon: &str,
        on: impl Fn(&mut Desktop) + 'static,
    ) -> Control {
        self.tap(key, self.t(label), icon_kind(icon, false, true), on)
            .size(28., 28.)
    }
    pub fn toggle(
        &self,
        key: &'static str,
        checked: bool,
        on: impl Fn(&mut Desktop, bool) + 'static,
    ) -> Control {
        self.tap(key, self.t(key), Kind::Toggle(checked), move |d| {
            on(d, !checked)
        })
    }
    pub fn choice<T: Clone + 'static>(
        &self,
        key: impl Hash,
        label: &str,
        choices: Vec<(T, String)>,
        index: Option<usize>,
        on: impl Fn(&mut Desktop, T) + 'static,
    ) -> Control {
        let (values, choices): (Vec<_>, Vec<_>) = choices.into_iter().unzip();
        self.live(
            key,
            self.t(label),
            Kind::Dropdown {
                choices,
                selected: index,
            },
            move |d, event| {
                if let Intent::Select(_, index) = event
                    && let Some(value) = values.get(index)
                {
                    on(d, value.clone())
                }
            },
        )
    }
    pub fn picker<T: Clone + PartialEq + 'static>(
        &self,
        label: &'static str,
        choices: Vec<(T, String)>,
        value: &T,
        on: impl Fn(&mut Desktop, T) + 'static,
    ) -> Control {
        let index = choices.iter().position(|(v, _)| v == value);
        self.choice(label, label, choices, index, on)
    }
    pub fn field(
        &self,
        key: &'static str,
        value: &str,
        on: impl Fn(&mut Desktop, String) + 'static,
    ) -> Control {
        self.editor(key, key, value, Field::Single, on)
    }
    pub fn editor(
        &self,
        key: impl Hash,
        label: &str,
        value: &str,
        mode: Field,
        on: impl Fn(&mut Desktop, String) + 'static,
    ) -> Control {
        let kind = self.input_kind(label, value, mode);
        self.live(key, self.t(label), kind, move |d, event| {
            if let Intent::Edit(_, text) = event {
                on(d, text)
            }
        })
        .style(|layout| {
            layout.hide_label = label.ends_with("Placeholder")
                || matches!(
                    label,
                    "translation.searchLanguages"
                        | "appStyles.searchApps"
                        | "uiRefinement.shortcutsSearch"
                )
        })
    }
    pub fn input_kind(&self, key: &str, value: &str, mode: Field) -> Kind {
        let placeholder = self.t(key);
        let value = value.to_owned();
        match mode {
            Field::Single => Kind::TextInput { value, placeholder },
            Field::Multi(rows) => Kind::Multiline {
                value,
                placeholder,
                rows,
            },
            Field::Secret => Kind::Password { value, placeholder },
        }
    }
    pub fn passive(&self, label: impl Into<String>, kind: Kind) -> Control {
        let id = self.seq.get() + 1;
        self.seq.set(id);
        Control::new(id, label, kind)
    }
    pub fn text(&self, value: impl Into<String>, size: f32, weight: Weight, color: u32) -> Control {
        self.passive(
            value,
            Kind::Text(TextStyle {
                size,
                weight,
                color: Some(color),
                ..Default::default()
            }),
        )
    }
    pub fn label(&self, key: &str) -> Control {
        self.text(self.t(key), 14., Weight::Regular, self.p.text)
    }
    pub fn hint(&self, key: &str) -> Control {
        self.text(self.t(key), 13., Weight::Regular, self.p.muted)
    }
    pub fn title(&self, key: &str) -> Control {
        self.text(self.t(key), 26., Weight::Semibold, self.p.ink)
            .line(33.)
    }
    pub fn heading(&self, key: &str) -> Control {
        self.text(self.t(key), 15., Weight::Semibold, self.p.ink)
    }
    pub fn document(&self, text: impl Into<String>) -> Control {
        self.passive(
            text,
            Kind::Text(TextStyle {
                selectable: true,
                size: 15.,
                color: Some(self.p.ink),
                ..Default::default()
            }),
        )
    }
    pub fn row(&self, children: Vec<Control>) -> Control {
        self.passive("", Kind::Group(Axis::Row, children))
            .layout(Layout {
                align: Align::Center,
                gap: 8.,
                ..Default::default()
            })
    }
    pub fn col(&self, children: Vec<Control>) -> Control {
        self.passive("", Kind::Group(Axis::Column, children))
            .gap(12.)
    }
    pub fn card(&self, children: Vec<Control>) -> Control {
        self.col(children)
            .fill(self.p.card)
            .pad(16., 16.)
            .round(28.)
    }
    pub fn history_stamp(&self, t: openless_facade::WallTimestamp) -> String {
        let today = self
            .env
            .days
            .last()
            .is_some_and(|d| t >= d.start_inclusive && t < d.end_exclusive);
        self.env.resources.timestamp(
            t,
            if today {
                crate::DateFormat::Time
            } else {
                crate::DateFormat::DateTime
            },
        )
    }
    pub fn glyph(&self, icon: &str, size: f32, color: u32) -> Control {
        self.passive("", Kind::Image(icon.into()))
            .size(size, size)
            .style(|l| l.tint = Some(color))
    }
    pub fn app_icon(&self, name: &str, size: f32) -> Control {
        if let Some(bytes) = self.env.resources.application_icon(name) {
            self.passive("", Kind::Png(bytes)).size(size, size)
        } else {
            let letter = name
                .chars()
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_default();
            self.col(vec![self.text(
                letter,
                size * 0.44,
                Weight::Semibold,
                self.p.secondary,
            )])
            .align(Align::Center)
            .justify(Justify::Center)
            .size(size, size)
            .round(size * 0.26)
            .fill(self.p.surface)
        }
    }
    pub fn number(&self, value: impl Into<String>, size: f32, weight: Weight, ink: u32) -> Control {
        self.text(value, size, weight, ink)
            .typography(|t| t.tabular = true)
    }
    /// Animate a named reading across refreshes, never across unrelated numeric labels.
    pub fn reading(
        &self,
        key: &str,
        value: impl Into<String>,
        size: f32,
        weight: Weight,
        ink: u32,
    ) -> Control {
        let mut reading = self
            .number(value, size, weight, ink)
            .typography(|t| t.odometer = true);
        reading.id = identity(("reading", key));
        reading
    }
    pub fn divider(&self) -> Control {
        self.row(vec![]).fill(self.p.line).height(1.)
    }
    pub fn segments(&self, controls: Vec<Control>) -> Control {
        self.passive("", Kind::Segments(controls))
    }
    pub fn segment(
        &self,
        key: &'static str,
        active: bool,
        on: impl Fn(&mut Desktop) + 'static,
    ) -> Control {
        self.tap(
            key,
            self.t(key),
            Kind::Segment {
                active,
                compact: self.env.width < 1229.,
            },
            on,
        )
    }
    pub fn header(&self, title: &str, desc: &str, actions: Vec<Control>) -> Control {
        let text = self.col(vec![self.title(title), self.hint(desc)]).gap(4.);
        if self.env.width < 910. && !actions.is_empty() {
            self.col(vec![text, self.row(actions).wrap()]).gap(8.)
        } else {
            self.row(vec![text.grow(), self.row(actions).wrap()])
        }
    }
    pub fn illustrated(
        &self,
        art: openless_desktop_ui_kit::Illustration,
        text: Control,
    ) -> Control {
        let (width, height) = if matches!(art, openless_desktop_ui_kit::Illustration::NoResults) {
            (80., 60.)
        } else {
            (120., 90.)
        };
        self.col(vec![
            self.passive("", Kind::Illustration(art))
                .size(width, height),
            text.style(|l| l.max_width = Some(380.)),
        ])
        .align(Align::Center)
        .justify(Justify::Center)
        .gap(10.)
        .pad(12., 16.)
    }
    pub fn empty_action(&self, action: Control) -> Control {
        self.row(vec![action])
            .justify(Justify::Center)
            .wrap()
            .gap(8.)
    }
    pub fn no_results(&self, title: &str, desc: &str, query: &str) -> Control {
        let content = self.passive(
            self.fmt(title, &[("query", query.to_owned())]),
            Kind::Empty(self.t(desc)),
        );
        self.illustrated(openless_desktop_ui_kit::Illustration::NoResults, content)
    }
    pub fn empty(&self, title: &str, desc: &str) -> Control {
        use openless_desktop_ui_kit::Illustration;
        let content = self.passive(self.t(title), Kind::Empty(self.t(desc)));
        let art = match title {
            "emptyStates.firstUse.historyDetailTitle" => Illustration::HistoryDetail,
            "emptyStates.firstUse.vocabTitle" => Illustration::VocabGrid,
            "emptyStates.firstUse.localModelsTitle" => Illustration::LocalModels,
            "emptyStates.noAccess.marketplaceLikedSignInTitle"
            | "emptyStates.noAccess.myPacksTitle" => Illustration::LockedPacks,
            _ => return content,
        };
        self.illustrated(art, content)
    }
    pub fn loading(&self) -> Control {
        self.passive(self.t("common.loading"), Kind::Skeleton)
    }
    pub fn footer(&self, children: Vec<Control>) -> Control {
        self.row(children).justify(Justify::End).wrap()
    }
    pub fn language_choices(
        &self,
        none: &str,
    ) -> Vec<(Option<openless_facade::LanguageTag>, String)> {
        std::iter::once((None, self.t(none)))
            .chain(
                self.env
                    .languages
                    .iter()
                    .map(|(tag, label)| (Some(tag.clone()), label.clone())),
            )
            .collect()
    }
}

pub(crate) fn icon_kind(icon: &str, active: bool, icon_only: bool) -> Kind {
    Kind::IconButton {
        icon: icon.to_owned(),
        active,
        icon_only,
        variant: Button::Ghost,
    }
}
pub(crate) enum Field {
    Single,
    Multi(usize),
    Secret,
}

pub(crate) trait BoxStyle: Sized {
    fn style(self, f: impl FnOnce(&mut Layout)) -> Self;
    fn typography(self, f: impl FnOnce(&mut TextStyle)) -> Self;
    fn line(self, height: f32) -> Self {
        self.typography(|s| s.line_height = Some(height))
    }
    fn lines(self, n: usize) -> Self {
        self.typography(|s| {
            s.clamp_lines = Some(n);
            s.truncate = n == 1
        })
    }
    fn named(self, label: String) -> Self;
    fn active_if(self, enabled: bool) -> Self;
    fn scroll(self, key: impl Hash) -> Self;
    fn size(self, w: f32, h: f32) -> Self {
        self.width(w).height(h)
    }
    fn width(self, w: f32) -> Self {
        self.style(|l| l.width = Some(w))
    }
    fn height(self, h: f32) -> Self {
        self.style(|l| l.height = Some(h))
    }
    fn grow(self) -> Self {
        self.style(|l| l.grow = true)
    }
    fn wrap(self) -> Self {
        self.style(|l| l.wrap = true)
    }
    fn pad(self, v: f32, h: f32) -> Self {
        self.style(|l| l.padding = [v, h, v, h])
    }
    fn gap(self, gap: f32) -> Self {
        self.style(|l| l.gap = gap)
    }
    fn round(self, r: f32) -> Self {
        self.style(|l| l.radius = r)
    }
    fn fill(self, color: u32) -> Self {
        self.style(|l| l.background = Some(color))
    }
    fn align(self, align: Align) -> Self {
        self.style(|l| l.align = align)
    }
    fn justify(self, justify: Justify) -> Self {
        self.style(|l| l.justify = justify)
    }
}
impl BoxStyle for Control {
    fn typography(mut self, f: impl FnOnce(&mut TextStyle)) -> Self {
        if let Kind::Text(style) = &mut self.kind {
            f(style)
        }
        self
    }
    fn named(mut self, label: String) -> Self {
        self.label = label;
        self
    }
    fn style(mut self, f: impl FnOnce(&mut Layout)) -> Self {
        f(&mut self.layout);
        self
    }
    fn active_if(self, enabled: bool) -> Self {
        if enabled { self } else { self.disabled() }
    }
    fn scroll(mut self, key: impl Hash) -> Self {
        self.id = identity(("scroll", key));
        self.layout.scroll = true;
        self.grow()
    }
}

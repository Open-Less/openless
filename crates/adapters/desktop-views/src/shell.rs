use crate::{Desktop, Effect, Platform, ui::*};
use openless_facade::{lifecycle::*, *};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Hash)]
pub(super) enum Page {
    #[default]
    Overview,
    History,
    Vocabulary,
    Styles,
    Marketplace,
    Routing,
    Corrections,
    Translation,
    Notes,
    Settings,
    Usage,
}
impl Page {
    fn caption(self) -> &'static str {
        match self {
            Self::Overview => "nav.overview",
            Self::History => "nav.history",
            Self::Vocabulary => "nav.vocab",
            Self::Styles => "nav.polishMode",
            Self::Marketplace => "nav.marketplace",
            Self::Routing => "appStyles.title",
            Self::Corrections => "nav.corrections",
            Self::Translation => "nav.translation",
            Self::Notes => "nav.quickNote",
            Self::Settings => "shell.footer.settings",
            Self::Usage => "shell.footer.usage",
        }
    }
}
#[derive(Default)]
pub(super) struct Navigation {
    pub page: Page,
    previous: Page,
    pub(super) groups: [bool; 2],
}
const GROUPS: [(&str, &str, [Page; 3]); 2] = [
    (
        "nav.group.style",
        "style",
        [Page::Styles, Page::Marketplace, Page::Routing],
    ),
    (
        "nav.group.tools",
        "selectionAsk",
        [Page::Corrections, Page::Translation, Page::Notes],
    ),
];

impl Desktop {
    pub(super) fn search_field(&self) -> Option<&'static str> {
        match self.nav.page {
            Page::History => Some("history.searchPlaceholder"),
            Page::Notes => Some("quickNote.searchPlaceholder"),
            Page::Vocabulary => Some("vocab.searchPlaceholder"),
            Page::Marketplace => Some("marketplace.searchPlaceholder"),
            Page::Routing => Some("appStyles.searchPlaceholder"),
            Page::Settings => Some("modal.searchPlaceholder"),
            Page::Translation => Some("translation.searchLanguages"),
            _ => None,
        }
    }
    pub(super) fn go(&mut self, page: Page) {
        if self.nav.page != page && self.main_close_blocked() {
            self.guard_editor_exit(move |d| d.go(page));
            return;
        }
        if self.nav.page != page {
            self.end_market_sign_in();
            self.cancel_dialog();
            if page == Page::Settings {
                self.nav.previous = self.nav.page;
            }
            if self.nav.page == Page::Settings {
                self.leave_settings()
            }
            if matches!(self.nav.page, Page::History | Page::Notes) {
                self.leave_history()
            }
            self.nav.page = page;
            self.showcase.page = self.new_id();
            self.modal = None;
        }
        for (i, (_, _, pages)) in GROUPS.iter().enumerate() {
            if pages.contains(&page) {
                self.nav.groups[i] = true
            }
        }
        self.load_page()
    }
    pub(super) fn back_from_settings(&mut self) {
        self.go(self.nav.previous)
    }
    pub(super) fn load_page(&mut self) {
        match self.nav.page {
            Page::Overview => {
                self.read_metrics();
                self.read_records(None);
            }
            Page::Usage => self.read_metrics(),
            Page::History | Page::Notes => self.refresh_history(),
            Page::Marketplace => {
                self.read_market();
                self.browse(None);
            }
            Page::Settings => self.load_settings(),
            _ => {}
        }
    }
    pub(super) fn main_window(&self, u: &Ui) -> Scene {
        let root = match &self.lifecycle {
            LifecycleState::Starting | LifecycleState::Migrating => u.col(vec![u.loading()]),
            LifecycleState::MigrationFailed(error) => u.col(vec![
                u.empty(
                    crate::feedback::message(OperationError::Migration(*error)),
                    "emptyStates.failed.startupDesc",
                ),
                u.button("modal.about.exportErrorLogBtn", Button::Secondary, |d| {
                    d.effects.push(Effect::ExportDiagnostics)
                }),
            ]),
            LifecycleState::ShuttingDown => u.col(vec![u.label("desktop.quit")]),
            _ if self.guide.active() => self.guide_view(u),
            LifecycleState::AwaitingPermissions(list) if !self.guide.left() => {
                self.permission_gate(u, list)
            }
            LifecycleState::Running { .. } | LifecycleState::AwaitingPermissions(_) => {
                let settings = self.nav.page == Page::Settings;
                let sidebar = if settings {
                    self.settings_sidebar(u)
                } else {
                    self.sidebar(u)
                };
                let content = match self.nav.page {
                    Page::Overview => self.overview(u),
                    Page::History | Page::Notes => self.history_page(u),
                    Page::Vocabulary => self.vocabulary(u),
                    Page::Corrections => self.corrections(u),
                    Page::Styles => self.style_page(u),
                    Page::Marketplace => self.marketplace(u),
                    Page::Routing => self.routing(u),
                    Page::Translation => self.translation(u),
                    Page::Settings => self.settings_page(u),
                    Page::Usage => self.usage(u),
                };
                let mut body = vec![self.animate_page(content.grow())];
                body.extend(self.toast_control(u));
                let inset = if settings { 28. } else { 24. };
                let top = if self.env.platform == Platform::MacOS {
                    38.
                } else {
                    24.
                };
                let content = u
                    .col(body)
                    .grow()
                    .style(|l| l.padding = [top, inset, if settings { 0. } else { 24. }, inset]);
                u.row(vec![sidebar, content]).align(Align::Stretch).gap(0.)
            }
        };
        let mut scene = u.scene(self.with_tuning(u, root.grow().fill(u.p.background)));
        if let Some(p) = self.preferences() {
            scene.typography = p.settings.desktop.typography
        }
        scene
    }
    fn sidebar(&self, u: &Ui) -> Control {
        let nav = |page: Page, glyph: &str| {
            let key = page.caption();
            let active = self.nav.page == page;
            let ink = if active { u.p.ink } else { u.p.idle };
            let mut contents = Vec::new();
            if !glyph.is_empty() {
                contents.push(u.glyph(glyph, 16., ink))
            }
            contents.push(u.text(u.t(key), 15., Weight::Medium, ink).grow().lines(1));
            u.tap(
                key,
                u.t(key),
                Kind::ActionGroup(Axis::Row, contents),
                move |d| {
                    if GROUPS
                        .iter()
                        .enumerate()
                        .any(|(i, (_, _, pages))| pages.contains(&page) && !d.nav.groups[i])
                    {
                        return;
                    }
                    d.go(page)
                },
            )
            .height(32.)
            .round(8.)
            .align(Align::Center)
            .gap(8.)
            .style(|l| {
                l.padding = [0., 12., 0., if glyph.is_empty() { 36. } else { 12. }];
                l.background = active.then_some(u.p.active);
                l.hover = Some(u.p.hover);
                l.pressed = Some(u.p.active)
            })
        };
        let brand = u
            .tap(
                "brand",
                u.t("app.name"),
                Kind::ActionGroup(
                    Axis::Column,
                    vec![u.text(u.t("app.name"), 15., Weight::Bold, u.p.ink)],
                ),
                |d| d.go(Page::Overview),
            )
            .size(80., 28.)
            .justify(Justify::Center);
        let badge = u
            .text(u.t("shell.betaTag"), 10., Weight::Semibold, u.p.blue)
            .fill(u.p.subtle)
            .round(4.)
            .pad(1., 8.)
            .size(46., 18.);
        let header = u
            .row(vec![u.row(vec![brand, badge]).gap(6.).grow(), self.bell(u)])
            .style(|l| l.padding = [0., 4., 0., 12.]);
        let mut middle = vec![
            nav(Page::Overview, "overview"),
            nav(Page::History, "history"),
            nav(Page::Vocabulary, "vocab"),
        ];
        for (index, (name, icon, pages)) in GROUPS.into_iter().enumerate() {
            let open = self.nav.groups[index];
            let active = !open && pages.contains(&self.nav.page);
            let ink = if active { u.p.ink } else { u.p.idle };
            let arrow = if open { "chevDown" } else { "chevRight" };
            let heading = u
                .tap(
                    name,
                    u.t(name),
                    Kind::ActionGroup(
                        Axis::Row,
                        vec![
                            u.glyph(icon, 16., ink),
                            u.text(u.t(name), 15., Weight::Medium, ink).grow().lines(1),
                            u.glyph(arrow, 14., ink),
                        ],
                    ),
                    move |d| {
                        d.nav.groups[index] = !open;
                        let groups = d.nav.groups;
                        d.edit_preferences(move |p| p.desktop.typography.sidebar_groups = groups);
                    },
                )
                .height(32.)
                .round(8.)
                .align(Align::Center)
                .gap(8.)
                .pad(0., 12.)
                .style(|l| {
                    l.background = active.then_some(u.p.active);
                    l.hover = Some(u.p.hover);
                    l.pressed = Some(u.p.active);
                    l.expanded = Some(open);
                });
            let children = pages.into_iter().map(|p| nav(p, "")).collect();
            let fold = Control::new(
                identity(("sidebar-section", index)),
                "",
                Kind::Group(Axis::Column, children),
            )
            .gap(4.)
            .style(|l| {
                l.padding[0] = 4.;
                l.disclosure = Some(openless_desktop_ui_kit::Disclosure {
                    expanded: open,
                    extent: 108.,
                });
            });
            middle.push(u.col(vec![heading, fold]).gap(0.));
        }
        let shortcut = |page: Page, glyph: &str, width: f32| {
            let label = u.t(page.caption());
            let current = self.nav.page == page;
            let icon = u.glyph(glyph, 16., if current { u.p.ink } else { u.p.idle });
            let title = u
                .text(
                    &label,
                    13.5,
                    Weight::Medium,
                    if current { u.p.ink } else { u.p.idle },
                )
                .grow();
            let button = u
                .tap(
                    page.caption(),
                    label,
                    Kind::ActionGroup(Axis::Row, vec![icon, title]),
                    move |d| d.go(page),
                )
                .width(width)
                .height(32.)
                .round(8.)
                .gap(4.)
                .align(Align::Center)
                .pad(0., 6.);
            if current {
                button.fill(u.p.active)
            } else {
                button
            }
        };
        let footer = u
            .row(vec![
                shortcut(Page::Settings, "settings", 106.),
                shortcut(Page::Usage, "overview", 92.),
            ])
            .wrap()
            .gap(4.)
            .justify(Justify::Between);
        u.col(vec![
            header,
            u.col(middle).gap(4.).scroll("sidebar"),
            u.col(vec![u.divider(), footer]).gap(8.),
        ])
        .width(226.)
        .gap(12.)
        .fill(u.p.sidebar)
        .style(|l| {
            l.padding = [
                if self.env.platform == Platform::MacOS {
                    44.
                } else {
                    16.
                },
                12.,
                12.,
                12.,
            ]
        })
    }
}

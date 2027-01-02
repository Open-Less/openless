use crate::{Desktop, Effect, Export, Picker, ui::*};
use openless_facade::{knowledge::*, *};

mod editor;
mod preview;
mod routing;

#[derive(Default)]
pub(super) struct Styles {
    selection: bool,
    tags: String,
    generation: u64,
    revision: Option<Revision>,
    export_offer: Option<(u64, MonotonicTick)>,
    saving: bool,
    undo: Option<editor::Revert>,
    preview: preview::Runtime,
    creating: bool,
    route: routing::Routes,
    draft: Option<StylePack>,
    original: Option<StylePack>,
}
impl Desktop {
    pub(super) fn style_choices(&self) -> Vec<(Option<StyleId>, String)> {
        self.library
            .iter()
            .flat_map(|l| &l.styles)
            .map(|s| (Some(s.id), s.document.name.clone()))
            .collect()
    }
    pub(super) fn import_style(&mut self, bytes: Vec<u8>) {
        if let Some(library) = &self.library {
            self.submit(
                Command::Knowledge(KnowledgeCommand::ImportArchive {
                    expected_revision: library.revision,
                    bytes,
                }),
                |d, _, _| d.notice("common.saved"),
            )
        }
    }
    fn export_style(&mut self, id: StyleId) {
        self.submit(
            Command::Knowledge(KnowledgeCommand::ExportStyle(id)),
            |d, _, output| {
                if let OperationOutput::ExportedStyle(bytes) = output {
                    d.effects.push(Effect::Save(Export::Style, bytes))
                }
            },
        )
    }
    pub(super) fn select_style(
        &mut self,
        revision: Revision,
        id: Option<StyleId>,
        selection: bool,
    ) {
        let change = if selection {
            KnowledgeChange::SelectSelectionStyle(id)
        } else {
            KnowledgeChange::SelectStyle(id)
        };
        self.library_change(revision, vec![change]);
    }
    pub(super) fn style_page(&self, u: &Ui) -> Control {
        let Some(lib) = &self.library else {
            return u.loading();
        };
        let revision = lib.revision;
        let selection = self.styles.selection;
        let selected = if selection {
            lib.selection_style
        } else {
            lib.active_style
        };
        let modes = [
            ("style.pack.dictationTab", false),
            ("style.pack.selectionTab", true),
        ]
        .into_iter()
        .map(|(key, value)| u.segment(key, selection == value, move |d| d.styles.selection = value))
        .collect();
        let header = u.header(
            "style.pack.title",
            "style.pack.desc",
            vec![u.tap(
                "style-import",
                u.t("style.pack.importZip"),
                Kind::IconButton {
                    icon: "archive".into(),
                    active: false,
                    icon_only: false,
                    variant: Button::Primary,
                },
                |d| d.effects.push(Effect::Pick(Picker::StyleArchive)),
            )],
        );
        let (title, description) = if selection {
            (
                "style.pack.selectionListTitle",
                "style.pack.selectionListDesc",
            )
        } else {
            ("style.pack.listTitle", "style.pack.listDesc")
        };
        let intro = u.col(vec![u.heading(title), u.hint(description)]).gap(4.);
        let tabs = u.segments(modes);
        let subhead = if u.env.width < 970.
            || self
                .preferences()
                .is_some_and(|p| p.settings.desktop.stacked_row_layout)
        {
            u.col(vec![intro, tabs]).align(Align::Start)
        } else {
            u.row(vec![intro.grow(), tabs]).gap(12.)
        }
        .pad(10., 8.);
        let available = (u.env.width - 274.).max(160.);
        let columns = ((available + 16.) / 316.).floor().clamp(1., 3.);
        let width = (available + 16.) / columns - 16.;
        let origin_slot = lib
            .styles
            .iter()
            .any(|p| p.metadata.origin_author_login.is_some());
        let mut cards = vec![];
        for pack in &lib.styles {
            let id = pack.id;
            let active = Some(id) == selected;
            let activate = if active {
                "style.pack.current"
            } else if selection {
                "style.pack.useForSelection"
            } else {
                "style.pack.activate"
            };
            let mode = pack.metadata.base_mode;
            let glyph = match mode {
                Some(StyleMode::Raw) => "mic",
                Some(StyleMode::Light) => "sparkle",
                Some(StyleMode::Structured) => "layout",
                Some(StyleMode::Formal) => "text",
                _ => "style",
            };
            let icon = pack
                .metadata
                .icon_png
                .as_ref()
                .map(|png| u.passive("", Kind::Png(png.clone().into())).size(36., 36.))
                .unwrap_or_else(|| u.glyph(glyph, 21., u.p.ink));
            let title = u.fmt(
                "style.pack.uploadIcon",
                &[("name", pack.document.name.clone())],
            );
            let upload = u
                .tap(
                    ("style-icon", id),
                    &title,
                    Kind::ActionGroup(Axis::Column, vec![icon]),
                    move |d| {
                        d.effects.push(Effect::Pick(Picker::StyleIcon {
                            style: id,
                            revision,
                        }))
                    },
                )
                .size(40., 40.)
                .align(Align::Center)
                .justify(Justify::Center)
                .round(12.)
                .fill(u.p.surface)
                .tooltip(title.clone());
            let mut header = vec![
                u.text(&pack.document.name, 15., Weight::Semibold, u.p.ink)
                    .line(22.)
                    .grow()
                    .lines(2),
            ];
            if pack.metadata.icon_png.is_some() {
                header.push(
                    u.icon(
                        ("reset-icon", id),
                        "style.pack.resetIcon",
                        "close",
                        move |d| {
                            d.library_change(
                                revision,
                                vec![KnowledgeChange::SetStyleIcon {
                                    style: id,
                                    png: None,
                                }],
                            )
                        },
                    )
                    .size(20., 20.),
                )
            }
            header.push(upload);
            let header = u.row(header);
            let pill = |key: &str, ink: u32| {
                u.text(u.t(key), 11., Weight::Regular, ink)
                    .line(16.)
                    .pad(4., 8.)
                    .round(12.)
                    .fill(u.p.surface)
            };
            let mut badges = vec![pill(
                if pack.builtin {
                    "style.pack.builtin"
                } else {
                    "style.pack.imported"
                },
                u.p.secondary,
            )];
            if active {
                badges.extend([
                    u.glyph("check", 14., u.p.blue),
                    pill("style.pack.current", u.p.blue),
                ])
            }
            let description = u
                .text(
                    &pack.document.description,
                    13.,
                    Weight::Regular,
                    u.p.secondary,
                )
                .line(20.)
                .lines(3)
                .tooltip(&pack.document.description);
            let mut actions = vec![
                u.tap(
                    ("use", id),
                    u.t(activate),
                    Kind::Button(if active {
                        Button::Subtle
                    } else {
                        Button::Primary
                    }),
                    move |d| d.select_style(revision, Some(id), selection),
                )
                .active_if(!active)
                .height(30.),
                u.tap(
                    ("export", id),
                    u.t("style.pack.exportShort"),
                    Kind::IconButton {
                        icon: "archive".into(),
                        active: false,
                        icon_only: false,
                        variant: Button::Secondary,
                    },
                    move |d| d.export_style(id),
                )
                .height(30.),
                u.tap(
                    ("edit", id),
                    u.t("style.pack.edit"),
                    Kind::IconButton {
                        icon: "pencil".into(),
                        active: false,
                        icon_only: false,
                        variant: Button::Secondary,
                    },
                    move |d| d.edit_style(Some(id)),
                )
                .height(30.),
            ];
            if !pack.builtin {
                let name = pack.document.name.clone();
                actions.push(
                    u.icon(
                        ("remove-style", id),
                        "style.pack.deleteImported",
                        "trash",
                        move |d| {
                            d.confirm_with(
                                "style.pack.deleteImported",
                                "style.pack.deleteLocalScope",
                                vec![("name", name.clone())],
                                move |d| {
                                    d.library_change(
                                        revision,
                                        vec![KnowledgeChange::DeleteStyle(id)],
                                    )
                                },
                            )
                        },
                    )
                    .size(30., 30.)
                    .style(|l| l.tint = Some(u.p.red)),
                );
            }
            let mut upper = vec![header, u.row(badges).gap(6.)];
            if origin_slot {
                let badges = pack
                    .metadata
                    .origin_author_login
                    .as_ref()
                    .map(|name| {
                        u.text(format!("@{name}"), 12., Weight::Medium, u.p.green)
                            .pad(3., 8.)
                            .round(12.)
                            .fill(u.p.green)
                            .style(|l| l.fill_opacity = 0.12)
                    })
                    .into_iter()
                    .collect();
                upper.push(u.row(badges).height(24.))
            }
            upper.push(description);
            let mut tags = vec![];
            let mode_key = match mode {
                Some(StyleMode::Raw) => Some("style.modes.raw.name"),
                Some(StyleMode::Formal) => Some("style.modes.formal.name"),
                Some(StyleMode::Structured) => Some("style.modes.structured.name"),
                Some(StyleMode::Light) => Some("style.modes.light.name"),
                None => None,
            };
            if let Some(key) = if selection {
                Some("style.pack.writtenPolish")
            } else {
                mode_key
            } {
                tags.push(pill(key, u.p.text))
            }
            tags.extend(pack.metadata.tags.iter().map(|v| {
                u.text(v, 11., Weight::Regular, u.p.secondary)
                    .line(16.)
                    .pad(4., 8.)
                    .round(12.)
                    .fill(u.p.surface)
            }));
            let card = u
                .card(vec![
                    u.col(upper).gap(6.),
                    u.col(vec![
                        u.row(tags).gap(8.).wrap(),
                        u.row(actions).gap(8.).wrap(),
                    ])
                    .gap(8.),
                ])
                .justify(Justify::Between)
                .round(20.)
                .fill(if active { u.p.subtle } else { u.p.card });
            cards.push(card.width(width).style(|l| l.min_height = Some(236.)));
        }
        cards.push(
            u.tap(
                "new-style",
                u.t("style.pack.addPackTileTitle"),
                Kind::ActionGroup(
                    Axis::Column,
                    vec![
                        u.col(vec![u.glyph("plus", 22., u.p.text)])
                            .size(44., 44.)
                            .align(Align::Center)
                            .justify(Justify::Center)
                            .round(12.)
                            .fill(u.p.card),
                        u.heading("style.pack.addPackTileTitle"),
                        u.hint("style.pack.addPackTileHint"),
                    ],
                ),
                |d| d.edit_style(None),
            )
            .size(width, 236.)
            .align(Align::Center)
            .justify(Justify::Center)
            .gap(8.)
            .style(|l| l.hover = Some(u.p.hover))
            .fill(u.p.surface)
            .round(20.),
        );
        let grid = u.row(cards).wrap().gap(16.).align(Align::Stretch);
        u.col(vec![header, subhead, u.col(vec![grid]).scroll("packs")])
            .gap(20.)
    }
}

use super::*;

#[derive(Default)]
pub(super) struct Gallery {
    tab: usize,
    epoch: u64,
    moves: u32,
    collapsed: bool,
    toggle_off: bool,
    unchecked: bool,
    choice: usize,
    input: String,
    confirming: bool,
    skeleton: bool,
    busy: bool,
}

impl Desktop {
    pub(crate) fn gallery_open(&self) -> bool {
        self.modal
            .as_ref()
            .is_some_and(|m| matches!(m.style, DialogStyle::Sheet { .. }))
    }
    pub(crate) fn open_gallery(&mut self) {
        self.showcase.gallery.confirming = false;
        self.dialog("gallery.title", |d, u| vec![d.gallery_view(u)]);
        self.present_as(DialogStyle::Sheet {
            width: 920.,
            height: 660.,
        })
    }
    fn gallery_view(&self, u: &Ui) -> Control {
        let active = self.showcase.gallery.tab;
        let tabs = u.segments(
            [
                "gallery.tokens",
                "gallery.icons",
                "gallery.controls",
                "gallery.feedback",
            ]
            .into_iter()
            .enumerate()
            .map(|(index, key)| {
                u.segment(key, index == active, move |d| {
                    d.showcase.gallery.tab = index;
                    d.showcase.gallery.confirming = false
                })
            })
            .collect(),
        );
        let shortcut = if u.env.platform == Platform::MacOS {
            "⌘⇧G"
        } else {
            "Ctrl+Shift+G"
        };
        let title = u.row(vec![
            u.heading("gallery.title"),
            u.text(shortcut, 11., Weight::Medium, u.p.muted)
                .pad(3., 6.)
                .fill(u.p.surface)
                .round(5.),
        ]);
        let close = u.icon(
            "close-gallery",
            "common.close",
            "close",
            Self::cancel_dialog,
        );
        let header = if u.env.width < 980. {
            u.col(vec![u.row(vec![title.grow(), close]), tabs])
        } else {
            u.row(vec![title.grow(), tabs, close])
        };
        let body = match active {
            0 => tokens(u),
            1 => self.gallery_motion(u),
            2 => self.gallery_controls(u),
            _ => self.gallery_feedback(u),
        };
        let mut children = vec![
            header.pad(14., 20.),
            u.divider(),
            u.col(body).gap(20.).pad(16., 20.).scroll(("demo", active)),
        ];
        children.extend(self.toast_control(u));
        u.col(children).gap(0.).grow()
    }
    fn gallery_motion(&self, u: &Ui) -> Vec<Control> {
        let g = &self.showcase.gallery;
        let mut icons = vec![];
        for (index, key) in [
            "bell",
            "overview",
            "history",
            "vocab",
            "style",
            "translate",
            "selectionAsk",
            "settings",
            "mic",
            "search",
            "plus",
            "check",
            "copy",
            "trash",
            "refresh",
            "sparkle",
            "bolt",
            "clock",
            "chevRight",
            "chevLeft",
            "chevDown",
            "expand",
            "external",
            "pencil",
            "restore",
            "volume",
            "send",
            "globe",
            "lock",
            "shield",
            "eye",
            "info",
            "help",
            "filter",
            "download",
            "upload",
        ]
        .into_iter()
        .enumerate()
        {
            icons.push(
                u.tap(
                    ("glyph", key),
                    key,
                    Kind::ActionGroup(
                        Axis::Column,
                        vec![
                            u.glyph(key, 20., u.p.ink),
                            u.text(key, 10., Weight::Medium, u.p.muted).lines(1),
                        ],
                    ),
                    |d| d.showcase.gallery.epoch = d.new_id(),
                )
                .size(88., 52.)
                .align(Align::Center)
                .justify(Justify::Center)
                .round(8.)
                .style(|l| {
                    l.hover = Some(u.p.surface);
                    l.motion = Some(MotionCue::new(MotionKind::List, g.epoch).index(index))
                }),
            )
        }
        let number = (1284 + g.moves * 373) % 9999;
        let progress = ((64 + 27 * g.moves) % 100).max(12);
        let header = u.row(vec![
            u.heading("gallery.icons").grow(),
            u.button("gallery.replay", Button::Secondary, |d| {
                d.showcase.gallery.epoch = d.new_id()
            }),
        ]);
        let data = u
            .row(vec![
                u.number(number.to_string(), 24., Weight::Semibold, u.p.ink)
                    .typography(|t| t.odometer = true),
                u.passive(
                    format!("{progress}%"),
                    Kind::Progress(progress as f32 / 100.),
                )
                .grow()
                .height(7.),
                u.button("gallery.random", Button::Secondary, |d| {
                    d.showcase.gallery.moves += 1
                }),
                u.button("gallery.disclose", Button::Ghost, |d| {
                    d.showcase.gallery.collapsed = !d.showcase.gallery.collapsed
                }),
            ])
            .wrap();
        let extra = u.col(vec![u.hint("gallery.disclosureBody")]).style(|l| {
            l.disclosure = Some(openless_desktop_ui_kit::Disclosure {
                expanded: !g.collapsed,
                extent: 38.,
            })
        });
        vec![
            u.card(vec![header, u.row(icons).gap(6.).wrap()]),
            u.card(vec![data, extra]),
        ]
    }
    fn gallery_controls(&self, u: &Ui) -> Vec<Control> {
        let g = &self.showcase.gallery;
        let buttons = [
            ("gallery.primary", Button::Primary),
            ("gallery.secondary", Button::Secondary),
            ("gallery.subtle", Button::Subtle),
            ("gallery.ghost", Button::Ghost),
            ("common.delete", Button::Destructive),
        ]
        .into_iter()
        .map(|(k, b)| u.button(k, b, |d| d.notice("common.saved")))
        .chain([
            u.button("settings.channels.disabled", Button::Secondary, |_| {})
                .active_if(false),
            u.button(
                if g.busy {
                    "common.loading"
                } else {
                    "gallery.busy"
                },
                Button::Secondary,
                |d| d.showcase.gallery.busy = !d.showcase.gallery.busy,
            ),
        ])
        .collect();
        let choices = u.segments(
            ["gallery.fast", "gallery.balanced", "gallery.accurate"]
                .into_iter()
                .enumerate()
                .map(|(i, k)| u.segment(k, g.choice == i, move |d| d.showcase.gallery.choice = i))
                .collect(),
        );
        vec![
            u.card(vec![u.heading("gallery.buttons"), u.row(buttons).wrap()]),
            u.card(vec![
                u.heading("gallery.controls"),
                u.row(vec![
                    u.toggle("gallery.toggle", !g.toggle_off, |d, on| {
                        d.showcase.gallery.toggle_off = !on
                    }),
                    u.tap(
                        "check-demo",
                        u.t("gallery.checkbox"),
                        Kind::Checkbox(!g.unchecked),
                        |d| d.showcase.gallery.unchecked = !d.showcase.gallery.unchecked,
                    ),
                    choices,
                ])
                .wrap(),
                u.field("gallery.input", &g.input, |d, s| {
                    d.showcase.gallery.input = s
                })
                .width(340.)
                .style(|l| l.hide_label = true),
            ]),
        ]
    }
    fn gallery_feedback(&self, u: &Ui) -> Vec<Control> {
        let g = &self.showcase.gallery;
        let mut actions = vec![
            u.heading("gallery.feedback"),
            u.row(vec![
                u.button("gallery.done", Button::Secondary, |d| {
                    d.notice("common.saved")
                }),
                u.button("gallery.warning", Button::Secondary, |d| {
                    d.toast("gallery.warning", Tone::Warning)
                }),
                u.button("gallery.error", Button::Destructive, |d| {
                    d.toast("common.operationFailed", Tone::Danger)
                }),
                u.button("gallery.confirm", Button::Secondary, |d| {
                    d.showcase.gallery.confirming = true
                }),
            ])
            .wrap(),
        ];
        if g.confirming {
            actions.push(u.row(vec![
                u.button("common.cancel", Button::Secondary, |d| {
                    d.showcase.gallery.confirming = false
                }),
                u.button("common.delete", Button::Destructive, |d| {
                    d.showcase.gallery.confirming = false;
                    d.notice("gallery.confirmed")
                }),
            ]))
        }
        let toggle = u.button(
            if g.skeleton {
                "gallery.empty"
            } else {
                "gallery.skeleton"
            },
            Button::Secondary,
            |d| d.showcase.gallery.skeleton = !d.showcase.gallery.skeleton,
        );
        let state = if g.skeleton {
            u.col(
                (0..3)
                    .map(|i| {
                        u.col(vec![])
                            .height(13.)
                            .fill(u.p.surface)
                            .round(6.)
                            .style(|l| l.width_fraction = Some(0.92 - i as f32 * 0.16))
                    })
                    .collect(),
            )
        } else {
            u.empty("gallery.noItems", "gallery.emptyHint")
        };
        vec![
            u.card(actions),
            u.card(vec![u.row(vec![toggle]).justify(Justify::End), state]),
        ]
    }
}
fn tokens(u: &Ui) -> Vec<Control> {
    let p = u.p;
    let chips = [
        ("bg", p.background),
        ("card", p.card),
        ("surface", p.surface),
        ("side", p.sidebar),
        ("ink", p.ink),
        ("text", p.text),
        ("secondary", p.secondary),
        ("muted", p.muted),
        ("accent", p.accent),
        ("subtle", p.subtle),
        ("green", p.green),
        ("red", p.red),
    ]
    .into_iter()
    .map(|(k, c)| {
        u.col(vec![
            u.col(vec![])
                .height(44.)
                .fill(c)
                .round(9.)
                .style(|l| l.border = true),
            u.text(k, 12., Weight::Medium, p.text),
        ])
        .width(116.)
        .gap(4.)
    })
    .collect();
    let mut rows = vec![u.heading("gallery.type")];
    for (i, size) in [32., 26., 20., 16., 14., 13., 12., 11.5, 11.]
        .into_iter()
        .enumerate()
    {
        rows.push(u.row(vec![
                u.text(format!("{size} pt"), 12., Weight::Medium, p.muted)
                    .width(150.),
                u.text(
                    u.t("gallery.sample"),
                    size,
                    if i < 4 {
                        Weight::Semibold
                    } else {
                        Weight::Regular
                    },
                    p.ink,
                )
                .grow(),
            ]))
    }
    let spaces = [4., 6., 8., 12., 16., 20., 24., 32.]
        .into_iter()
        .map(|v| {
            u.col(vec![
                u.col(vec![])
                    .width(v * 3.)
                    .height(8.)
                    .round(4.)
                    .fill(p.blue),
                u.text(format!("{v} pt"), 11., Weight::Medium, p.muted),
            ])
            .pad(8., 8.)
            .round(v)
            .fill(p.surface)
        })
        .collect();
    vec![
        u.card(vec![
            u.heading("gallery.colors"),
            u.row(chips).gap(10.).wrap(),
        ]),
        u.card(rows),
        u.card(vec![u.heading("gallery.spacing"), u.row(spaces).wrap()]),
    ]
}

//! Interactive Component Gallery showcasing OpenLess design tokens, semantic icon motion,
//! standardized controls, and feedback/overlay primitives.
//! Opened via `Cmd+Shift+G` (`Ctrl+Shift+G`) or Settings → Advanced → Diagnostics.

use super::{
    AnimatedIcon, ButtonSize, ButtonVariant, OdometerNumber, OverlayScroll, StatusTone, UiBadge,
    UiButton, UiCheckbox, UiKeycap, UiProgress, UiRadio, UiSectionHeader, control_height,
    for_glyph, hover_sensor, icon_size, radius, space, type_size,
};
use crate::{shell::Workspace, ui::ToastTone, widgets::*};
use gpui::{prelude::*, *};
use gpui_component::input::{Input, InputState};

const GALLERY_GLYPHS: &[&str] = &[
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
];

pub struct GalleryState {
    return_focus: Option<FocusHandle>,
    pub tab: usize,
    replay_epoch: u64,
    disclosure_open: bool,
    demo_toggle: bool,
    demo_checkbox: bool,
    demo_radio: usize,
    demo_progress: f32,
    demo_busy: bool,
    demo_odometer: u64,
    demo_input: Option<Entity<InputState>>,
    show_skeleton: bool,
}

impl Default for GalleryState {
    fn default() -> Self {
        Self {
            return_focus: None,
            tab: 0,
            replay_epoch: 0,
            disclosure_open: true,
            demo_toggle: true,
            demo_checkbox: true,
            demo_radio: 0,
            demo_progress: 0.64,
            demo_busy: false,
            demo_odometer: 1284,
            demo_input: None,
            show_skeleton: false,
        }
    }
}

impl GalleryState {
    pub(crate) fn is_open(&self) -> bool {
        self.return_focus.is_some()
    }
}

impl Workspace {
    pub(crate) fn open_gallery(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.gallery.is_open() {
            return;
        }
        self.gallery.return_focus = Some(
            crate::access::focus_after_dismissing_menu(w, cx).unwrap_or_else(|| self.focus.clone()),
        );
        w.focus(&self.focus);
        cx.notify();
    }

    pub(crate) fn close_gallery(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(focus) = self.gallery.return_focus.take() {
            crate::access::dismiss_menu(w, cx);
            w.focus(&focus);
            cx.notify();
        }
    }

    pub(crate) fn gallery_layer(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.gallery.is_open() {
            return None;
        }
        let p = self.p;
        if self.gallery.demo_input.is_none() {
            let input = cx.new(|cx| InputState::new(w, cx).placeholder("Try typing here…"));
            self.gallery.demo_input = Some(input);
        }
        let tab = self.gallery.tab;
        let tab_labels = [
            "Tokens",
            "Icons & Motion",
            "Controls",
            "Feedback & Overlays",
        ];
        let segs = p.segments("gallery-tabs");
        let stacked = self.size.width * 0.92 < 780.;
        let tab_bar = segs
            .track()
            .children(tab_labels.into_iter().enumerate().map(|(i, title)| {
                let id = SharedString::from(format!("gallery-tab-{i}"));
                segs.item(id, title, tab == i)
                    .on_press(self.click(cx, move |s, _, cx| {
                        s.gallery.tab = i;
                        cx.notify();
                    }))
            }));

        let body: AnyElement = match tab {
            0 => self.gallery_tokens(p),
            1 => self.gallery_icons_motion(p, cx),
            2 => self.gallery_controls(p, cx),
            _ => self.gallery_feedback(p, cx),
        };

        let shortcut = if cfg!(target_os = "macos") {
            "⌘⇧G"
        } else {
            "Ctrl+Shift+G"
        };

        let title = row()
            .flex_none()
            .gap(dp(space::CONTROL))
            .child(
                label("Component Gallery", type_size::HEADING, p.ink)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(UiKeycap::new(p, shortcut));
        let close = p
            .tool("gallery-close", "close", self.t("common.close"))
            .on_press(self.click(cx, Self::close_gallery));
        let heading = row()
            .w_full()
            .justify_between()
            .gap(dp(space::CONTROL))
            .child(title);
        let header = if stacked {
            col()
                .gap(dp(space::ITEM))
                .child(heading.child(close))
                .child(row().child(tab_bar))
        } else {
            heading.child(tab_bar).child(close)
        };
        let sheet = col()
            .id("component-gallery-sheet")
            .w(dp(920.))
            .max_w(relative(0.92))
            .h(dp(660.))
            .max_h(relative(0.88))
            .pb(dp(space::GROUP))
            .rounded(radius::dialog())
            .bg(p.bg)
            .border_1()
            .border_color(p.hairline())
            .shadow(p.popup_shadow())
            .overflow_hidden()
            .child(
                header
                    .w_full()
                    .flex_shrink_0()
                    .px(dp(space::SECTION))
                    .pt(dp(space::GROUP + 4.))
                    .pb(dp(space::CONTROL))
                    .border_b_1()
                    .border_color(p.hairline()),
            )
            .child(
                OverlayScroll::new(
                    SharedString::from(format!("gallery-scroll-{tab}")),
                    p,
                    col()
                        .flex_shrink_0()
                        .px(dp(space::SECTION))
                        .pt(dp(space::SECTION))
                        .pb(dp(space::ITEM))
                        .gap(dp(space::SECTION))
                        .child(body),
                )
                .flex_1(),
            );

        Some(
            p.modal(
                "component-gallery-backdrop",
                sheet,
                self.click(cx, Self::close_gallery),
            )
            .sheet(),
        )
    }

    fn gallery_tokens(&self, p: Palette) -> AnyElement {
        let swatches = [
            ("bg", p.bg),
            ("card", p.card),
            ("surface", p.surface),
            ("side", p.side),
            ("ink", p.ink),
            ("text", p.text),
            ("secondary", p.secondary),
            ("muted", p.muted),
            ("accent", p.accent()),
            ("subtle", p.subtle),
            ("green", p.green),
            ("amber", p.amber_fg()),
            ("red", p.red),
        ];
        let color_grid = p
            .card()
            .flex_shrink_0()
            .gap(dp(space::CONTROL))
            .child(
                UiSectionHeader::new(p, "Semantic Color Tokens")
                    .description("Active theme surfaces, foreground hierarchy, and brand accents."),
            )
            .child(div().flex().flex_wrap().gap(dp(space::ITEM)).children(
                swatches.into_iter().map(|(name, color)| {
                    col()
                        .w(dp(116.))
                        .gap(dp(6.))
                        .child(
                            div()
                                .w_full()
                                .h(dp(44.))
                                .rounded(radius::sm())
                                .bg(color)
                                .border_1()
                                .border_color(p.hairline()),
                        )
                        .child(label(name, type_size::CAPTION, p.secondary))
                }),
            ));

        let type_rows = [
            ("Display", type_size::DISPLAY, FontWeight::SEMIBOLD),
            ("Title", type_size::TITLE, FontWeight::SEMIBOLD),
            ("Section", type_size::SECTION, FontWeight::SEMIBOLD),
            ("Heading", type_size::HEADING, FontWeight::SEMIBOLD),
            ("Navigation", type_size::NAVIGATION, FontWeight::MEDIUM),
            ("Body", type_size::BODY, FontWeight::NORMAL),
            ("Control", type_size::CONTROL, FontWeight::MEDIUM),
            ("Small", type_size::SMALL, FontWeight::NORMAL),
            ("Caption", type_size::CAPTION, FontWeight::MEDIUM),
        ];
        let type_card = p
            .card()
            .flex_shrink_0()
            .gap(dp(space::ITEM))
            .child(UiSectionHeader::new(p, "Type Scale"))
            .children(type_rows.into_iter().map(|(name, sz, weight)| {
                row()
                    .w_full()
                    .justify_between()
                    .gap(dp(space::GROUP))
                    .py(dp(4.))
                    .border_b_1()
                    .border_color(p.hairline())
                    .child(
                        label(format!("{name} · {sz:.0}px"), type_size::SMALL, p.muted)
                            .w(dp(150.))
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(dp(sz))
                            .font_weight(weight)
                            .text_color(p.ink)
                            .child("Voice input crafted with clarity"),
                    )
            }));

        let radii = p
            .card()
            .flex_shrink_0()
            .gap(dp(space::CONTROL))
            .child(
                UiSectionHeader::new(p, "Concentric Radius & Spacing Rhythm")
                    .description("r = max(4, R - p) on the 4px spacing grid."),
            )
            .child(
                row()
                    .w_full()
                    .gap(dp(space::GROUP))
                    .flex_wrap()
                    .items_start()
                    .child(
                        div()
                            .p(dp(space::GROUP))
                            .rounded(radius::card())
                            .bg(p.bg)
                            .border_1()
                            .border_color(p.line)
                            .child(
                                div()
                                    .p(dp(space::ITEM))
                                    .rounded(radius::inner(radius::CARD, space::GROUP))
                                    .bg(p.surface)
                                    .border_1()
                                    .border_color(p.line)
                                    .child(
                                        div()
                                            .px(dp(space::CONTROL))
                                            .py(dp(space::ITEM))
                                            .rounded(radius::inner(
                                                radius::inset(radius::CARD, space::GROUP),
                                                space::ITEM,
                                            ))
                                            .bg(p.subtle)
                                            .child(
                                                label(
                                                    "28 → 12 → 4px nested",
                                                    type_size::SMALL,
                                                    p.blue,
                                                )
                                                .font_weight(FontWeight::MEDIUM),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        col().flex_1().min_w(dp(264.)).gap(dp(6.)).children(
                            [
                                ("INSET", space::INSET),
                                ("ITEM", space::ITEM),
                                ("CONTROL", space::CONTROL),
                                ("GROUP", space::GROUP),
                                ("SECTION", space::SECTION),
                                ("PAGE", space::PAGE),
                                ("HERO", space::HERO),
                            ]
                            .into_iter()
                            .map(|(name, px_val)| {
                                row()
                                    .gap(dp(space::ITEM))
                                    .child(
                                        p.numeric(
                                            format!("{name} ({px_val:.0})"),
                                            type_size::CAPTION,
                                            p.muted,
                                        )
                                        .w(dp(110.))
                                        .flex_shrink_0(),
                                    )
                                    .child(
                                        div()
                                            .h(dp(8.))
                                            .w(dp(px_val * 3.))
                                            .rounded_full()
                                            .bg(p.accent()),
                                    )
                            }),
                        ),
                    ),
            );

        col()
            .flex_shrink_0()
            .gap(dp(space::GROUP))
            .child(color_grid)
            .child(type_card)
            .child(radii)
            .into_any_element()
    }

    fn gallery_icons_motion(&self, p: Palette, cx: &Context<Self>) -> AnyElement {
        let epoch = self.gallery.replay_epoch;
        let glyph_card = p
            .card()
            .flex_shrink_0()
            .gap(dp(space::CONTROL))
            .child(
                UiSectionHeader::new(p, "Semantic Outline Icons (1.75px stroke)")
                    .description(
                        "Hover any icon or press Replay All to inspect semantic micro-motion.",
                    )
                    .trailing(
                        UiButton::new("gallery-replay-icons", p, "Replay All")
                            .variant(ButtonVariant::Secondary)
                            .size(ButtonSize::Compact)
                            .leading("refresh")
                            .on_press(self.click(cx, |s, _, cx| {
                                s.gallery.replay_epoch += 1;
                                cx.notify();
                            })),
                    ),
            )
            .child(div().flex().flex_wrap().gap(dp(space::ITEM)).children(
                GALLERY_GLYPHS.iter().map(|glyph| {
                    let motion_name = format!("{:?}", for_glyph(glyph));
                    let key = SharedString::from(format!("gal-ico-{glyph}"));
                    col()
                        .relative()
                        .w(dp(88.))
                        .py(dp(10.))
                        .px(dp(6.))
                        .gap(dp(6.))
                        .items_center()
                        .rounded(radius::md())
                        .bg(p.bg)
                        .border_1()
                        .border_color(p.hairline())
                        .child(hover_sensor(
                            key.clone(),
                            SharedString::from(format!("gal-hover-{glyph}")),
                        ))
                        .child(
                            AnimatedIcon::new(*glyph, icon_size::LG, p.ink)
                                .key(key)
                                .replay_epoch(epoch),
                        )
                        .child(
                            label(*glyph, type_size::CAPTION, p.ink)
                                .font_weight(FontWeight::MEDIUM),
                        )
                        .child(label(motion_name, 10., p.muted))
                }),
            ));

        let data_card = p
            .card()
            .flex_shrink_0()
            .gap(dp(space::CONTROL))
            .child(
                UiSectionHeader::new(p, "Motion Primitives & Reactive Data")
                    .description("Odometer roll, animated progress bar, and disclosure transition.")
                    .trailing(
                        row()
                            .gap(dp(space::ITEM))
                            .child(
                                UiButton::new("gallery-bump-data", p, "Randomize")
                                    .size(ButtonSize::Compact)
                                    .variant(ButtonVariant::Subtle)
                                    .on_press(self.click(cx, |s, _, cx| {
                                        s.gallery.demo_odometer =
                                            (s.gallery.demo_odometer + 373) % 9999;
                                        s.gallery.demo_progress =
                                            ((s.gallery.demo_progress + 0.27) % 1.0).max(0.12);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                UiButton::new("gallery-toggle-disclosure", p, "Toggle Disclosure")
                                    .size(ButtonSize::Compact)
                                    .on_press(self.click(cx, |s, _, cx| {
                                        s.gallery.disclosure_open = !s.gallery.disclosure_open;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .gap(dp(space::SECTION))
                    .items_center()
                    .child(
                        col()
                            .gap(dp(4.))
                            .child(label("Odometer", type_size::CAPTION, p.muted))
                            .child(
                                OdometerNumber::new(
                                    "gallery-odo",
                                    p,
                                    self.gallery.demo_odometer.to_string(),
                                    type_size::DISPLAY,
                                    p.ink,
                                )
                                .font_weight(FontWeight::SEMIBOLD),
                            ),
                    )
                    .child(
                        col()
                            .flex_1()
                            .gap(dp(6.))
                            .child(
                                row()
                                    .justify_between()
                                    .child(label("Progress", type_size::CAPTION, p.muted))
                                    .child(p.numeric(
                                        format!("{:.0}%", self.gallery.demo_progress * 100.),
                                        type_size::CAPTION,
                                        p.secondary,
                                    )),
                            )
                            .child(UiProgress::new(
                                "gallery-prog",
                                p,
                                self.gallery.demo_progress,
                            )),
                    ),
            )
            .child(crate::motion::Disclosure {
                id: "gallery-disclosure".into(),
                body: self.gallery.disclosure_open.then(|| {
                    row()
                        .w_full()
                        .p(dp(space::CONTROL))
                        .rounded(radius::md())
                        .bg(p.bg)
                        .border_1()
                        .border_color(p.hairline())
                        .child(label(
                            "Animated disclosure body honoring Reduced Motion.",
                            type_size::CONTROL,
                            p.secondary,
                        ))
                }),
            });

        col()
            .flex_shrink_0()
            .gap(dp(space::GROUP))
            .child(glyph_card)
            .child(data_card)
            .into_any_element()
    }

    fn gallery_controls(&self, p: Palette, cx: &Context<Self>) -> AnyElement {
        let buttons = p
            .card()
            .flex_shrink_0()
            .gap(dp(space::CONTROL))
            .child(UiSectionHeader::new(p, "Button Matrix"))
            .child(
                row()
                    .flex_wrap()
                    .gap(dp(space::ITEM))
                    .child(
                        UiButton::new("gal-btn-primary", p, "Primary")
                            .variant(ButtonVariant::Primary)
                            .leading("plus"),
                    )
                    .child(
                        UiButton::new("gal-btn-secondary", p, "Secondary")
                            .variant(ButtonVariant::Secondary)
                            .leading("settings"),
                    )
                    .child(
                        UiButton::new("gal-btn-subtle", p, "Subtle")
                            .variant(ButtonVariant::Subtle)
                            .leading("sparkle"),
                    )
                    .child(UiButton::new("gal-btn-ghost", p, "Ghost").variant(ButtonVariant::Ghost))
                    .child(
                        UiButton::new("gal-btn-destructive", p, "Delete")
                            .variant(ButtonVariant::Destructive)
                            .leading("trash"),
                    )
                    .child(UiButton::new("gal-btn-disabled", p, "Disabled").disabled(true))
                    .child(
                        p.morph(
                            "gal-morph-btn",
                            p.solid("gal-morph-shell", p.ink).on_press(self.click(
                                cx,
                                |s, _, cx| {
                                    s.gallery.demo_busy = !s.gallery.demo_busy;
                                    cx.notify();
                                },
                            )),
                            if self.gallery.demo_busy {
                                "Working…"
                            } else {
                                "Toggle Busy"
                            },
                            p.bg,
                        )
                        .busy(self.gallery.demo_busy)
                        .height(control_height::DEFAULT),
                    ),
            )
            .child(
                row()
                    .gap(dp(space::ITEM))
                    .items_center()
                    .child(UiButton::new("gal-sz-sm", p, "Compact 28").size(ButtonSize::Compact))
                    .child(UiButton::new("gal-sz-md", p, "Default 34").size(ButtonSize::Default))
                    .child(UiButton::new("gal-sz-lg", p, "Large 40").size(ButtonSize::Large)),
            );

        let selection = p
            .card()
            .flex_shrink_0()
            .gap(dp(space::CONTROL))
            .child(UiSectionHeader::new(p, "Selection & Input Controls"))
            .child(
                row()
                    .flex_wrap()
                    .gap(dp(space::SECTION))
                    .items_center()
                    .child(crate::access::Toggle {
                        id: "gal-toggle".into(),
                        name: "Demo toggle".into(),
                        checked: self.gallery.demo_toggle,
                        disabled: false,
                        change: {
                            let ws = cx.weak_entity();
                            std::rc::Rc::new(move |on, _, cx| {
                                let on = *on;
                                let _ = ws.update(cx, |s, cx| {
                                    s.gallery.demo_toggle = on;
                                    cx.notify();
                                });
                            })
                        },
                    })
                    .child(
                        UiCheckbox::new(
                            "gal-check",
                            p,
                            "Checkbox option",
                            self.gallery.demo_checkbox,
                        )
                        .on_change({
                            let ws = cx.weak_entity();
                            move |checked, _, cx| {
                                let _ = ws.update(cx, |s, cx| {
                                    s.gallery.demo_checkbox = checked;
                                    cx.notify();
                                });
                            }
                        }),
                    )
                    .child(
                        row().gap(dp(space::CONTROL)).children(
                            ["Fast", "Balanced", "Accurate"]
                                .into_iter()
                                .enumerate()
                                .map(|(i, text)| {
                                    let ws = cx.weak_entity();
                                    UiRadio::new(
                                        SharedString::from(format!("gal-radio-{i}")),
                                        p,
                                        text,
                                        self.gallery.demo_radio == i,
                                    )
                                    .on_select(move |_, cx| {
                                        let _ = ws.update(cx, |s, cx| {
                                            s.gallery.demo_radio = i;
                                            cx.notify();
                                        });
                                    })
                                }),
                        ),
                    ),
            )
            .when_some(self.gallery.demo_input.as_ref(), |d, input| {
                d.child(
                    div().max_w(dp(340.)).child(
                        Input::new(input)
                            .prefix(icon("search", icon_size::SM, p.muted))
                            .cleanable(true)
                            .h(dp(control_height::DEFAULT))
                            .rounded(radius::md()),
                    ),
                )
            });

        let badges = p
            .card()
            .flex_shrink_0()
            .gap(dp(space::CONTROL))
            .child(UiSectionHeader::new(p, "Badges & Keycaps"))
            .child(
                row()
                    .flex_wrap()
                    .gap(dp(space::ITEM))
                    .child(UiBadge::new(p, "Neutral").tone(StatusTone::Neutral))
                    .child(
                        UiBadge::new(p, "Active")
                            .tone(StatusTone::Accent)
                            .icon("sparkle"),
                    )
                    .child(
                        UiBadge::new(p, "Connected")
                            .tone(StatusTone::Success)
                            .icon("check"),
                    )
                    .child(
                        UiBadge::new(p, "Attention")
                            .tone(StatusTone::Warning)
                            .icon("info"),
                    )
                    .child(
                        UiBadge::new(p, "Error")
                            .tone(StatusTone::Danger)
                            .icon("close"),
                    )
                    .child(UiBadge::new(p, "Muted").tone(StatusTone::Muted))
                    .child(UiKeycap::new(p, "⌘"))
                    .child(UiKeycap::new(p, "⇧"))
                    .child(UiKeycap::new(p, "G"))
                    .child(UiKeycap::new(p, "Fn")),
            );

        col()
            .flex_shrink_0()
            .gap(dp(space::GROUP))
            .child(buttons)
            .child(selection)
            .child(badges)
            .into_any_element()
    }

    fn gallery_feedback(&self, p: Palette, cx: &Context<Self>) -> AnyElement {
        let toasts = p
            .card()
            .flex_shrink_0()
            .gap(dp(space::CONTROL))
            .child(
                UiSectionHeader::new(p, "Toasts & Confirmations")
                    .description("Trigger live notifications using the app's real toast overlay."),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap(dp(space::ITEM))
                    .child(
                        UiButton::new("gal-toast-done", p, "Done Toast").on_press(self.click(
                            cx,
                            |s, _, cx| {
                                s.toast_status("Saved changes", ToastTone::Done, cx);
                            },
                        )),
                    )
                    .child(
                        UiButton::new("gal-toast-info", p, "Warning Toast").on_press(self.click(
                            cx,
                            |s, _, cx| {
                                s.toast_status(
                                    "Check your microphone input",
                                    ToastTone::Warning,
                                    cx,
                                );
                            },
                        )),
                    )
                    .child(
                        UiButton::new("gal-toast-error", p, "Error Toast")
                            .variant(ButtonVariant::Destructive)
                            .on_press(self.click(cx, |s, _, cx| {
                                s.toast_status("Could not reach endpoint", ToastTone::Error, cx);
                            })),
                    )
                    .child(crate::ui::Popconfirm::new(
                        "gal-popconfirm",
                        p,
                        p.button("gal-popconfirm-trigger", "Popconfirm"),
                        "This confirms inline without opening a blocking modal.",
                        "Delete",
                        "Cancel",
                        self.click(cx, |s, _, cx| {
                            s.toast_status("Confirmed", ToastTone::Done, cx);
                        }),
                    )),
            );

        let states = p
            .card()
            .flex_shrink_0()
            .gap(dp(space::CONTROL))
            .child(
                UiSectionHeader::new(p, "Empty & Skeleton States").trailing(
                    UiButton::new(
                        "gal-toggle-skel",
                        p,
                        if self.gallery.show_skeleton {
                            "Show Empty"
                        } else {
                            "Show Skeleton"
                        },
                    )
                    .size(ButtonSize::Compact)
                    .on_press(self.click(cx, |s, _, cx| {
                        s.gallery.show_skeleton = !s.gallery.show_skeleton;
                        cx.notify();
                    })),
                ),
            )
            .child(if self.gallery.show_skeleton {
                col()
                    .gap(dp(space::ITEM))
                    .p(dp(space::GROUP))
                    .rounded(radius::md())
                    .bg(p.bg)
                    .child(
                        div()
                            .h(dp(14.))
                            .w(relative(0.38))
                            .rounded_full()
                            .bg(p.surface),
                    )
                    .child(
                        div()
                            .h(dp(12.))
                            .w(relative(0.86))
                            .rounded_full()
                            .bg(p.surface),
                    )
                    .child(
                        div()
                            .h(dp(12.))
                            .w(relative(0.64))
                            .rounded_full()
                            .bg(p.surface),
                    )
                    .into_any_element()
            } else {
                self.empty_state(
                    "gallery-empty",
                    EmptySize::Card,
                    EmptyKind::FirstUse,
                    "No items yet",
                )
                .description("Use quiet empty states with one clear next action.")
                .into_any_element()
            });

        col()
            .flex_shrink_0()
            .gap(dp(space::GROUP))
            .child(toasts)
            .child(states)
            .into_any_element()
    }
}

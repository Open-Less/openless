use super::*;
use crate::ui::space;

const STYLE_GRID_SIDEBAR_DP: f32 = crate::shell::SIDEBAR_WIDTH_DP;
const STYLE_GRID_SHELL_PAD_X_DP: f32 = 48.;
const STYLE_GRID_LIST_PAD_X_DP: f32 = 16.;
const STYLE_GRID_GAP_DP: f32 = 16.;
const STYLE_CARD_MIN_W_DP: f32 = 300.;
const STYLE_CARD_PAD_X_DP: f32 = 24.;
const STYLE_CARD_ICON_DP: f32 = 40.;
const STYLE_CARD_HEADER_GAP_DP: f32 = 10.;
const STYLE_CARD_ORIGIN_SLOT_DP: f32 = 24.;
const STYLE_CARD_ORIGIN_GAP_DP: f32 = 6.;
const STYLE_CARD_ACTION_H_DP: f32 = 27.;
const STYLE_CARD_ACTION_GAP_DP: f32 = 8.;
const STYLE_CARD_MIN_H_DP: f32 = 236.;

#[derive(Clone, Copy, Debug, PartialEq)]
struct StyleGridLayout {
    columns: u16,
    reserve_origin_slot: bool,
    actions_min_h_dp: f32,
    card_min_h_dp: f32,
}

fn style_grid_width(viewport_width_dp: f32) -> f32 {
    (viewport_width_dp
        - STYLE_GRID_SIDEBAR_DP
        - STYLE_GRID_SHELL_PAD_X_DP
        - STYLE_GRID_LIST_PAD_X_DP)
        .max(0.)
}

fn style_grid_columns(viewport_width_dp: f32, stacked_pref: bool) -> u16 {
    if stacked_pref {
        return 1;
    }
    let available = style_grid_width(viewport_width_dp);
    ((available + STYLE_GRID_GAP_DP) / (STYLE_CARD_MIN_W_DP + STYLE_GRID_GAP_DP))
        .floor()
        .clamp(1., 3.) as u16
}

fn style_card_inner_width_dp(viewport_width_dp: f32, columns: u16) -> f32 {
    let cols = f32::from(columns.max(1));
    let available = style_grid_width(viewport_width_dp) - STYLE_GRID_GAP_DP * (cols - 1.);
    (available / cols - STYLE_CARD_PAD_X_DP).max(0.)
}

fn selectable_pack_count(packs: &[StylePack], selection: bool) -> usize {
    packs
        .iter()
        .filter(|pack| !selection || pack.id != "builtin.raw")
        .count()
}

fn style_action_row_width_dp(
    activate_w_dp: f32,
    export_w_dp: f32,
    edit_w_dp: f32,
    has_delete: bool,
) -> f32 {
    let base = activate_w_dp + export_w_dp + edit_w_dp + STYLE_CARD_ACTION_GAP_DP * 2.;
    if has_delete {
        base + STYLE_CARD_ACTION_GAP_DP + STYLE_CARD_ACTION_H_DP
    } else {
        base
    }
}

fn style_grid_layout(
    viewport_width_dp: f32,
    stacked_pref: bool,
    reserve_origin_slot: bool,
    max_action_row_w_dp: f32,
) -> StyleGridLayout {
    let columns = style_grid_columns(viewport_width_dp, stacked_pref);
    let card_inner_w_dp = style_card_inner_width_dp(viewport_width_dp, columns);
    let wraps_actions = max_action_row_w_dp > card_inner_w_dp + 0.5;
    let actions_min_h_dp = if wraps_actions {
        STYLE_CARD_ACTION_H_DP * 2. + STYLE_CARD_ACTION_GAP_DP
    } else {
        STYLE_CARD_ACTION_H_DP
    };
    let card_min_h_dp = STYLE_CARD_MIN_H_DP
        + if reserve_origin_slot {
            STYLE_CARD_ORIGIN_SLOT_DP + STYLE_CARD_ORIGIN_GAP_DP
        } else {
            0.
        }
        + if wraps_actions {
            STYLE_CARD_ACTION_H_DP + STYLE_CARD_ACTION_GAP_DP
        } else {
            0.
        };
    StyleGridLayout {
        columns,
        reserve_origin_slot,
        actions_min_h_dp,
        card_min_h_dp,
    }
}

fn normalized_origin_author<'a>(origin: Option<&'a str>, dev_login: &str) -> Option<&'a str> {
    let dev = dev_login.trim();
    origin
        .map(str::trim)
        .filter(|author| !author.is_empty() && *author != dev)
}

fn style_activate_labels(lang: &crate::locale::Language, selection: bool) -> [SharedString; 2] {
    [
        lang.t(if selection {
            "style.pack.useForSelection"
        } else {
            "style.pack.activate"
        }),
        lang.t("style.pack.current"),
    ]
}

fn card_id(pack: &StylePack, action: &'static str) -> ElementId {
    ElementId::NamedChild(
        Box::new(SharedString::from(pack.id.clone()).into()),
        action.into(),
    )
}

impl Workspace {
    fn import_pack(&self, cx: &mut Context<Self>) {
        self.choose_file(self.t("style.pack.importZip"), cx, |s, path, cx| {
            if s.packs.importing {
                return;
            }
            s.packs.importing = true;
            let progress_id = s.start_progress_toast(s.t("desktop.importingPack"), cx);
            cx.notify();
            let core = s.desktop.core.clone();
            s.work(
                cx,
                async move {
                    tokio::task::spawn_blocking(move || Ok(core.import_style_pack_path(&path)?))
                        .await?
                },
                move |s, r, cx| {
                    s.packs.importing = false;
                    match r {
                        Ok(pack) => {
                            let pack_id = pack.id.clone();
                            let msg = s
                                .lang
                                .fmt("style.pack.importSuccess", &[("name", pack.name)]);
                            let use_now = crate::toast::ToastAction {
                                label: s.t("desktop.useNow"),
                                callback: std::rc::Rc::new(move |s, _, cx| {
                                    s.activate_style(pack_id.clone(), cx);
                                }),
                            };
                            if !s.finish_progress_toast(
                                progress_id,
                                msg.clone(),
                                crate::toast::ToastTone::Done,
                                Some(use_now.clone()),
                                cx,
                            ) {
                                let spec = crate::notifications::NotificationSpec::new(
                                    msg,
                                    SharedString::default(),
                                    crate::notifications::NotifKind::Success,
                                )
                                .action(
                                    crate::notifications::NotifAction::primary(
                                        use_now.label,
                                        use_now.callback,
                                    ),
                                );
                                s.notify(spec, cx);
                            }
                        }
                        Err(e) => {
                            let err_text = e.to_string();
                            if !s.finish_progress_toast(
                                progress_id,
                                err_text.clone(),
                                crate::toast::ToastTone::Error,
                                None,
                                cx,
                            ) {
                                let spec = crate::notifications::NotificationSpec::new(
                                    s.t("style.pack.importZip"),
                                    err_text,
                                    crate::notifications::NotifKind::Error,
                                );
                                s.notify(spec, cx);
                            }
                        }
                    }
                },
            )
        });
    }

    pub fn styles_page(&self, w: &Window, cx: &Context<Self>) -> Div {
        self.styles_page_with_grid(w, cx, std::convert::identity)
    }

    pub(crate) fn styles_page_with_grid(
        &self,
        w: &Window,
        cx: &Context<Self>,
        inspect: impl FnOnce(Div) -> Div,
    ) -> Div {
        let p = self.p;
        let selection = self.packs.selection;
        let width = style_grid_width(self.size.width);
        let mode_width = ["style.pack.dictationTab", "style.pack.selectionTab"]
            .into_iter()
            .map(|key| p.text_width(w, self.t(key), 13., FontWeight::MEDIUM) + 28.)
            .sum::<f32>();
        let stacked = self.prefs.stacked_row_layout || width < mode_width + 340.;
        let raw = self.styles.iter().find(|s| s.id == "builtin.raw");
        let mut packs = self.styles.iter().collect::<Vec<_>>();
        let removed = self
            .packs
            .removing
            .as_ref()
            .filter(|(_, deleted)| !packs.iter().any(|item| item.id == deleted.id));
        if let Some((index, pack)) = removed {
            packs.insert((*index).min(packs.len()), pack);
        }
        packs.retain(|s| s.id != "builtin.raw");
        packs.sort_by_key(|s| match s.id.as_str() {
            "builtin.light" => 1,
            "builtin.structured" => 2,
            "builtin.formal" => 3,
            _ if s.kind == StylePackKind::Builtin => 0,
            _ => 4,
        });
        let import_label = self.t("style.pack.importZip");
        let import_name = self.t(if self.packs.importing {
            "common.loading"
        } else {
            "style.pack.importZip"
        });
        let import_width = [import_label.clone(), self.t("common.loading")]
            .into_iter()
            .map(|label| p.text_width(w, label, 14., FontWeight::MEDIUM))
            .fold(0., f32::max)
            .ceil()
            + 64.;
        let import = if self.packs.importing {
            p.disabled_primary("import", import_name)
        } else {
            p.primary("import", import_label)
                .flex_row_reverse()
                .child(icon("archive", 15., p.bg))
                .on_press(self.click(cx, |s, _, cx| s.import_pack(cx)))
        };
        let toolbar = row()
            .flex_shrink_0()
            .gap(dp(8.))
            .pr(dp(space::SECTION))
            .when(width < 480., |d| d.flex_col().items_start())
            .child(p.heading("", self.t("style.pack.title"), self.t("style.pack.desc")))
            .child(import.w(dp(import_width)).h(dp(40.)).text_size(dp(14.)));
        let segments = p.segments();
        let modes = segments.track().children(
            [
                ("style.pack.dictationTab", false),
                ("style.pack.selectionTab", true),
            ]
            .into_iter()
            .map(|(key, value)| {
                segments
                    .item(key, self.t(key), selection == value)
                    .on_press(self.click(cx, move |s, _, cx| {
                        s.packs.selection = value;
                        cx.notify();
                    }))
            }),
        );
        let header = row()
            .gap(dp(12.))
            .flex_shrink_0()
            .justify_between()
            .items_start()
            .when(stacked, |d| d.flex_col())
            .py(dp(if stacked { 10. } else { 14. }))
            .px(dp(8.))
            .mr(dp(space::SECTION))
            .border_b_1()
            .border_color(p.hairline())
            .child(
                row()
                    .gap(dp(12.))
                    .when_else(stacked, |d| d.w_full(), |d| d.flex_1())
                    .min_w_0()
                    .items_start()
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(dp(4.))
                            .child(
                                label(
                                    self.t(if selection {
                                        "style.pack.selectionListTitle"
                                    } else {
                                        "style.pack.listTitle"
                                    }),
                                    15.,
                                    p.ink,
                                )
                                .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(
                                paragraph(
                                    self.t(if selection {
                                        "style.pack.selectionListDesc"
                                    } else {
                                        "style.pack.listDesc"
                                    }),
                                    12.,
                                    p.secondary,
                                )
                                .line_clamp(2)
                                .text_ellipsis(),
                            ),
                    )
                    .when_some(raw.filter(|_| !selection), |d, pack| {
                        let raw_base = self.style_label(pack);
                        let raw_active: SharedString =
                            format!("{raw_base} · {}", self.t("style.pack.active")).into();
                        let title = if pack.active {
                            raw_active.clone()
                        } else {
                            raw_base.clone()
                        };
                        let raw_shell = p
                            .control("raw")
                            .named(title.clone())
                            .bg(p.surface)
                            .text_color(p.ink)
                            .when_else(
                                pack.active || self.packs.activating,
                                |d| d.opacity(0.6).cursor_default(),
                                |d| {
                                    d.on_press(self.click(cx, |s, _, cx| {
                                        s.activate_style("builtin.raw".into(), cx)
                                    }))
                                },
                            );
                        d.child(
                            p.morph("raw-style-morph", raw_shell, title, p.ink)
                                .height(27.)
                                .pad_x(12.)
                                .lock_labels([raw_base, raw_active]),
                        )
                    }),
            )
            .child(modes)
            .when(width >= mode_width + 435., |d| {
                d.child(
                    p.numeric_badge(
                        self.lang.count(
                            "style.pack.listCount",
                            selectable_pack_count(&self.styles, selection),
                        ),
                        58.,
                    )
                    .mt(dp(4.))
                    .text_color(p.secondary)
                    .text_size(dp(12.)),
                )
            });
        let activate_locks = style_activate_labels(&self.lang, selection);
        let activate_w = (activate_locks
            .iter()
            .map(|text| p.text_width(w, text.clone(), 13., FontWeight::MEDIUM))
            .fold(0_f32, f32::max)
            + 28.)
            .max(STYLE_CARD_ACTION_H_DP);
        let export_w =
            p.text_width(w, self.t("style.pack.exportShort"), 13., FontWeight::MEDIUM) + 46.;
        let edit_w = p.text_width(w, self.t("style.pack.edit"), 13., FontWeight::MEDIUM) + 46.;
        let reserve_origin_slot = packs.iter().any(|pack| {
            normalized_origin_author(
                pack.origin_author_login.as_deref(),
                &self.prefs.marketplace_dev_login,
            )
            .is_some()
        });
        let max_action_row_w_dp = packs
            .iter()
            .map(|pack| {
                style_action_row_width_dp(
                    activate_w,
                    export_w,
                    edit_w,
                    pack.kind != StylePackKind::Builtin,
                )
            })
            .fold(0_f32, f32::max);
        let layout = style_grid_layout(
            self.size.width,
            self.prefs.stacked_row_layout,
            reserve_origin_slot,
            max_action_row_w_dp,
        );
        let elapsed = self.changed.elapsed().as_secs_f32() * 1000.;
        let grid = div()
            .grid()
            .grid_cols(layout.columns)
            .w_full()
            .gap(dp(STYLE_GRID_GAP_DP))
            .children(packs.into_iter().enumerate().map(|(i, pack)| {
                let cell = self.style_card(pack, layout, activate_w, cx);
                let deleting = removed.is_some_and(|(_, old)| old.id == pack.id);
                let weak = cx.weak_entity();
                let id = pack.id.clone();
                // A clipped grid item has zero automatic minimum height. Keep the
                // clipping inside the cell so every grid row retains its natural height.
                div().w_full().min_w_0().child(ListDeleteCollapse::new(
                    card_id(pack, "collapse"),
                    deleting,
                    crate::motion::stagger(i, elapsed, w, cell),
                    move |_, cx| {
                        let _ = weak.update(cx, |s, cx| {
                            if s.packs
                                .removing
                                .as_ref()
                                .is_some_and(|(_, old)| old.id == id)
                            {
                                s.packs.removing = None;
                                cx.notify();
                            }
                        });
                    },
                ))
            }))
            .child(
                col()
                    .id("new-pack")
                    .w_full()
                    .min_h(dp(layout.card_min_h_dp))
                    .items_center()
                    .justify_center()
                    .gap(dp(8.))
                    .p(dp(12.))
                    .named(self.t("style.pack.addPackTileTitle"))
                    .cursor_pointer()
                    .rounded(radius::inner(radius::CARD, 8.))
                    .border_1()
                    .border_color(p.line_strong())
                    .bg(p.surface)
                    .hover(move |d| d.bg(p.hover))
                    .active(move |d| d.bg(p.pressed_bg()))
                    .child(
                        row()
                            .size(dp(44.))
                            .rounded(radius::inner(radius::XL, 12.))
                            .justify_center()
                            .child(icon("plus", 22., p.text)),
                    )
                    .child(
                        label(self.t("style.pack.addPackTileTitle"), 14., p.text)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        paragraph(self.t("style.pack.addPackTileHint"), 12., p.muted)
                            .max_w(dp(220.))
                            .text_center(),
                    )
                    .when_else(
                        self.packs.creating,
                        |d| d.opacity(0.6).cursor_default(),
                        |d| d.on_press(self.click(cx, |s, w, cx| s.edit_style(None, w, cx))),
                    ),
            );
        col().size_full().gap(dp(24.)).child(toolbar).child(
            col().overflow_hidden().flex_1().child(header).child(
                OverlayScroll::new(
                    "packs",
                    p,
                    col()
                        .p(dp(8.))
                        .pr(dp(space::SECTION + 8.))
                        .child(inspect(grid.flex_shrink_0())),
                )
                .flex_1(),
            ),
        )
    }

    fn style_icon(&self, pack: &StylePack, cx: &Context<Self>) -> Div {
        let glyph = match pack.base_mode {
            PolishMode::Raw => "mic",
            PolishMode::Light => "feather",
            PolishMode::Structured => "layout",
            PolishMode::Formal => "doc",
        };
        let p = self.p;
        let key = pack.id.clone();
        let reset = key.clone();
        let upload = self.lang.fmt(
            "style.pack.uploadIcon",
            &[("name", self.style_label(pack).to_string())],
        );
        let img_url = self.packs.icons.get(&key);
        let button = p
            .control(card_id(pack, "icon"))
            .named(upload.clone())
            .size(dp(40.))
            .rounded(radius::inner(radius::XL, 12.))
            .bg(p.surface)
            .relative()
            .when_else(
                img_url.is_some(),
                |d| d.child(img(img_url.unwrap().clone()).size(dp(24.))),
                |d| d.child(icon(glyph, 21., p.ink)),
            )
            .hover_label(upload)
            .on_press(self.click(cx, move |s, _, cx| s.pick_style_icon(key.clone(), cx)));
        row()
            .flex_shrink_0()
            .relative()
            .child(button)
            .when(pack.icon_path.is_some(), |d| {
                d.child(
                    p.tool(
                        card_id(pack, "reset-icon"),
                        "close",
                        self.t("style.pack.resetIcon"),
                    )
                    .absolute()
                    .right(dp(-5.))
                    .top(dp(-5.))
                    .size(dp(18.))
                    .rounded_full()
                    .bg(p.bg)
                    .on_press(self.click(cx, move |s, _, cx| s.save_icon(reset.clone(), None, cx))),
                )
            })
    }
}

struct ExpandClipState {
    full: std::rc::Rc<std::cell::Cell<Pixels>>,
    height: crate::motion::Scalar,
}

type OverflowCallback = std::rc::Rc<dyn Fn(bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
struct ExpandClip {
    id: ElementId,
    expanded: bool,
    collapsed_dp: f32,
    content: Div,
    on_overflow: OverflowCallback,
}

impl RenderOnce for ExpandClip {
    fn render(self, w: &mut Window, _: &mut App) -> impl IntoElement {
        let Self {
            id,
            expanded,
            collapsed_dp,
            content,
            on_overflow,
        } = self;
        let collapsed_px = dp(collapsed_dp).to_pixels(w.rem_size());
        w.with_global_id(id, |gid, w| {
            w.with_element_state(gid, |prior: Option<ExpandClipState>, w| {
                let mut state = prior.unwrap_or_else(|| ExpandClipState {
                    full: std::rc::Rc::new(std::cell::Cell::new(collapsed_px)),
                    height: crate::motion::Scalar::at(if expanded { 1. } else { 0. }),
                });
                let cfg = crate::motion::config();
                let fraction = state.height.value(
                    expanded as u8 as f32,
                    if expanded {
                        cfg.accordion_duration_ms
                    } else {
                        cfg.accordion_collapse_ms()
                    },
                    crate::motion::EASE_IN_OUT,
                    w,
                );
                let full_cell = state.full.clone();
                let measured = full_cell.get();
                let mut clip = col().w_full().overflow_hidden();
                if fraction <= 0. {
                    clip = clip.h(collapsed_px);
                } else if fraction < 1. {
                    let target_h = measured.max(collapsed_px);
                    clip = clip.h(collapsed_px + (target_h - collapsed_px) * fraction);
                }
                let el = clip
                    .child(content)
                    .on_children_prepainted(move |bounds, w, cx| {
                        let Some(line) = bounds.first() else {
                            return;
                        };
                        full_cell.set(line.size.height);
                        let long = line.size.height > w.rem_size() * (collapsed_dp / 16.) + px(1.);
                        on_overflow(long, w, cx);
                    });
                (el, state)
            })
        })
    }
}

impl Workspace {
    fn card_description(&self, pack: &StylePack, cx: &Context<Self>) -> Div {
        let mut text = self.style_description(pack);
        if text.is_empty() {
            text = self.style_label(pack);
        }
        let key = pack.id.clone();
        let overflow = self.packs.overflow.contains(&key);
        let expanded = self.packs.expanded.contains(&key);
        let view = cx.weak_entity();
        let measure = key.clone();
        let p = self.p;
        let text = p
            .body(text, 12.5, p.secondary)
            .line_height(dp(20.))
            .flex_shrink_0();
        let clipped = ExpandClip {
            id: card_id(pack, "clip"),
            expanded,
            collapsed_dp: 60.,
            content: text,
            on_overflow: std::rc::Rc::new(move |long, w, cx| {
                if long != overflow {
                    let view = view.clone();
                    let key = measure.clone();
                    w.defer(cx, move |_, cx| {
                        let _ = view.update(cx, |s, cx| {
                            if long {
                                s.packs.overflow.insert(key);
                            } else {
                                s.packs.overflow.remove(&key);
                                s.packs.expanded.remove(&key);
                            }
                            cx.notify();
                        });
                    });
                }
            }),
        };
        col()
            .w_full()
            .items_start()
            .child(clipped)
            .child(row().h(dp(24.)).flex_shrink_0().when(overflow, |d| {
                let title = self.t(if expanded {
                    "uiRefinement.collapse"
                } else {
                    "uiRefinement.expand"
                });
                d.child(
                    p.control(card_id(pack, "expand"))
                        .disclosure(title.clone(), expanded)
                        .h(dp(24.))
                        .text_size(dp(12.))
                        .text_color(p.blue)
                        .child(title)
                        .child(crate::motion::chevron(
                            card_id(pack, "expand-chev"),
                            "chevDown",
                            12.,
                            p.blue,
                            expanded,
                            0.5,
                        ))
                        .on_press(self.click(cx, move |s, _, cx| {
                            if !s.packs.expanded.remove(&key) {
                                s.packs.expanded.insert(key.clone());
                            }
                            cx.notify();
                        })),
                )
            }))
    }

    fn style_card(
        &self,
        pack: &StylePack,
        layout: StyleGridLayout,
        activate_width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.p;
        let name = self.style_label(pack);
        let selection = self.packs.selection;
        let active = if selection {
            pack.id == self.prefs.selection_polish_style_pack_id
        } else {
            pack.id == self.prefs.active_style_pack_id
        };
        let builtin = pack.kind == StylePackKind::Builtin;
        let pill = |title: SharedString| {
            p.tabular(
                row()
                    .min_w_0()
                    .max_w_full()
                    .h(dp(24.))
                    .px(dp(8.))
                    .rounded_full()
                    .bg(p.surface)
                    .text_color(p.secondary)
                    .overflow_hidden()
                    .child(
                        crate::access::text(div(), &title, false)
                            .min_w_0()
                            .truncate()
                            .text_size(dp(11.))
                            .line_height(dp(15.))
                            .hover_if_truncated(p, 11., FontWeight::NORMAL, title.clone())
                            .child(title),
                    ),
            )
        };
        let by = normalized_origin_author(
            pack.origin_author_login.as_deref(),
            &self.prefs.marketplace_dev_login,
        );
        let title_row = row()
            .w_full()
            .min_w_0()
            .min_h(dp(STYLE_CARD_ICON_DP))
            .gap(dp(STYLE_CARD_HEADER_GAP_DP))
            .child(
                crate::access::text(div(), &name, false)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(dp(15.))
                    .line_height(dp(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.ink)
                    .hover_if_truncated(p, 15., FontWeight::SEMIBOLD, name.clone())
                    .child(name.clone()),
            )
            .child(self.style_icon(pack, cx));
        let status_row = row()
            .w_full()
            .min_w_0()
            .min_h(dp(24.))
            .gap(dp(6.))
            .flex_wrap()
            .child(pill(self.t(if builtin {
                "style.pack.builtin"
            } else {
                "style.pack.imported"
            })))
            .when(active, |d| {
                d.child(
                    row()
                        .min_w_0()
                        .max_w_full()
                        .gap(dp(4.))
                        .child(icon("check", 14., p.blue))
                        .child(pill(self.t("style.pack.current"))),
                )
            });
        let origin_row = layout.reserve_origin_slot.then(|| {
            let slot = row()
                .w_full()
                .min_w_0()
                .h(dp(STYLE_CARD_ORIGIN_SLOT_DP))
                .flex_shrink_0();
            if let Some(login) = by {
                let badge_text = self
                    .lang
                    .fmt("style.pack.derivativeBadge", &[("login", login.into())]);
                slot.child(
                    row()
                        .min_w_0()
                        .max_w_full()
                        .h(dp(STYLE_CARD_ORIGIN_SLOT_DP))
                        .gap(dp(4.))
                        .pl(dp(4.))
                        .pr(dp(8.))
                        .rounded_full()
                        .bg(p.green.opacity(0.12))
                        .overflow_hidden()
                        .child(self.github_avatar(login, 16.))
                        .child(
                            crate::access::text(div(), &badge_text, false)
                                .min_w_0()
                                .truncate()
                                .text_size(dp(12.))
                                .line_height(dp(16.))
                                .text_color(p.green)
                                .hover_if_truncated(p, 12., FontWeight::NORMAL, badge_text.clone())
                                .child(badge_text),
                        ),
                )
            } else {
                slot
            }
        });
        let header = col()
            .w_full()
            .min_w_0()
            .gap(dp(STYLE_CARD_ORIGIN_GAP_DP))
            .mb(dp(8.))
            .child(title_row)
            .child(status_row)
            .children(origin_row);
        let mode = if selection {
            self.t("style.pack.writtenPolish")
        } else {
            self.lang.mode(pack.base_mode)
        };
        let extra = pack
            .tags
            .iter()
            .map(|tag| {
                if shipped_intent(pack) && INTENT.tags.first() == Some(tag) {
                    return self.t("desktop.intentTag");
                }
                let key = DEFAULTS["tags"][mode_key(pack.base_mode)][tag.as_str()].as_str();
                key.filter(|_| original(pack))
                    .map_or_else(|| SharedString::from(tag.clone()), |key| self.t(key))
            })
            .find(|tag| tag != &name && tag != &mode && !tag.is_empty());
        let tag = |text| pill(text).text_color(p.text).bg(p.ink.opacity(0.06));
        let tags = row()
            .flex_wrap()
            .gap(dp(8.))
            .mb(dp(12.))
            .min_h(dp(24.))
            .child(tag(mode))
            .children(extra.map(tag));
        let activate = pack.id.clone();
        let export = activate.clone();
        let edit = activate.clone();
        let activation = self.t(if selection {
            "style.pack.useForSelection"
        } else {
            "style.pack.activate"
        });
        let blocked = self.packs.activating;
        let card_btn_radius = radius::inner(radius::XL, 12.);
        let action = if blocked {
            p.disabled_primary(card_id(pack, "activate"), activation)
        } else {
            p.primary(card_id(pack, "activate"), activation)
                .on_press(self.click(cx, move |s, _, cx| s.activate_style(activate.clone(), cx)))
        }
        .rounded(card_btn_radius)
        .h(dp(STYLE_CARD_ACTION_H_DP))
        .px(dp(12.))
        .w(dp(activate_width.ceil()));
        let archive = self.t("style.pack.exportShort");
        let edit_title = self.t("style.pack.edit");
        let actions = row()
            .flex_wrap()
            .gap(dp(8.))
            .when(!active, |d| d.child(action))
            .child(
                p.control(card_id(pack, "export"))
                    .named(archive.clone())
                    .h(dp(27.))
                    .px(dp(12.))
                    .rounded(card_btn_radius)
                    .child(icon("archive", 14., p.text))
                    .child(archive)
                    .on_press(self.click(cx, move |s, _, cx| s.export_style(&export, cx))),
            )
            .child(
                p.control(card_id(pack, "edit"))
                    .named(edit_title.clone())
                    .h(dp(27.))
                    .px(dp(12.))
                    .rounded(card_btn_radius)
                    .child(icon("pencil", 14., p.text))
                    .child(edit_title)
                    .when_else(
                        builtin,
                        |d| d.opacity(0.55).cursor_default(),
                        |d| {
                            d.on_press(self.click(cx, move |s, w, cx| {
                                if let Some(pack) =
                                    s.styles.iter().find(|item| item.id == edit).cloned()
                                {
                                    s.edit_style(Some(pack), w, cx);
                                }
                            }))
                        },
                    ),
            )
            .when(!builtin, |d| {
                let hint = self.t("style.pack.deleteImported");
                d.child(
                    self.style_delete_trigger(
                        "card",
                        pack,
                        p.control(card_id(pack, "delete"))
                            .named(hint.clone())
                            .size(dp(27.))
                            .rounded(card_btn_radius)
                            .child(icon("trash", 14., p.red))
                            .hover_label(hint),
                        cx,
                    ),
                )
            });
        let footer = col()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .pt(dp(8.))
            .child(tags)
            .child(
                col()
                    .w_full()
                    .min_w_0()
                    .min_h(dp(layout.actions_min_h_dp))
                    .flex_shrink_0()
                    .justify_start()
                    .child(actions),
            );
        col()
            .w_full()
            .p(dp(12.))
            .rounded(radius::inner(radius::CARD, 8.))
            .min_h(dp(layout.card_min_h_dp))
            .justify_between()
            .bg(if active || self.style_editor_pack_id() == Some(&pack.id) {
                p.subtle
            } else {
                p.card
            })
            .child(
                col()
                    .w_full()
                    .min_w_0()
                    .child(header)
                    .child(self.card_description(pack, cx)),
            )
            .child(footer)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        STYLE_CARD_ACTION_GAP_DP, STYLE_CARD_ACTION_H_DP, STYLE_CARD_HEADER_GAP_DP,
        STYLE_CARD_ICON_DP, STYLE_CARD_MIN_H_DP, STYLE_CARD_ORIGIN_GAP_DP,
        STYLE_CARD_ORIGIN_SLOT_DP, normalized_origin_author, style_action_row_width_dp,
        style_card_inner_width_dp, style_grid_layout,
    };

    #[test]
    fn style_grid_uses_two_columns_at_1200_and_reserves_three_col_slots_above_breakpoint() {
        let single_row_w = style_action_row_width_dp(78., 86., 70., false);
        let at_1200 = style_grid_layout(1200., false, true, single_row_w);
        assert_eq!(at_1200.columns, 2);
        assert_eq!(at_1200.actions_min_h_dp, STYLE_CARD_ACTION_H_DP);

        let at_1200_scaled = style_grid_layout(1200. / 1.1, false, true, single_row_w);
        assert_eq!(at_1200_scaled.columns, 2);
        assert_eq!(at_1200_scaled.actions_min_h_dp, STYLE_CARD_ACTION_H_DP);

        let viewport_dp = 1224.;
        let inner_w = style_card_inner_width_dp(viewport_dp, 3);
        let title_slot_w = inner_w - STYLE_CARD_ICON_DP - STYLE_CARD_HEADER_GAP_DP;
        assert!(
            title_slot_w > 200.,
            "dedicated title slot collapsed: {title_slot_w}"
        );

        let wide_actions = style_action_row_width_dp(110., 100., 90., true);
        let layout = style_grid_layout(viewport_dp, false, true, wide_actions);
        assert_eq!(layout.columns, 3);
        assert!(layout.reserve_origin_slot);
        assert_eq!(
            layout.actions_min_h_dp,
            STYLE_CARD_ACTION_H_DP * 2. + STYLE_CARD_ACTION_GAP_DP
        );
        assert_eq!(
            layout.card_min_h_dp,
            STYLE_CARD_MIN_H_DP
                + STYLE_CARD_ORIGIN_SLOT_DP
                + STYLE_CARD_ORIGIN_GAP_DP
                + STYLE_CARD_ACTION_H_DP
                + STYLE_CARD_ACTION_GAP_DP
        );
    }

    #[test]
    fn style_grid_avoids_extra_reserved_height_when_wide_single_row_or_stacked() {
        let single_row_w = style_action_row_width_dp(78., 86., 70., true);
        let wide = style_grid_layout(1440., false, false, single_row_w);
        assert_eq!(wide.columns, 3);
        assert!(!wide.reserve_origin_slot);
        assert_eq!(wide.actions_min_h_dp, STYLE_CARD_ACTION_H_DP);
        assert_eq!(wide.card_min_h_dp, STYLE_CARD_MIN_H_DP);

        let mixed = style_grid_layout(1024., false, true, single_row_w);
        assert_eq!(mixed.columns, 2);
        assert!(mixed.reserve_origin_slot);
        assert_eq!(mixed.actions_min_h_dp, STYLE_CARD_ACTION_H_DP);

        let stacked = style_grid_layout(640., false, false, single_row_w);
        assert_eq!(stacked.columns, 1);
        assert_eq!(stacked.actions_min_h_dp, STYLE_CARD_ACTION_H_DP);
        assert_eq!(stacked.card_min_h_dp, STYLE_CARD_MIN_H_DP);

        let narrow = style_grid_layout(760., false, false, single_row_w);
        assert_eq!(narrow.columns, 1);
        assert_eq!(narrow.actions_min_h_dp, STYLE_CARD_ACTION_H_DP);

        let narrow_wrapped = style_grid_layout(920., false, false, single_row_w);
        assert_eq!(narrow_wrapped.columns, 2);
        assert_eq!(
            narrow_wrapped.actions_min_h_dp,
            STYLE_CARD_ACTION_H_DP * 2. + STYLE_CARD_ACTION_GAP_DP
        );
    }

    #[test]
    fn selection_count_excludes_only_the_separate_raw_entry() {
        let mut packs = openless_core::builtin_style_packs();
        assert_eq!(super::selectable_pack_count(&packs, false), 5);
        assert_eq!(super::selectable_pack_count(&packs, true), 4);
        packs.retain(|item| item.id != "builtin.raw");
        assert_eq!(super::selectable_pack_count(&packs, true), 4);
    }

    #[test]
    fn origin_author_normalization_handles_whitespace_and_self_login() {
        assert_eq!(normalized_origin_author(None, "dev"), None);
        assert_eq!(normalized_origin_author(Some("   "), "dev"), None);
        assert_eq!(normalized_origin_author(Some(" dev "), "dev"), None);
        assert_eq!(
            normalized_origin_author(Some(" octocat "), "dev"),
            Some("octocat")
        );
    }

    #[test]
    fn action_row_width_accounts_for_optional_delete_button() {
        let builtin = style_action_row_width_dp(80., 84., 70., false);
        let imported = style_action_row_width_dp(80., 84., 70., true);
        assert_eq!(
            imported - builtin,
            STYLE_CARD_ACTION_GAP_DP + STYLE_CARD_ACTION_H_DP
        );
    }
}

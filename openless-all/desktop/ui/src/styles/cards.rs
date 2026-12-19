use super::*;

fn card_id(pack: &StylePack, action: &'static str) -> ElementId {
    ElementId::NamedChild(
        Box::new(SharedString::from(pack.id.clone()).into()),
        action.into(),
    )
}

impl Workspace {
    fn import_pack(&self, cx: &mut Context<Self>) {
        self.choose_zip_file(self.t("style.pack.importZip"), cx, |s, path, cx| {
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
                                .action(crate::notifications::NotifAction::primary(
                                    use_now.label,
                                    use_now.callback,
                                ));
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
        let p = self.p;
        let selection = self.packs.selection;
        let stacked = self.prefs.stacked_row_layout || self.size.width <= 680.;
        let columns = if stacked {
            1
        } else if self.size.width <= 1080. {
            2
        } else {
            3
        };
        let raw = self.styles.iter().find(|s| s.id == "builtin.raw");
        let mut packs = self
            .styles
            .iter()
            .filter(|s| s.id != "builtin.raw")
            .collect::<Vec<_>>();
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
        let toolbar = row()
            .flex_shrink_0()
            .gap(dp(8.))
            .items_start()
            .when(stacked, |d| d.flex_col())
            .child(p.heading(
                self.t("style.pack.kicker"),
                self.t("style.pack.title"),
                self.t("style.pack.desc"),
            ))
            .child(
                p.morph(
                    "import-pack-morph",
                    p.solid("import", p.accent())
                        .named(import_name)
                        .rounded(radius::md())
                        .when(!stacked, |d| d.mt(dp(40.)))
                        .when_else(
                            self.packs.importing,
                            |d| d.opacity(0.55).cursor_default(),
                            |d| d.on_press(self.click(cx, |s, _, cx| s.import_pack(cx))),
                        ),
                    import_label,
                    white(),
                )
                .height(40.)
                .pad_x(20.)
                .font_size(14.)
                .leading("archive", 15., white())
                .busy(self.packs.importing),
            );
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
            .p(dp(if stacked { 14. } else { 18. }))
            .border_b_1()
            .border_color(p.line)
            .child(
                row()
                    .gap(dp(12.))
                    .flex_1()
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
                        let mut title = self.style_label(pack);
                        if pack.active {
                            title = format!("{title} ·{}", self.t("style.pack.active")).into();
                        }
                        let raw_shell = p
                            .control("raw")
                            .named(title.clone())
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.line_strong())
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
                                .border_inset(2.),
                        )
                    }),
            )
            .child(
                row()
                    .gap(dp(8.))
                    .flex_none()
                    .when(stacked, |d| d.w_full().flex_wrap())
                    .child(modes)
                    .child(
                        p.numeric_badge(
                            self.lang.count("style.pack.listCount", self.styles.len()),
                            58.,
                        )
                        .bg(p.surface)
                        .text_color(p.secondary)
                        .rounded_full()
                        .px(dp(12.))
                        .text_size(dp(12.)),
                    ),
            );
        let elapsed = self.changed.elapsed().as_secs_f32() * 1000.;
        let grid = div()
            .grid()
            .grid_cols(columns)
            .w_full()
            .gap(dp(16.))
            .children(packs.into_iter().enumerate().map(|(i, pack)| {
                let cell = self.style_card(pack, cx);
                crate::motion::stagger(i, elapsed, w, cell)
            }))
            .child(
                col()
                    .id("new-pack")
                    .w_full()
                    .h_full()
                    .min_h(dp(236.))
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
                    .active(move |d| d.bg(p.active))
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
            p.card()
                .p_0()
                .overflow_hidden()
                .flex_1()
                .child(header)
                .child(
                    div()
                        .id("packs")
                        .flex_1()
                        .min_h_0()
                        .p(dp(8.))
                        .overflow_y_scroll()
                        .child(grid),
                ),
        )
    }

    pub(super) fn style_artwork(&self, pack: &StylePack) -> AnyElement {
        if let Some(image) = self.packs.icons.get(&pack.id) {
            return img(image.clone()).size(dp(24.)).into_any_element();
        }
        let glyph = match pack.base_mode {
            PolishMode::Raw => "mic",
            PolishMode::Light => "feather",
            PolishMode::Structured => "layout",
            PolishMode::Formal => "doc",
        };
        icon(glyph, 21., self.p.ink).into_any_element()
    }

    fn style_icon(&self, pack: &StylePack, cx: &Context<Self>) -> Div {
        let p = self.p;
        let key = pack.id.clone();
        let reset = key.clone();
        let upload = self.lang.fmt(
            "style.pack.uploadIcon",
            &[("name", self.style_label(pack).to_string())],
        );
        let button = p
            .control(card_id(pack, "icon"))
            .named(upload.clone())
            .size(dp(40.))
            .rounded(radius::inner(radius::XL, 12.))
            .border_1()
            .border_color(p.line_strong())
            .bg(p.surface)
            .relative()
            .child(self.style_artwork(pack))
            .child(
                row()
                    .absolute()
                    .right(dp(-3.))
                    .bottom(dp(-3.))
                    .size(dp(16.))
                    .rounded_full()
                    .bg(p.bg)
                    .border_1()
                    .border_color(p.line_strong())
                    .justify_center()
                    .child(icon("pencil", 9., p.text)),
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

#[derive(IntoElement)]
struct ExpandClip {
    id: ElementId,
    expanded: bool,
    collapsed_dp: f32,
    content: Div,
    on_overflow: std::rc::Rc<dyn Fn(bool, &mut Window, &mut App)>,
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
                let el = clip.child(content).on_children_prepainted(move |bounds, w, cx| {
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

    fn style_card(&self, pack: &StylePack, cx: &Context<Self>) -> Div {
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
            p.badge(title)
                .text_color(p.secondary)
                .bg(p.surface)
                .rounded_full()
                .px(dp(8.))
                .h(dp(24.))
                .flex_shrink_0()
                .max_w_full()
                .overflow_hidden()
        };
        let by = pack.origin_author_login.as_deref().filter(|author| {
            !author.is_empty() && *author != self.prefs.marketplace_dev_login.trim()
        });
        let title = row()
            .w_full()
            .min_w_0()
            .h(dp(24.))
            .gap(dp(6.))
            .child(
                label(name.clone(), 15., p.ink)
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(pill(self.t(if builtin {
                "style.pack.builtin"
            } else {
                "style.pack.imported"
            })))
            .when_some(by, |d, login| {
                d.child(
                    row()
                        .gap(dp(4.))
                        .pl(dp(4.))
                        .pr(dp(8.))
                        .h(dp(24.))
                        .rounded_full()
                        .bg(p.green.opacity(0.12))
                        .flex_shrink_0()
                        .max_w(dp(132.))
                        .overflow_hidden()
                        .child(self.github_avatar(login, 16.))
                        .child(
                            label(
                                self.lang
                                    .fmt("style.pack.derivativeBadge", &[("login", login.into())]),
                                12.,
                                p.green,
                            )
                            .min_w_0()
                            .truncate(),
                        ),
                )
            })
            .when(active, |d| {
                d.child(
                    row()
                        .flex_shrink_0()
                        .gap(dp(4.))
                        .child(icon("check", 14., p.blue))
                        .child(pill(self.t("style.pack.current"))),
                )
            });
        let header = row()
            .items_start()
            .gap(dp(10.))
            .mb(dp(10.))
            .child(
                col()
                    .flex_1()
                    .gap(dp(8.))
                    .child(title)
                    .child(self.card_description(pack, cx)),
            )
            .child(self.style_icon(pack, cx));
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
        let remove = activate.clone();
        let activation = self.t(if active {
            "style.pack.current"
        } else if selection {
            "style.pack.useForSelection"
        } else {
            "style.pack.activate"
        });
        let blocked = active || self.packs.activating;
        let action_fg = if active { p.text } else { white() };
        let card_btn_radius = radius::inner(radius::XL, 12.);
        let action_shell = if active {
            p.control(card_id(pack, "activate"))
                .rounded(card_btn_radius)
                .bg(p.ink.opacity(0.08))
                .border_1()
                .border_color(p.line)
        } else {
            p.solid(card_id(pack, "activate"), p.accent())
                .rounded(card_btn_radius)
                .border_1()
                .border_color(transparent_black())
        }
        .named(activation.clone())
        .when_else(
            blocked,
            |d| d.opacity(0.58).cursor_default(),
            |d| {
                d.on_press(
                    self.click(cx, move |s, _, cx| s.activate_style(activate.clone(), cx)),
                )
            },
        );
        let action = p
            .morph(card_id(pack, "activate"), action_shell, activation, action_fg)
            .height(27.)
            .pad_x(12.)
            .border_inset(2.);
        let archive = self.t("style.pack.exportShort");
        let edit_title = self.t("style.pack.edit");
        let actions = row()
            .flex_wrap()
            .gap(dp(8.))
            .child(action)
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
                    p.control(card_id(pack, "delete"))
                        .named(hint.clone())
                        .size(dp(27.))
                        .rounded(card_btn_radius)
                        .child(icon("trash", 14., p.red))
                        .hover_label(hint)
                        .on_press(self.click(cx, move |s, w, cx| s.remove_style(&remove, w, cx))),
                )
            });
        col()
            .w_full()
            .p(dp(12.))
            .rounded(radius::inner(radius::CARD, 8.))
            .min_h(dp(236.))
            .justify_between()
            .bg(if active { p.subtle } else { p.bg })
            // No `h_full`: the grid still stretches every card to the tallest
            // row, but the card must size itself from its own content too. With
            // a percentage height the expanded description only overflowed the
            // box (the row height came from other cards), which pushed the
            // activate/export/edit/delete row below the card and out of view.
            .child(col().w_full().min_w_0().child(header).child(tags))
            .child(crate::motion::Disclosure {
                id: card_id(pack, "actions-slot"),
                body: Some(actions.flex_shrink_0()),
            })
    }
}

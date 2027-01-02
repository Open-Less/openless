use super::*;

struct Stage {
    size: [f32; 2],
    scale: f32,
    regions: Vec<[f32; 4]>,
    controls: Vec<Control>,
}
impl Stage {
    fn new(scale: f32) -> Self {
        Self {
            scale,
            size: [460. * scale.max(1.), 172. * scale.max(1.)],
            regions: vec![],
            controls: vec![],
        }
    }
    fn place(&mut self, item: Control, size: [f32; 2], bottom: f32, receives_input: bool) {
        let [w, h] = size;
        let x = (self.size[0] / self.scale - w) / 2.;
        if receives_input {
            self.regions.push([
                x * self.scale,
                self.size[1] - (bottom + h) * self.scale,
                w * self.scale,
                h * self.scale,
            ])
        }
        self.controls.push(
            item.size(w, h)
                .style(|l| l.position = Some([None, None, Some(bottom), Some(x)])),
        );
    }
    fn finish(self, u: &Ui) -> Overlay {
        let mut scene = u.scene(u.col(self.controls).grow().gap(0.));
        scene.scale = openless_desktop_ui_kit::Scale::new(self.scale);
        Overlay {
            scene,
            size: self.size,
            input_regions: self.regions,
            focusable: false,
        }
    }
}

fn rounded(control: Control, u: &Ui, r: f32) -> Control {
    control.fill(u.p.background).round(r).style(|l| {
        l.border_color = Some(if u.theme == Theme::Dark {
            0x3f3f46
        } else {
            0xd4d4d8
        })
    })
}

impl Desktop {
    fn badge_hover(&mut self, entered: bool) {
        if entered {
            self.overlay.show_style = true;
            self.overlay.hide_at = None;
        } else {
            // Leave time to cross the noninteractive gap between the pill and badge.
            self.overlay.hide_at =
                Some(MonotonicTick(self.env.uptime.0.saturating_add(480_000_000)));
        }
    }
    fn pill(&self, u: &Ui, session: Option<SessionId>) -> Control {
        let dark = u.theme == Theme::Dark;
        let action = |confirm: bool| {
            let (id, name, icon, size) = if confirm {
                ("stop-dictation", "settings.shortcuts.confirm", "check", 17.)
            } else {
                ("cancel-dictation", "common.cancel", "close", 15.)
            };
            let ink = if confirm {
                0xffffff
            } else if dark {
                0xd4d4d8
            } else {
                0x525d6e
            };
            let (bg, hover, pressed) = match (confirm, dark) {
                (true, false) => (0x2563eb, 0x1d4ed8, 0x1e40af),
                (true, true) => (0x3b82f6, 0x60a5fa, 0x2563eb),
                (false, false) => (0xebedf0, 0xd8dde5, 0xc5ccd6),
                (false, true) => (0x343438, 0x45454a, 0x55555c),
            };
            let glyph = u.glyph(icon, size, ink);
            let button = if let Some(session) = session {
                u.tap(
                    id,
                    u.t(name),
                    Kind::ActionGroup(Axis::Row, vec![glyph]),
                    move |d| {
                        d.command(Command::Dictation(if confirm {
                            DictationCommand::Stop(session)
                        } else {
                            DictationCommand::Cancel(session)
                        }))
                    },
                )
            } else {
                u.row(vec![glyph])
            };
            button
                .size(24., 24.)
                .round(12.)
                .align(Align::Center)
                .justify(Justify::Center)
                .fill(bg)
                .style(|l| {
                    l.hover = Some(hover);
                    l.pressed = Some(pressed)
                })
        };
        let values = if session.is_some() {
            let levels = &self.overlay.signal.levels;
            let mut history = vec![0; 11usize.saturating_sub(levels.len())];
            history.extend_from_slice(levels);
            history
        } else {
            let mut sample = vec![80, 230, 400, 250, 610, 790, 840, 470, 350, 225, 190];
            if !u.env.reduce_motion {
                sample.rotate_left(((u.env.uptime.0 / 130_000_000) % 11) as usize)
            }
            sample
        };
        let signal = u
            .passive(
                u.t("settings.recording.microphoneLabel"),
                Kind::Meter(values),
            )
            .size(40., 18.)
            .style(|l| l.tint = Some(if dark { u.p.blue } else { 0x1d4ed8 }));
        let children = vec![action(false), signal, action(true)];
        if session.is_none() {
            return rounded(
                u.row(children)
                    .justify(Justify::Between)
                    .pad(0., 3.)
                    .gap(0.),
                u,
                16.,
            );
        }
        let body = u
            .live(
                "record-pill",
                "",
                Kind::Group(Axis::Row, children),
                |d, event| {
                    if let Intent::Hover(_, over) = event {
                        d.badge_hover(over)
                    }
                },
            )
            .align(Align::Center)
            .justify(Justify::Between)
            .pad(0., 3.)
            .gap(0.)
            .style(|l| l.hover_input = true);
        rounded(body, u, 16.)
    }
    pub(crate) fn capsule_sample(&self, u: &Ui) -> Control {
        u.tap(
            "preview-capsule",
            u.t("desktop.capsulePreview"),
            Kind::ActionGroup(Axis::Column, vec![self.pill(u, None).size(116., 32.)]),
            |d| d.toggle_capsule_preview(),
        )
        .size(116., 32.)
        .tooltip(u.t("desktop.capsulePreview"))
    }
    fn badge(&self, u: &Ui, title: &str, language: bool, visible: bool) -> Control {
        let label = if language {
            "capsule.translateTo"
        } else {
            "capsule.styleStatus"
        };
        let body = vec![
            u.glyph(if language { "translate" } else { "style" }, 13., u.p.text),
            u.text(title, 12., Weight::Medium, u.p.text).grow().lines(1),
            u.glyph("chevDown", 11., u.p.secondary),
        ];
        let action = u
            .live(
                label,
                u.t(label),
                Kind::ActionGroup(Axis::Row, body),
                move |d, event| match event {
                    Intent::Hover(_, inside) => d.badge_hover(inside),
                    Intent::Activate(_) => {
                        d.overlay.language_picker = language;
                        d.overlay.picker = true
                    }
                    _ => {}
                },
            )
            .height(28.)
            .pad(0., 10.)
            .align(Align::Center)
            .gap(5.)
            .style(|l| {
                l.hover = Some(u.p.subtle);
                l.opacity = if visible { 1. } else { 0. };
                l.hover_input = visible;
            });
        rounded(action, u, 14.)
    }
    fn capsule_picker(&self, u: &Ui, session: SessionId, target: &DictationTarget) -> Control {
        let mut rows = vec![];
        let mut option = |index: usize, label: String, to: DictationTarget| {
            let active = &to == target;
            let mut row = vec![
                u.text(
                    &label,
                    12.,
                    Weight::Medium,
                    if active { u.p.blue } else { u.p.ink },
                )
                .lines(1)
                .grow(),
            ];
            if active {
                row.push(u.glyph("check", 12., u.p.blue))
            }
            rows.push(
                u.tap(
                    ("retarget", index),
                    label,
                    Kind::ActionGroup(Axis::Row, row),
                    move |d| d.retarget(session, to.clone()),
                )
                .height(29.)
                .align(Align::Center)
                .pad(0., 9.)
                .gap(5.)
                .round(8.)
                .style(|l| {
                    l.background = active.then_some(u.p.subtle);
                    l.hover = Some(u.p.hover);
                }),
            );
        };
        if self.overlay.language_picker {
            for (index, (translate_to, label)) in u
                .language_choices("translation.target.disabled")
                .into_iter()
                .enumerate()
            {
                option(
                    index,
                    label,
                    DictationTarget {
                        style: target.style.clone(),
                        translate_to,
                    },
                );
            }
        } else {
            let styles = [
                (StyleTarget::Automatic, u.t("appStyles.useCurrent")),
                (
                    StyleTarget::SkipAutomatic,
                    u.t("settings.shortcuts.skipAutoStyle"),
                ),
            ];
            for (index, (style, label)) in styles
                .into_iter()
                .chain(
                    self.library
                        .iter()
                        .flat_map(|lib| &lib.styles)
                        .map(|s| (StyleTarget::Selected(s.id), s.document.name.clone())),
                )
                .enumerate()
            {
                option(
                    index,
                    label,
                    DictationTarget {
                        style,
                        translate_to: target.translate_to.clone(),
                    },
                );
            }
            rows.push(
                u.button("capsule.translateTo", Button::Ghost, |d| {
                    d.overlay.language_picker = true
                })
                .height(29.),
            );
        }
        rounded(
            u.col(vec![u.col(rows).gap(0.).scroll("capsule-options")])
                .pad(12.5, 4.)
                .gap(0.)
                .style(|l| {
                    l.grow = false;
                    l.clip = true;
                    l.shadow = true
                }),
            u,
            14.,
        )
    }
    fn capsule_indicators(
        &self,
        u: &Ui,
        session: SessionId,
        target: &DictationTarget,
        stage: &mut Stage,
    ) {
        let settings = &self.preferences().unwrap().settings.desktop;
        let caption = self
            .overlay
            .signal
            .segments
            .values()
            .map(String::as_str)
            .collect::<String>();
        let transcript = settings.capsule_transcript_enabled && !caption.is_empty();
        if transcript {
            let rail = u
                .passive(
                    caption,
                    Kind::TranscriptRail {
                        font_size: f32::from(settings.capsule_transcript_font_size),
                    },
                )
                .style(|l| l.tint = Some(u.p.ink));
            stage.place(rail, [stage.size[0] / stage.scale, 52.], 72., false);
        }
        let y = if transcript { 132. } else { 72. };
        let automatic = target.style == StyleTarget::Automatic;
        let show = !automatic || self.overlay.show_style;
        let style = match &target.style {
            StyleTarget::Selected(id) => self
                .library
                .as_ref()
                .and_then(|l| l.styles.iter().find(|s| s.id == *id))
                .map(|s| s.document.name.clone()),
            _ => None,
        }
        .unwrap_or_else(|| u.t("capsule.styleStatus"));
        let mut badges = vec![];
        if show {
            badges.push((self.badge(u, &style, false, true), 144.))
        }
        if let Some(language) = &target.translate_to {
            let name = u
                .env
                .languages
                .iter()
                .find(|(tag, _)| tag == language)
                .map_or(&language.0, |(_, name)| name);
            badges.push((self.badge(u, name, true, true), 126.));
        }
        let activity = &self.overlay.activity;
        if activity.session == Some(session) {
            let count = activity.references.len();
            if count > 0 || activity.notice.is_some() {
                let mut parts = Vec::new();
                if count > 0 {
                    parts.push(u.t("capsule.references"));
                    if count > 1 {
                        parts.push(count.to_string())
                    }
                }
                if let Some(notice) = activity.notice {
                    parts.push(u.t(match notice {
                        MaterialNotice::TooLarge => "capsule.referenceNotice.tooLarge",
                        MaterialNotice::CaptureFailed => "capsule.referenceNotice.captureFailed",
                    }));
                }
                let caption = parts.join(" · ");
                let color = if activity.notice.is_some() {
                    u.p.red
                } else {
                    u.p.text
                };
                let materials = u
                    .row(vec![
                        u.glyph("paperclip", 13., color),
                        u.text(&caption, 12., Weight::Medium, color).lines(1),
                    ])
                    .height(28.)
                    .pad(0., 10.)
                    .gap(5.)
                    .justify(Justify::Center);
                badges.push((
                    rounded(materials, u, 14.),
                    if activity.notice.is_some() { 156. } else { 94. },
                ));
            }
            let jobs = activity.pending.iter().filter(|id| **id != session).count();
            if jobs > 0 {
                let mut message = u.t(if activity.translating {
                    "capsule.translating"
                } else {
                    "capsule.transcribing"
                });
                if jobs > 1 {
                    message.push_str(&format!(" · {jobs}"))
                }
                let rear = u
                    .row(vec![
                        u.text(message, 10., Weight::Medium, u.p.secondary).lines(1),
                    ])
                    .justify(Justify::Center)
                    .align(Align::Center);
                stage.place(
                    rounded(rear, u, 11.).fill(u.p.surface),
                    [96., 22.],
                    44.,
                    false,
                );
            }
        }
        if !show {
            let hidden = self.badge(u, &style, false, false);
            stage.place(hidden, [144., 28.], y, false);
        }
        if !badges.is_empty() {
            let width =
                badges.iter().map(|(_, width)| width).sum::<f32>() + 6. * (badges.len() - 1) as f32;
            let mut x = (stage.size[0] / stage.scale - width) * 0.5;
            let mut cells = vec![];
            for (item, area) in badges {
                if matches!(item.kind, Kind::ActionGroup(..)) {
                    stage.regions.push([
                        x * stage.scale,
                        stage.size[1] - (y + 28.) * stage.scale,
                        area * stage.scale,
                        28. * stage.scale,
                    ]);
                }
                x += area + 6.;
                cells.push(item.width(area));
            }
            stage.place(u.row(cells).gap(6.), [width, 28.], y, false);
        }
    }
    pub(crate) fn capsule(&self, u: &Ui) -> Option<Overlay> {
        let settings = &self.preferences()?.settings.desktop;
        let preview = self.preview_capsule();
        if !settings.show_capsule && !preview {
            return None;
        }
        let mut stage = Stage::new(f32::from(settings.capsule_scale_percent) / 100.);
        if let Some((key, _)) = self.overlay.feedback {
            let color = if matches!(key, "capsule.deliveryComplete" | "common.copied") {
                u.p.green
            } else {
                u.p.red
            };
            let compact = color == u.p.green;
            let width = if compact { 116. } else { 344. };
            let height = if compact
                || matches!(
                    key,
                    "desktop.insertUnconfirmed" | "desktop.inputMoved" | "desktop.insertBlocked"
                ) {
                34.
            } else {
                96.
            };
            let label = u
                .text(u.t(key), 13., Weight::Medium, color)
                .line(17.)
                .style(|l| l.max_width = Some(width - 50.));
            let message = u
                .tap(
                    "delivery",
                    u.t(key),
                    Kind::ActionGroup(
                        Axis::Row,
                        vec![
                            u.glyph(
                                if color == u.p.green { "check" } else { "info" },
                                14.,
                                color,
                            ),
                            label,
                        ],
                    ),
                    |d| {
                        d.overlay.feedback = None;
                        d.effects.push(Effect::ShowMain);
                        d.go(Route::History)
                    },
                )
                .align(Align::Center)
                .justify(Justify::Center)
                .gap(8.)
                .pad(0., 14.);
            stage.place(rounded(message, u, 17.), [width, height], 16., true);
        } else {
            match self.overlay.dictation.as_ref() {
                Some(DictationState::Listening {
                    session, target, ..
                }) => {
                    let id = *session;
                    u.dismiss(0, move |d| {
                        if d.overlay.picker {
                            d.overlay.picker = false
                        } else {
                            d.command(Command::Dictation(DictationCommand::Cancel(id)))
                        }
                    });
                    if self.overlay.picker {
                        stage.place(self.capsule_picker(u, id, target), [218., 114.], 54., true)
                    } else {
                        self.capsule_indicators(u, id, target, &mut stage)
                    }
                    stage.place(self.pill(u, Some(id)), [116., 32.], 16., true);
                }
                Some(DictationState::Processing { .. } | DictationState::Delivering { .. }) => {
                    let label = match self.overlay.dictation.as_ref()? {
                        DictationState::Processing { target, .. }
                            if target.translate_to.is_some() =>
                        {
                            "capsule.translating"
                        }
                        DictationState::Processing { .. } => "capsule.transcribing",
                        _ => "capsule.thinking",
                    };
                    let sweep = u
                        .passive(
                            "",
                            Kind::Sweep {
                                progress: ((u.env.uptime.0 % 1_420_000_000) as f32
                                    / 1_420_000_000.),
                            },
                        )
                        .style(|l| l.position = Some([Some(0.); 4]));
                    let status = u
                        .row(vec![
                            sweep,
                            u.passive("", Kind::Spinner)
                                .size(13., 13.)
                                .style(|l| l.tint = Some(u.p.blue)),
                            u.text(u.t(label), 12., Weight::Medium, u.p.blue).lines(1),
                        ])
                        .justify(Justify::Center)
                        .gap(6.)
                        .style(|l| l.clip = true);
                    stage.place(rounded(status, u, 16.), [148., 32.], 16., false)
                }
                _ if preview => stage.place(self.pill(u, None), [116., 32.], 16., false),
                _ => return None,
            }
        }
        Some(stage.finish(u))
    }
}

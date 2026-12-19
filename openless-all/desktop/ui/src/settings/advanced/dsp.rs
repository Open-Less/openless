use super::*;
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use openless_core::audio_dsp::{AudioDspConfig, AudioDspStage};
use serde::Deserialize;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::LazyLock;

/// Drag payload for processing-order rows (see services list for pattern).
#[derive(Clone)]
struct OrderDrag {
    index: usize,
    name: SharedString,
    p: Palette,
}
impl Render for OrderDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        row()
            .rounded(dp(14.))
            .shadow_lg()
            .bg(self.p.bg)
            .px(dp(19.))
            .py(dp(12.))
            .gap(dp(9.))
            .child(icon("chevLR", 15., self.p.muted))
            .child(label(self.name.clone(), 14., self.p.ink))
    }
}

/// Vertical equalizer band slider (NetEase-style vertical fader).
/// Bounds are captured on mouse-down/move so drags map position to dB.
fn vertical_eq_band(
    ws: &Workspace,
    index: usize,
    value: i8,
    freq: SharedString,
    cx: &Context<Workspace>,
) -> Div {
    let p = ws.p;
    let key = format!("/audioDsp/equalizerBandsDb/{index}");
    let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let down_bounds = bounds.clone();
    let move_bounds = bounds.clone();
    let canvas_bounds = bounds;
    let down_key = key.clone();
    let move_key = key;
    let track_h = 120.0f32;
    let v = value.clamp(-15, 15) as f32;
    // thumb center from top: +15dB at top, -15dB at bottom
    let frac = ((15.0 - v) / 30.0).clamp(0.0, 1.0);
    let thumb_top = frac * track_h;
    let fill_h = (track_h / 2.0 - thumb_top).abs();
    let fill_top = if v >= 0.0 { thumb_top } else { track_h / 2.0 };
    col()
        .items_center()
        .gap(dp(4.))
        .child(p.numeric(format!("{value:+} dB"), 11., p.muted))
        .child(
            div()
                .id(SharedString::from(format!("eq-band-{index}")))
                .relative()
                .w(dp(28.))
                .h(dp(120.))
                .cursor_pointer()
                .child(
                    div()
                        .absolute()
                        .left(dp(13.))
                        .top(px(0.))
                        .w(dp(2.))
                        .h(dp(120.))
                        .rounded_full()
                        .bg(p.line),
                )
                .child(
                    div()
                        .absolute()
                        .left(dp(13.))
                        .top(dp(fill_top))
                        .w(dp(2.))
                        .h(dp(fill_h.max(1.)))
                        .bg(p.blue),
                )
                .child(
                    div()
                        .absolute()
                        .left(dp(4.))
                        .top(dp(thumb_top - 5.))
                        .w(dp(20.))
                        .h(dp(10.))
                        .rounded(dp(3.))
                        .bg(p.bg)
                        .border_1()
                        .border_color(p.line)
                        .shadow_sm(),
                )
                .child(
                    canvas(move |b, _, _| canvas_bounds.set(b), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, ev: &MouseDownEvent, _, cx| {
                        let b = down_bounds.get();
                        if f32::from(b.size.height) <= 0.0 {
                            return;
                        }
                        let ratio = ((f32::from(ev.position.y) - f32::from(b.top()))
                            / f32::from(b.size.height).max(1.0))
                        .clamp(0.0, 1.0);
                        let db = (15.0 - ratio * 30.0).round() as i32;
                        s.settings.advanced.dragging_eq = Some(index);
                        s.slide(down_key.clone(), db, cx);
                    }),
                )
                .on_mouse_up(MouseButton::Left, cx.listener(|s, _, _, _| {
                    s.settings.advanced.dragging_eq = None;
                }))
                .on_mouse_up_out(MouseButton::Left, cx.listener(|s, _, _, _| {
                    s.settings.advanced.dragging_eq = None;
                }))
                .on_mouse_move(cx.listener(move |s, ev: &MouseMoveEvent, _, cx| {
                    if ev.pressed_button != Some(MouseButton::Left)
                        || s.settings.advanced.dragging_eq != Some(index)
                    {
                        return;
                    }
                    let b = move_bounds.get();
                    if f32::from(b.size.height) <= 0.0 {
                        return;
                    }
                    let ratio = ((f32::from(ev.position.y) - f32::from(b.top()))
                        / f32::from(b.size.height).max(1.0))
                    .clamp(0.0, 1.0);
                    let db = (15.0 - ratio * 30.0).round() as i32;
                    s.slide(move_key.clone(), db, cx);
                })),
        )
        .child(label(freq, 10., p.muted))
}

#[derive(Deserialize)]
struct Equalizer {
    frequencies: Vec<String>,
    presets: Vec<(String, [i8; 10])>,
}
static EQUALIZER: LazyLock<Equalizer> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../assets/equalizer.json"))
        .expect("audio presets")
});
impl Workspace {
    fn dsp_control(
        &mut self,
        field: &str,
        title: SharedString,
        value: i32,
        min: i32,
        max: i32,
        unit: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let key = format!("/audioDsp/{field}");
        let slider = if let Some(model) = self.settings.advanced.sliders.get(&key) {
            if model.read(cx).value().start().round() as i32 != value {
                model.update(cx, |state, cx| state.set_value(value as f32, w, cx));
            }
            model.clone()
        } else {
            let state = cx.new(|_| {
                SliderState::new()
                    .min(min as f32)
                    .max(max as f32)
                    .step(1.)
                    .default_value(value as f32)
            });
            self.settings
                .advanced
                .sliders
                .insert(key.clone(), state.clone());
            cx.subscribe(&state, move |s, _, event: &SliderEvent, cx| {
                let SliderEvent::Change(value) = event;
                s.slide(key.clone(), value.start().round() as i32, cx);
            })
            .detach();
            state
        };
        row()
            .min_h(dp(43.))
            .flex_shrink_0()
            .gap(dp(14.))
            .child(paragraph(title, 13., self.p.text).flex_1())
            .child(
                div()
                    .w(relative(0.47))
                    .min_w(dp(105.))
                    .child(Slider::new(&slider).horizontal()),
            )
            .child(
                self.p
                    .numeric(format!("{value}{unit}"), 13., self.p.ink)
                    .w(dp(64.))
                    .justify_end()
                    .flex_shrink_0(),
            )
    }
    pub(super) fn audio_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.p;
        // Flattened single level: enhancement + echo switches on top,
        // full DSP controls directly below (no secondary page).
        let switches = self
            .group_card("settings.advancedPages.voiceEnhancementTitle")
            .child(self.switch_row(
                "/audioEnhancementEnabled",
                "settings.recording.audioEnhancementLabel",
                "settings.recording.audioEnhancementDesc",
                self.prefs.audio_enhancement_enabled,
                cx,
            ))
            .child(self.switch_row(
                "/echoCancellationEnabled",
                "settings.recording.echoCancellationLabel",
                "settings.recording.echoCancellationDesc",
                self.prefs.echo_cancellation_enabled,
                cx,
            ));
        let prefix = col().gap(dp(14.)).child(switches);
        let v = self.prefs.audio_dsp;
        let l = self.lang;
        let t = |key: &str| l.t(&format!("settings.recording.dsp.{key}"));
        let aec = self.option_row(
            "/audioDsp/aecMode",
            "settings.recording.dsp.aec",
            "settings.recording.dsp.aecHint",
            v.aec_mode,
            &[
                ("off", "settings.recording.dsp.aecOff"),
                ("light", "settings.recording.dsp.aecLight"),
                ("model", "settings.recording.dsp.aecModel"),
            ],
            cx,
        );
        let algorithms = [
            ("off", t("off")),
            ("rnnoise", "RNNoise".into()),
            ("purevox", "PureVox 6".into()),
            ("spectral", t("spectral")),
        ];
        let selected = json!(v.noise_reduction);
        let options = algorithms
            .iter()
            .map(|(id, title)| (title.clone(), selected == *id))
            .collect::<Vec<_>>();
        let current = options
            .iter()
            .find(|o| o.1)
            .unwrap_or(&options[0])
            .0
            .clone();
        let noise = self.picker("denoise", current, options, cx, move |s, i, _, cx| {
            s.edit("/audioDsp/noiseReduction", algorithms[i].0, cx)
        });
        macro_rules! slider {
            ($field:literal,$label:literal,$value:expr,$min:expr,$max:expr,$unit:literal) => {
                self.dsp_control(
                    $field,
                    t($label),
                    i32::from($value),
                    $min,
                    $max,
                    $unit,
                    w,
                    cx,
                )
            };
        }
        let main = self
            .group_card("")
            .child(aec)
            .child(crate::motion::Disclosure {
                id: "dsp-aec-hint".into(),
                body: (json!(v.aec_mode) == "model")
                    .then(|| div().child(paragraph(t("aecModelHint"), 12., p.muted))),
            })
            .child(self.setting_label(t("noise"), "", noise))
            .child(crate::motion::Disclosure {
                id: "dsp-noise-strength".into(),
                body: (selected != "off").then(|| {
                    div().child(slider!(
                        "noiseStrength",
                        "strength",
                        v.noise_strength,
                        0,
                        100,
                        "%"
                    ))
                }),
            })
            .child(slider!("gainDb", "gain", v.gain_db, -50, 50, " dB"))
            .child(self.switch_row(
                "/audioDsp/agcEnabled",
                "settings.recording.dsp.agc",
                "",
                v.agc_enabled,
                cx,
            ))
            .child(crate::motion::Disclosure {
                id: "dsp-agc".into(),
                body: v.agc_enabled.then(|| {
                    col()
                        .child(slider!("agcTarget", "target", v.agc_target, 0, 100, "%"))
                        .child(slider!("agcAttack", "attack", v.agc_attack, 1, 100, ""))
                        .child(slider!("agcDecay", "decay", v.agc_decay, 1, 100, ""))
                }),
            })
            .child(self.switch_row(
                "/audioDsp/vadEnabled",
                "settings.recording.dsp.vad",
                "settings.recording.dsp.vadHint",
                v.vad_enabled,
                cx,
            ))
            .child(crate::motion::Disclosure {
                id: "dsp-vad".into(),
                body: v.vad_enabled.then(|| {
                    div().child(slider!(
                        "vadThresholdDb",
                        "threshold",
                        v.vad_threshold_db,
                        -100,
                        0,
                        " dB"
                    ))
                }),
            });
        let eq_body = v.equalizer_enabled.then(|| {
            let choices = EQUALIZER
                .presets
                .iter()
                .map(|(name, values)| {
                    (
                        t(&format!("preset_{name}")),
                        *values == v.equalizer_bands_db,
                    )
                })
                .collect::<Vec<_>>();
            let active = choices
                .iter()
                .find(|v| v.1)
                .map(|v| v.0.clone())
                .unwrap_or_else(|| t("choosePreset"));
            let presets = self.picker("equalizer", active, choices, cx, |s, i, _, cx| {
                s.edit(
                    "/audioDsp/equalizerBandsDb",
                    json!(EQUALIZER.presets[i].1),
                    cx,
                )
            });
            let mut eq = col()
                .child(self.setting("settings.recording.dsp.presets", "", presets))
                .child(slider!(
                    "equalizerPreampDb",
                    "preamp",
                    v.equalizer_preamp_db,
                    -20,
                    20,
                    " dB"
                ));
            // Vertical faders (NetEase-style) in a single row.
            let bands: Vec<Div> = v
                .equalizer_bands_db
                .iter()
                .zip(&EQUALIZER.frequencies)
                .enumerate()
                .map(|(i, (value, name))| {
                    vertical_eq_band(self, i, *value, name.clone().into(), cx)
                })
                .collect();
            eq = eq.child(row().gap(dp(10.)).justify_between().children(bands));
            eq
        });
        let tone = self
            .group_card("settings.recording.dsp.tone")
            .child(slider!(
                "dereverbLevel",
                "dereverb",
                v.dereverb_level,
                0,
                100,
                "%"
            ))
            .child(paragraph(t("combHint"), 12., p.muted))
            .child(self.switch_row(
                "/audioDsp/equalizerEnabled",
                "settings.recording.dsp.equalizer",
                "",
                v.equalizer_enabled,
                cx,
            ))
            .child(crate::motion::Disclosure {
                id: "dsp-equalizer".into(),
                body: eq_body,
            });
        let mut order = self.group_card("settings.recording.dsp.order");
        let stage_count = v.processing_order.len();
        // Insertion-gap drop targets: one thin strip before every row plus a
        // trailing strip after the last row. While a row is dragged, the
        // strip under the pointer highlights as a horizontal insertion
        // (separator) line at that exact gap; dropping there inserts the
        // dragged stage at that index.
        for gap in 0..=stage_count {
            let gap_p = p;
            order = order.child(
                div()
                    .id(SharedString::from(format!("dsp-order-gap-{gap}")))
                    .relative()
                    .h(px(10.))
                    .w_full()
                    .flex_shrink_0()
                    .drag_over::<OrderDrag>(move |style, _drag, _, _| {
                        style.border_t(px(3.)).border_color(gap_p.blue)
                    })
                    .on_drop(cx.listener(move |s, drag: &OrderDrag, _, cx| {
                        if drag.index == gap || drag.index + 1 == gap {
                            return;
                        }
                        let mut order: Vec<_> =
                            s.prefs.audio_dsp.processing_order.into_iter().collect();
                        let item = order.remove(drag.index);
                        let target = if drag.index < gap { gap - 1 } else { gap };
                        order.insert(target, item);
                        s.edit("/audioDsp/processingOrder", json!(order), cx);
                    })),
            );
            if gap == stage_count {
                break;
            }
            let i = gap;
            let stage = v.processing_order[i];
            let name = match stage {
                AudioDspStage::AcousticEchoCancellation => "aec",
                AudioDspStage::NoiseReduction => "noise",
                AudioDspStage::Dereverb => "dereverb",
                AudioDspStage::Equalizer => "equalizer",
                AudioDspStage::Amplifier => "gain",
                AudioDspStage::Agc => "agc",
                AudioDspStage::Vad => "vad",
            };
            let stage_name = t(name);
            let drag = OrderDrag {
                index: i,
                name: stage_name.clone(),
                p,
            };
            // Drag handle lives on the RIGHT edge of the row: press and
            // drag vertically; the gap strips above show where it lands.
            let handle = row()
                .id(SharedString::from(format!("dsp-order-handle-{i}")))
                .size(dp(27.))
                .justify_center()
                .cursor_grab()
                .child(icon("grip", 15., p.muted))
                .on_drag(drag, |item, _, _, cx| cx.new(|_| item.clone()));
            order = order.child(
                row()
                    .id(SharedString::from(format!("dsp-order-row-{i}")))
                    .h(dp(40.))
                    .gap(dp(9.))
                    .rounded(dp(10.))
                    .px(dp(6.))
                    .items_center()
                    .child(p.badge((i + 1).to_string()))
                    .child(label(stage_name, 14., p.text).flex_1())
                    .child(handle),
            );
        }
        let reset = p
            .button("reset-dsp", t("reset"))
            .on_press(self.click(cx, |s, _, cx| {
                let previous = s.prefs.audio_dsp.clone();
                s.edit("/audioDsp", json!(AudioDspConfig::default()), cx);
                s.toast_undo(
                    s.t("desktop.dspReset"),
                    std::rc::Rc::new(move |s, _, cx| {
                        s.edit("/audioDsp", json!(previous.clone()), cx);
                    }),
                    cx,
                );
            }));
        prefix.child(main).child(tone).child(order).child(row().justify_end().child(reset))
    }
}

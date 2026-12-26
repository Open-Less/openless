use super::*;
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use openless_core::audio_dsp::{AudioDspConfig, AudioDspStage};
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Deserialize)]
struct Equalizer {
    frequencies: Vec<String>,
    presets: Vec<(String, [i8; 10])>,
}
static EQUALIZER: LazyLock<Equalizer> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../assets/equalizer.json"))
        .expect("audio presets")
});
struct DspSlider<'a> {
    field: &'a str,
    title: SharedString,
    value: i32,
    range: std::ops::RangeInclusive<i32>,
    unit: &'a str,
}

impl Workspace {
    fn dsp_control(
        &mut self,
        spec: DspSlider<'_>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let DspSlider {
            field,
            title,
            value,
            range,
            unit,
        } = spec;
        let min = *range.start();
        let max = *range.end();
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
        if !self.settings.advanced.detailed_dsp {
            return col()
                .gap(dp(14.))
                .child(
                    self.group_card("settings.advancedPages.voiceEnhancementTitle")
                        .child(self.switch_row(
                            "/echoCancellationEnabled",
                            "settings.recording.echoCancellationLabel",
                            "settings.recording.echoCancellationDesc",
                            self.prefs.echo_cancellation_enabled,
                            cx,
                        ))
                        .child(self.switch_row(
                            "/audioEnhancementEnabled",
                            "settings.recording.audioEnhancementLabel",
                            "settings.recording.audioEnhancementDesc",
                            self.prefs.audio_enhancement_enabled,
                            cx,
                        )),
                )
                .child(
                    row()
                        .id("dsp")
                        .gap(dp(12.))
                        .p(dp(16.))
                        .rounded(radius::card())
                        .bg(p.card)
                        .cursor_pointer()
                        .hover(move |d| d.bg(p.surface))
                        .active(move |d| d.bg(p.pressed_bg()))
                        .child(icon("settings", 20., p.text))
                        .child(
                            col()
                                .flex_1()
                                .gap(dp(4.))
                                .child(
                                    label(self.t("settings.recording.dsp.title"), 14., p.ink)
                                        .font_weight(FontWeight::SEMIBOLD),
                                )
                                .child(paragraph(
                                    self.t("settings.recording.dsp.description"),
                                    13.,
                                    p.muted,
                                )),
                        )
                        .child(icon("chevRight", 17., p.muted))
                        .on_press(self.click(cx, |s, _, cx| {
                            s.settings.advanced.detailed_dsp = true;
                            s.changed = std::time::Instant::now();
                            cx.notify()
                        })),
                );
        }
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
                    DspSlider {
                        field: $field,
                        title: t($label),
                        value: i32::from($value),
                        range: $min..=$max,
                        unit: $unit,
                    },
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
            let mut bands = Vec::new();
            for (i, (value, name)) in v
                .equalizer_bands_db
                .iter()
                .zip(&EQUALIZER.frequencies)
                .enumerate()
            {
                bands.push(self.dsp_control(
                    DspSlider {
                        field: &format!("equalizerBandsDb/{i}"),
                        title: name.clone().into(),
                        value: (*value).into(),
                        range: -15..=15,
                        unit: " dB",
                    },
                    w,
                    cx,
                ));
            }
            let middle = bands.len() / 2;
            if self.size.width > 1010. {
                let right = bands.split_off(middle);
                eq = eq.child(
                    row()
                        .gap(dp(28.))
                        .child(col().flex_1().children(bands))
                        .child(col().flex_1().children(right)),
                );
            } else {
                eq = eq.children(bands)
            }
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
        for (i, stage) in v.processing_order.iter().enumerate() {
            let name = match stage {
                AudioDspStage::AcousticEchoCancellation => "aec",
                AudioDspStage::NoiseReduction => "noise",
                AudioDspStage::Dereverb => "dereverb",
                AudioDspStage::Equalizer => "equalizer",
                AudioDspStage::Amplifier => "gain",
                AudioDspStage::Agc => "agc",
                AudioDspStage::Vad => "vad",
            };
            let dsp_group: SharedString = format!("dsp-order-{i}").into();
            order = order.child(
                row()
                    .h(dp(40.))
                    .gap(dp(9.))
                    .child(p.numeric_badge((i + 1).to_string(), 26.))
                    .child(label(t(name), 14., p.text).flex_1())
                    .child(
                        row()
                            .hover_group(dsp_group.clone())
                            .gap(dp(6.))
                            .children([(-1, "up"), (1, "down")].into_iter().map(
                                |(offset, direction)| {
                                    let dest = i as isize + offset;
                                    p.tool_in(
                                        (direction, i),
                                        direction,
                                        t(direction),
                                        dsp_group.clone(),
                                        Placement::Top,
                                    )
                                    .when_else(
                                        (0..7).contains(&dest),
                                        |d| {
                                            d.on_press(self.click(cx, move |s, _, cx| {
                                                let mut order =
                                                    s.prefs.audio_dsp.processing_order;
                                                order.swap(i, dest as usize);
                                                s.edit(
                                                    "/audioDsp/processingOrder",
                                                    json!(order),
                                                    cx,
                                                )
                                            }))
                                        },
                                        |d| d.opacity(0.3).cursor_default(),
                                    )
                                },
                            )),
                    ),
            )
        }
        let reset = p
            .button("reset-dsp", t("reset"))
            .on_press(self.click(cx, |s, _, cx| {
                let previous = s.prefs.audio_dsp;
                s.edit("/audioDsp", json!(AudioDspConfig::default()), cx);
                s.toast_undo(
                    s.t("desktop.dspReset"),
                    std::rc::Rc::new(move |s, _, cx| {
                        s.edit("/audioDsp", json!(previous), cx);
                    }),
                    cx,
                );
            }));
        col()
            .gap(dp(14.))
            .child(main)
            .child(tone)
            .child(order)
            .child(row().justify_end().child(reset))
    }
}

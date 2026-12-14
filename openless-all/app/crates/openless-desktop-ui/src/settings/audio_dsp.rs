use serde_json::{json, Value};

use super::{
    controls::card,
    Settings,
};

impl Settings {
    pub(super) fn audio(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        card(ui, view.t("settings.recording.dsp.title"), |ui| {
            self.toggle(
                ui,
                view,
                "/echoCancellationEnabled",
                "settings.recording.echoCancellationLabel",
                Some("settings.recording.echoCancellationDesc"),
            );
            self.toggle(
                ui,
                view,
                "/audioEnhancementEnabled",
                "settings.recording.audioEnhancementLabel",
                Some("settings.recording.audioEnhancementDesc"),
            );
            self.choice(
                ui,
                view,
                "/audioDsp/aecMode",
                "settings.recording.dsp.aec",
                &[
                    ("off", "settings.recording.dsp.aecOff"),
                    ("light", "settings.recording.dsp.aecLight"),
                    ("model", "settings.recording.dsp.aecModel"),
                ],
            );
            self.choice(
                ui,
                view,
                "/audioDsp/noiseReduction",
                "settings.recording.dsp.noise",
                &[
                    ("off", "settings.recording.dsp.off"),
                    ("rnnoise", "RNNoise"),
                    ("purevox", "PureVox 6"),
                    ("spectral", "settings.recording.dsp.spectral"),
                ],
            );
            self.number(
                ui,
                view,
                "/audioDsp/noiseStrength",
                "settings.recording.dsp.strength",
                0.0,
                100.0,
                true,
            );
            self.number(
                ui,
                view,
                "/audioDsp/gainDb",
                "settings.recording.dsp.gain",
                -50.0,
                50.0,
                true,
            );
            self.toggle(
                ui,
                view,
                "/audioDsp/agcEnabled",
                "settings.recording.dsp.agc",
                None,
            );
            if view.prefs().pointer("/audioDsp/agcEnabled") == Some(&Value::Bool(true)) {
                self.number(
                    ui,
                    view,
                    "/audioDsp/agcTarget",
                    "settings.recording.dsp.target",
                    0.0,
                    100.0,
                    true,
                );
                self.number(
                    ui,
                    view,
                    "/audioDsp/agcAttack",
                    "settings.recording.dsp.attack",
                    1.0,
                    100.0,
                    true,
                );
                self.number(
                    ui,
                    view,
                    "/audioDsp/agcDecay",
                    "settings.recording.dsp.decay",
                    1.0,
                    100.0,
                    true,
                );
            }
            self.toggle(
                ui,
                view,
                "/audioDsp/vadEnabled",
                "settings.recording.dsp.vad",
                Some("settings.recording.dsp.vadHint"),
            );
            self.number(
                ui,
                view,
                "/audioDsp/vadThresholdDb",
                "settings.recording.dsp.threshold",
                -100.0,
                0.0,
                true,
            );
            self.number(
                ui,
                view,
                "/audioDsp/dereverbLevel",
                "settings.recording.dsp.dereverb",
                0.0,
                100.0,
                true,
            );
            self.toggle(
                ui,
                view,
                "/audioDsp/equalizerEnabled",
                "settings.recording.dsp.equalizer",
                None,
            );
            self.number(
                ui,
                view,
                "/audioDsp/equalizerPreampDb",
                "settings.recording.dsp.preamp",
                -20.0,
                20.0,
                true,
            );
            if view.prefs().pointer("/audioDsp/equalizerEnabled") == Some(&Value::Bool(true)) {
                for (pointer, frequency) in [
                    ("/audioDsp/equalizerBandsDb/0", "31 Hz"),
                    ("/audioDsp/equalizerBandsDb/1", "63 Hz"),
                    ("/audioDsp/equalizerBandsDb/2", "125 Hz"),
                    ("/audioDsp/equalizerBandsDb/3", "250 Hz"),
                    ("/audioDsp/equalizerBandsDb/4", "500 Hz"),
                    ("/audioDsp/equalizerBandsDb/5", "1 kHz"),
                    ("/audioDsp/equalizerBandsDb/6", "2 kHz"),
                    ("/audioDsp/equalizerBandsDb/7", "4 kHz"),
                    ("/audioDsp/equalizerBandsDb/8", "8 kHz"),
                    ("/audioDsp/equalizerBandsDb/9", "16 kHz"),
                ] {
                    ui.label(frequency);
                    self.number(
                        ui,
                        view,
                        pointer,
                        "settings.recording.dsp.equalizer",
                        -15.0,
                        15.0,
                        true,
                    );
                }
            }
            let order = view
                .prefs()
                .pointer("/audioDsp/processingOrder")
                .and_then(Value::as_array)
                .cloned();
            if let Some(order) = order {
                ui.collapsing(view.t("settings.recording.dsp.order"), |ui| {
                    for (index, stage) in order.iter().enumerate() {
                        let label = match stage.as_str() {
                            Some("acousticEchoCancellation") => "settings.recording.dsp.aec",
                            Some("noiseReduction") => "settings.recording.dsp.noise",
                            Some("dereverb") => "settings.recording.dsp.dereverb",
                            Some("equalizer") => "settings.recording.dsp.equalizer",
                            Some("amplifier") => "settings.recording.dsp.gain",
                            Some("agc") => "settings.recording.dsp.agc",
                            Some("vad") => "settings.recording.dsp.vad",
                            _ => continue,
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.label(view.t(label));
                            for (offset, title) in [
                                (-1_isize, "settings.recording.dsp.up"),
                                (1, "settings.recording.dsp.down"),
                            ] {
                                let target = index
                                    .checked_add_signed(offset)
                                    .filter(|target| *target < order.len());
                                if ui
                                    .add_enabled(
                                        target.is_some() && !view.busy("update_setting_fields"),
                                        egui::Button::new(view.t(title)),
                                    )
                                    .clicked()
                                {
                                    if let Some(target) = target {
                                        let mut next = order.clone();
                                        next.swap(index, target);
                                        view.edit("/audioDsp/processingOrder", json!(next));
                                    }
                                }
                            }
                        });
                    }
                });
            }
        });
    }
}

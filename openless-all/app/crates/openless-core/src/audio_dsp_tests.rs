use crate::audio_dsp::*;

#[test]
fn system_gain_only_replaces_software_agc_and_keeps_its_parameters() {
    let config = AudioDspConfig {
        android_agc_enabled: true,
        gain_db: 9,
        agc_target: 45,
        agc_attack: 12,
        agc_decay: 34,
        ..Default::default()
    };
    let normalized = config.normalized();
    assert_eq!(
        normalized,
        AudioDspConfig {
            agc_enabled: false,
            ..config
        }
    );
    let settings = normalized.settings();
    assert!(!settings.agc_enabled);
    assert!(settings.ns_enabled);
    assert_eq!(settings.gain, 9.0);
}

#[test]
fn zero_noise_strength_is_off_for_every_denoiser() {
    for noise_reduction in [
        NoiseReduction::Rnnoise,
        NoiseReduction::Purevox,
        NoiseReduction::Spectral,
    ] {
        let config = AudioDspConfig {
            aec_mode: AecMode::Light,
            noise_reduction,
            noise_strength: 0,
            ..Default::default()
        };
        assert_eq!(config.normalized(), config);
        assert_eq!(
            config.noise_suppression_owner(),
            NoiseSuppressionOwner::RawOff
        );
        assert!(!config.settings().ns_enabled);
        assert_eq!(config.model_delay(), 0);
    }
}

#[test]
fn suppression_and_echo_owners_are_exclusive_for_every_combination() {
    for system_ns in [false, true] {
        for system_aec in [false, true] {
            for aec_mode in [AecMode::Off, AecMode::Light, AecMode::Model] {
                for noise_reduction in [
                    NoiseReduction::Off,
                    NoiseReduction::Rnnoise,
                    NoiseReduction::Purevox,
                    NoiseReduction::Spectral,
                ] {
                    let c = AudioDspConfig {
                        android_noise_suppression_enabled: system_ns,
                        android_aec_enabled: system_aec,
                        aec_mode,
                        noise_reduction,
                        ..Default::default()
                    }
                    .normalized();
                    let settings = c.settings();
                    assert!(
                        usize::from(system_ns)
                            + usize::from(settings.ns_enabled)
                            + usize::from(settings.aec_enabled)
                            <= 1
                    );
                    assert!(!(system_aec && c.aec_mode != AecMode::Off));
                    if system_ns {
                        assert_eq!(
                            c.noise_suppression_owner(),
                            NoiseSuppressionOwner::SystemHardwareNs
                        );
                    }
                    if !settings.ns_enabled {
                        assert_eq!(c.model_delay(), 0);
                    }
                    assert_eq!(c.normalized(), c);
                }
            }
        }
    }
}

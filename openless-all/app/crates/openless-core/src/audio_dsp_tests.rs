use crate::audio_dsp::*;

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

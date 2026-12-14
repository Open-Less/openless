use openless_core::asr::decode_threads::sense_voice_decode_threads_for;
use openless_core::preference_patch::patch_preferences_with_profile;
use openless_core::{CapsulePayload, CapsuleState, CapsuleStyle, PlatformProfile, UserPreferences};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[test]
fn sense_voice_decode_thread_budget_bounds_and_scales_across_cores() {
    assert_eq!(sense_voice_decode_threads_for(0), 1);
    assert_eq!(sense_voice_decode_threads_for(1), 1);
    assert_eq!(sense_voice_decode_threads_for(2), 2);
    assert_eq!(sense_voice_decode_threads_for(3), 3);
    assert_eq!(sense_voice_decode_threads_for(4), 3);
    assert_eq!(sense_voice_decode_threads_for(12), 3);
    assert_eq!(sense_voice_decode_threads_for(usize::MAX), 3);
}

#[test]
fn capsule_sensitivity_defaults_roundtrips_and_clamps_on_wire_decode() {
    let prefs = UserPreferences::default();
    assert!((prefs.capsule_sensitivity - 1.0).abs() < f32::EPSILON);

    let legacy: UserPreferences = serde_json::from_str("{}").unwrap();
    assert!((legacy.capsule_sensitivity - 1.0).abs() < f32::EPSILON);

    let updated = UserPreferences {
        capsule_sensitivity: 2.2,
        ..Default::default()
    };
    let wire = serde_json::to_value(&updated).unwrap();
    assert!((wire["capsuleSensitivity"].as_f64().unwrap() - 2.2).abs() < 1e-5);
    let restored: UserPreferences = serde_json::from_value(wire).unwrap();
    assert!((restored.capsule_sensitivity - 2.2).abs() < f32::EPSILON);

    let profile = PlatformProfile::portable();
    let clamped_low =
        UserPreferences::decode_value_with_profile(json!({ "capsuleSensitivity": 0.1 }), &profile)
            .unwrap();
    assert!((clamped_low.capsule_sensitivity - 0.5).abs() < f32::EPSILON);

    let clamped_high =
        UserPreferences::decode_value_with_profile(json!({ "capsuleSensitivity": 9.9 }), &profile)
            .unwrap();
    assert!((clamped_high.capsule_sensitivity - 2.5).abs() < f32::EPSILON);
}

#[test]
fn preference_patch_updates_capsule_sensitivity_and_preserves_other_fields() {
    let profile = PlatformProfile::portable();
    let current = UserPreferences {
        capsule_style: CapsuleStyle::Siri,
        ..UserPreferences::default_for_profile(&profile)
    };
    let next = patch_preferences_with_profile(
        &current,
        &BTreeMap::from([("/capsuleSensitivity".into(), Value::from(1.8))]),
        &profile,
    )
    .unwrap();
    assert!((next.capsule_sensitivity - 1.8).abs() < 1e-5);
    assert_eq!(next.capsule_style, CapsuleStyle::Siri);
}

#[test]
fn capsule_payload_roundtrips_capsule_sensitivity_and_defaults_omitted() {
    let payload = CapsulePayload {
        qa: false,
        reference_count: 0,
        reference_notice: None,
        session_id: Some("sess-1".into()),
        state: CapsuleState::Recording,
        level: 0.4,
        elapsed_ms: 1200,
        message: None,
        inserted_chars: None,
        translation: false,
        skip_auto_style: false,
        style_pack_id: None,
        style_pack_name: None,
        operating: false,
        warming: false,
        capsule_style: CapsuleStyle::Classic,
        capsule_sensitivity: 1.7,
        selection_polish: false,
    };
    let encoded = serde_json::to_value(&payload).unwrap();
    assert!((encoded["capsuleSensitivity"].as_f64().unwrap() - 1.7).abs() < 1e-5);

    let legacy_json = json!({
        "state": "recording",
        "level": 0.2,
        "elapsedMs": 100,
        "message": null,
        "insertedChars": null,
        "translation": false,
        "capsuleStyle": "classic"
    });
    let legacy: CapsulePayload = serde_json::from_value(legacy_json).unwrap();
    assert!((legacy.capsule_sensitivity - 1.0).abs() < f32::EPSILON);
}

use super::*;
use sha2::{Digest, Sha256};

struct Resources(std::path::PathBuf);
impl Resources {
    fn complete() -> Self {
        let dir =
            std::env::temp_dir().join(format!("openless-native-route-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut manifest = serde_json::Map::new();
        for (name, kind, word) in [
            ("base", 0u8, "你"),
            ("characters", 0, "尼"),
            ("english", 1, "ni"),
        ] {
            let mut row = b"ni\0".to_vec();
            row.extend(100u32.to_le_bytes());
            row.extend(word.as_bytes());
            let mut bytes = b"OLX1".to_vec();
            bytes.push(kind);
            bytes.extend(1u32.to_le_bytes());
            bytes.extend(0u32.to_le_bytes());
            bytes.extend((row.len() as u32).to_le_bytes());
            bytes.extend(row);
            manifest.insert(
                name.into(),
                serde_json::json!({"output_sha256": hex::encode(Sha256::digest(&bytes))}),
            );
            std::fs::write(dir.join(format!("{name}.olx")), bytes).unwrap();
        }
        std::fs::write(
            dir.join("native-olx-sources.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        Self(dir)
    }
}
impl Drop for Resources {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}
fn query(d: &mut Driver, direct: bool) -> Response {
    if direct {
        d.send(Command::QueryNativeCandidates {
            scope: d.bridge.controller.transaction.scope().into(),
            revision: d.revision(),
        })
    } else {
        d.send(Command::PlanPro {
            scope: d.bridge.controller.transaction.scope().into(),
            input: d.bridge.controller.composition.clone(),
            english: false,
        })
    }
}
fn assert_no_fallback(d: &Driver, response: &Response) {
    assert!(!response
        .events
        .iter()
        .any(|event| matches!(event, Event::ProPlanned { .. })));
    let wire = serde_json::to_value(response).unwrap();
    assert!(!wire["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|event| event["backend"] == "rime"));
    assert_eq!(d.bridge.executor.writes, 0);
    assert!(d.bridge.executor.native_calls.is_empty());
    d.bridge.executor.assert_zero_violations();
}
fn assert_error(response: &Response, expected: &str) {
    assert!(
        response.events.iter().any(|event| match event {
            Event::Rejected { code } => serde_json::to_value(code).unwrap() == expected,
            _ => false,
        }),
        "{}",
        serde_json::to_string(response).unwrap()
    );
}
#[test]
fn complete_manifest_enables_native_plan_and_direct_queries() {
    let resources = Resources::complete();
    for platform in [Platform::Android, Platform::Harmony] {
        for direct in [false, true] {
            let mut d = Driver::new(platform);
            d.bridge.load_native_ime_assets(&resources.0).unwrap();
            d.refresh("ni");
            let response = query(&mut d, direct);
            ok(&response);
            assert_no_fallback(&d, &response);
            assert!(d
                .bridge
                .controller
                .transaction
                .snapshot()
                .unwrap()
                .candidates()
                .iter()
                .any(|candidate| candidate.text() == "你"));
        }
    }
}
#[test]
fn missing_and_mismatched_resources_never_fall_back_to_rime() {
    for fault in [
        "missing_manifest",
        "missing_base",
        "missing_characters",
        "missing_english",
        "digest",
        "kind",
    ] {
        let resources = Resources::complete();
        match fault {
            "missing_manifest" => {
                std::fs::remove_file(resources.0.join("native-olx-sources.json")).unwrap()
            }
            "missing_base" => std::fs::remove_file(resources.0.join("base.olx")).unwrap(),
            "missing_characters" => {
                std::fs::remove_file(resources.0.join("characters.olx")).unwrap()
            }
            "missing_english" => std::fs::remove_file(resources.0.join("english.olx")).unwrap(),
            "digest" => {
                let path = resources.0.join("base.olx");
                let mut bytes = std::fs::read(&path).unwrap();
                *bytes.last_mut().unwrap() ^= 1;
                std::fs::write(path, bytes).unwrap();
            }
            "kind" => {
                let path = resources.0.join("native-olx-sources.json");
                let mut manifest: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
                let bytes = std::fs::read(resources.0.join("english.olx")).unwrap();
                std::fs::write(resources.0.join("characters.olx"), &bytes).unwrap();
                manifest["characters"]["output_sha256"] =
                    hex::encode(Sha256::digest(&bytes)).into();
                std::fs::write(path, serde_json::to_vec(&manifest).unwrap()).unwrap();
            }
            _ => unreachable!(),
        }
        for direct in [false, true] {
            let mut d = Driver::new(Platform::Android);
            assert!(
                d.bridge.load_native_ime_assets(&resources.0).is_err(),
                "{fault}"
            );
            d.refresh("ni");
            let response = query(&mut d, direct);
            assert_error(&response, "native_unavailable");
            assert_no_fallback(&d, &response);
        }
    }
}
#[test]
fn unsupported_native_inputs_never_fall_back_to_rime() {
    let resources = Resources::complete();
    for case in ["t9", "double_pinyin", "length"] {
        for direct in [false, true] {
            let mut d = Driver::new(Platform::Harmony);
            d.bridge.load_native_ime_assets(&resources.0).unwrap();
            let raw = if case == "length" {
                "n".repeat(129)
            } else {
                "ni".into()
            };
            d.refresh(&raw);
            match case {
                "t9" => d.bridge.controller.pro.config.t9 = true,
                "double_pinyin" => {
                    d.bridge.controller.pro.config.scheme = crate::ime_pro::Scheme::Flypy
                }
                _ => {}
            }
            let response = query(&mut d, direct);
            assert_error(&response, "native_unsupported");
            assert_no_fallback(&d, &response);
        }
    }
}
#[test]
fn default_actor_reports_native_unavailable_without_resource_loading() {
    for direct in [false, true] {
        let mut d = Driver::new(Platform::Android);
        d.refresh("ni");
        let response = query(&mut d, direct);
        assert_error(&response, "native_unavailable");
        assert_no_fallback(&d, &response);
    }
}

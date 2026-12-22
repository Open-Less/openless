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
fn explicit_host_plan_publishes_and_rejects_stale_input_and_tickets() {
    let mut d = Driver::new(Platform::Android);
    d.refresh("hel");
    let scope = d.bridge.controller.transaction.scope().into();
    let plan = |input: &str| Command::PlanHostCandidates {
        scope,
        input: input.into(),
        english: true,
    };
    assert_error(&d.send(plan("hello")), "stale_scope");
    let wire = serde_json::to_value(plan("hel")).unwrap();
    assert_eq!(wire["command"], "plan_host_candidates");
    let response = d.send(serde_json::from_value(wire).unwrap());
    ok(&response);
    let (ticket, count) = response
        .events
        .iter()
        .find_map(|event| match event {
            Event::ProPlanned {
                ticket, queries, ..
            } => Some((*ticket, queries.len())),
            _ => None,
        })
        .unwrap();
    let publish = || Command::PublishPro {
        ticket,
        results: vec![vec![]; count],
        evidence: vec![],
        clock: crate::ime_pro::Clock {
            year: 2026,
            month: 1,
            day: 1,
            hour: 0,
            minute: 0,
        },
    };
    ok(&d.send(publish()));
    assert_error(&d.send(publish()), "stale_handle");
    assert_eq!(d.bridge.executor.writes, 0);
}

#[test]
fn mixed_prefix_completes_english_and_preferences_disable_host_tail() {
    let mut d = Driver::new(Platform::Android);
    for allowed in [true, false] {
        d.refresh("hel");
        if !allowed {
            d.bridge
                .controller
                .daily
                .preferences
                .insert([0; 32], crate::ime_ux::CandidateAction::Block);
        }
        let plan = d.send(Command::PlanHostCandidates {
            scope: d.bridge.controller.transaction.scope().into(),
            input: "hel".into(),
            english: false,
        });
        ok(&plan);
        let (ticket, count) = plan
            .events
            .iter()
            .find_map(|event| match event {
                Event::ProPlanned {
                    ticket, queries, ..
                } => {
                    assert_eq!(
                        serde_json::to_value(event).unwrap()["host_tail_allowed"],
                        allowed
                    );
                    Some((*ticket, queries.len()))
                }
                _ => None,
            })
            .unwrap();
        ok(&d.send(Command::PublishPro {
            ticket,
            results: vec![vec![]; count],
            evidence: vec![],
            clock: crate::ime_pro::Clock {
                year: 2026,
                month: 1,
                day: 1,
                hour: 0,
                minute: 0,
            },
        }));
        let snapshot = d.bridge.controller.transaction.snapshot().unwrap();
        assert_eq!(
            snapshot
                .candidates()
                .iter()
                .filter(|row| row.text() == "hello")
                .count(),
            1
        );
    }
}

#[test]
fn cached_base_rechecks_same_size_replacement_and_resets_readiness() {
    let resources = Resources::complete();
    let mut driver = Driver::new(Platform::Android);
    let bridge = &mut driver.bridge;
    bridge.load_native_ime_assets(&resources.0).unwrap();
    assert_eq!(bridge.rank_identity()["native_pinyin_ready"], true);
    let path = resources.0.join("base.olx");
    let mut bytes = std::fs::read(&path).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    std::fs::write(path, bytes).unwrap();
    assert!(bridge.load_native_ime_assets(&resources.0).is_err());
    assert_eq!(bridge.rank_identity()["native_pinyin_ready"], false);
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

#[test]
fn unexpected_manifest_entries_disable_native_loading() {
    let resources = Resources::complete();
    let path = resources.0.join("native-olx-sources.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    manifest["unexpected"] = serde_json::json!({"output_sha256": "00".repeat(32)});
    std::fs::write(path, serde_json::to_vec(&manifest).unwrap()).unwrap();

    let mut driver = Driver::new(Platform::Android);
    assert!(driver.bridge.load_native_ime_assets(&resources.0).is_err());
    driver.refresh("ni");
    let response = query(&mut driver, true);
    assert_error(&response, "native_unavailable");
    assert_no_fallback(&driver, &response);
}

/// Exercise the same Core wire protocol exposed by the Android/Harmony actor exports.
#[test]
fn native_only_actor_startup_contract() {
    use crate::{ime_actor_registry::NativeImeActors, ime_live_host::LiveActors};
    for live in [false, true] {
        for fault in ["none", "missing", "manifest", "digest"] {
            let resources = Resources::complete();
            // No legacy TSV files exist. Native-only startup must not read them.
            assert!(!resources.0.join("zh.tsv").exists());
            assert!(!resources.0.join("en.tsv").exists());
            match fault {
                "missing" => std::fs::remove_file(resources.0.join("base.olx")).unwrap(),
                "manifest" => {
                    std::fs::remove_file(resources.0.join("native-olx-sources.json")).unwrap()
                }
                "digest" => {
                    let path = resources.0.join("base.olx");
                    let mut bytes = std::fs::read(&path).unwrap();
                    *bytes.last_mut().unwrap() ^= 1;
                    std::fs::write(path, bytes).unwrap();
                }
                _ => {}
            }
            let preview = NativeImeActors::new(1).unwrap();
            let actor = LiveActors::new();
            let call = |operation: &str, handle: &str, payload: &str| {
                if live {
                    actor.call(operation, handle, payload)
                } else {
                    match operation {
                        "create" => preview.create(payload),
                        "dispatch" => preview.dispatch(handle, payload),
                        "destroy" => preview.destroy(handle),
                        _ => panic!("unexpected operation"),
                    }
                }
            };
            let created: serde_json::Value = serde_json::from_str(&call(
                "create",
                "",
                &serde_json::json!({
                    "dataset":"1", "replica":"2", "native_asset_dir":resources.0
                })
                .to_string(),
            ))
            .unwrap();
            assert_eq!(created["ok"], true, "{created}");
            let h = created["handle"].as_str().unwrap();
            let dispatch = |request: u64, command: serde_json::Value| {
                let outer: serde_json::Value = serde_json::from_str(&call("dispatch", h,
                    &serde_json::json!({"version":1,"request":request.to_string(),"command":command}).to_string()
                )).unwrap();
                assert_eq!(outer["ok"], true, "{outer}");
                serde_json::from_str::<serde_json::Value>(outer["response"].as_str().unwrap())
                    .unwrap()
            };
            let entered = dispatch(
                1,
                serde_json::json!({"command":"enter_editor","editor":"1","field":"normal","allow_learning":false,"target":"uncertain"}),
            );
            assert!(!entered.to_string().contains("rejected"), "{entered}");
            let refreshed = dispatch(
                2,
                serde_json::json!({"command":"refresh_context","document_revision":"1","selection":{"start":0,"end":0},"composition":"ni","before":"","after":""}),
            );
            let state = refreshed["events"].as_array().unwrap().last().unwrap();
            let scope = state["scope"].clone();
            let revision = state["snapshot"]["revision"].clone();
            let queried = dispatch(
                3,
                serde_json::json!({"command":"query_native_candidates","scope":scope,"revision":revision}),
            );
            if fault == "none" {
                assert!(!queried.to_string().contains("rejected"), "{queried}");
                let state = queried["events"].as_array().unwrap().last().unwrap();
                assert!(
                    state["snapshot"]["candidates"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|c| c["text"] == "你"),
                    "{queried}"
                );
                // The adapter supplies candidates without an editor grant or an ack.
                assert_eq!(state["scope"], scope);
            } else {
                assert!(
                    queried.to_string().contains("native_unavailable"),
                    "{queried}"
                );
            }
            assert!(!queried.to_string().contains("pro_planned"));
            let mut stale = scope;
            stale["generation"] = "0".into();
            let rejected = dispatch(
                4,
                serde_json::json!({"command":"query_native_candidates","scope":stale,"revision":revision}),
            );
            assert!(rejected.to_string().contains("stale_scope"), "{rejected}");
            let stale_revision = dispatch(
                5,
                serde_json::json!({"command":"query_native_candidates","scope":queried["events"].as_array().unwrap().last().unwrap()["scope"],"revision":"0"}),
            );
            assert!(
                stale_revision.to_string().contains("stale_revision"),
                "{stale_revision}"
            );
            if fault == "none" {
                let long = dispatch(
                    6,
                    serde_json::json!({"command":"refresh_context","document_revision":"1","selection":{"start":0,"end":0},"composition":"n".repeat(129),"before":"","after":""}),
                );
                let state = long["events"].as_array().unwrap().last().unwrap();
                let unsupported = dispatch(
                    7,
                    serde_json::json!({"command":"query_native_candidates","scope":state["scope"],"revision":state["snapshot"]["revision"]}),
                );
                assert!(
                    unsupported.to_string().contains("native_unsupported"),
                    "{unsupported}"
                );
                // A focus/privacy transition revokes the old candidate scope.
                dispatch(
                    8,
                    serde_json::json!({"command":"enter_editor","editor":"2","field":"password","allow_learning":false,"target":"uncertain"}),
                );
                let private = dispatch(
                    9,
                    serde_json::json!({"command":"refresh_context","document_revision":"1","selection":{"start":0,"end":0},"composition":"ni","before":"","after":""}),
                );
                let state = private["events"].as_array().unwrap().last().unwrap();
                let denied = dispatch(
                    10,
                    serde_json::json!({"command":"query_native_candidates","scope":state["scope"],"revision":state["snapshot"]["revision"]}),
                );
                assert!(
                    denied["events"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|e| e["event"] == "rejected"),
                    "{denied}"
                );
                let state = denied["events"].as_array().unwrap().last().unwrap();
                assert!(
                    !state["snapshot"]["candidates"].to_string().contains("你"),
                    "{denied}"
                );
            }
            if live {
                let taken: serde_json::Value =
                    serde_json::from_str(&actor.call("take", h, "")).unwrap();
                assert!(taken["write"].is_null(), "{taken}");
            }
            assert!(call("destroy", h, "").contains("true"));
        }
    }
}

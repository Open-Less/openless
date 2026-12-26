use super::*;

fn publish(d: &mut Driver, raw: &str, native: &[&str]) -> (String, Vec<String>) {
    d.refresh(raw);
    let plan = d.send(Command::PlanHostCandidates {
        scope: d.bridge.controller.transaction.scope().into(),
        input: raw.into(),
        english: false,
    });
    ok(&plan);
    let (ticket, count) = plan
        .events
        .iter()
        .find_map(|e| match e {
            Event::ProPlanned {
                ticket, queries, ..
            } => Some((*ticket, queries.len())),
            _ => None,
        })
        .unwrap();
    let mut results = vec![Vec::new(); count];
    if let Some(first) = results.first_mut() {
        *first = native.iter().map(|s| s.to_string()).collect();
    }
    ok(&d.send(Command::PublishPro {
        ticket,
        results,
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
    assert_eq!(snapshot.raw().text(), raw);
    let rows = snapshot
        .candidates()
        .iter()
        .map(|c| {
            assert_ne!(c.text(), raw);
            assert!(c.consume_range().end <= raw.len());
            c.text().to_owned()
        })
        .collect();
    (snapshot.preferred().text().into(), rows)
}

fn driver(platform: Platform) -> Driver {
    let mut d = Driver::new(platform);
    d.bridge.controller.lexicon = std::sync::Arc::new(lexicon::Lexicon::composition_fixture());
    d
}

#[test]
fn tail_completion_uses_only_typed_span_and_expires_on_mismatch() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = driver(platform);
        for (raw, target) in [
            ("woxiangyongpy", "我想用Python"),
            ("dakaigith", "打开GitHub"),
            ("fageiwoem", "发给我email"),
            ("dakaigithub", "打开GitHub"),
            ("dakaigit", "打开Git"),
            ("dakaigith", "打开GitHub"),
            ("yonggithubapi", "用GitHub API"),
            ("yongcompu", "用computer"),
        ] {
            let (_, rows) = publish(
                &mut d,
                raw,
                &["打开", "大", "打", "答", "搭", "达", "带", "代"],
            );
            assert!(rows.iter().take(3).any(|s| s == target), "{raw}: {rows:?}");
            let snap = d.bridge.controller.transaction.snapshot().unwrap();
            assert_eq!(
                snap.candidates()
                    .iter()
                    .find(|c| c.text() == target)
                    .unwrap()
                    .consume_range(),
                0..raw.len()
            );
        }
        for raw in ["dakaigithz", "dakaigithnihao"] {
            assert!(!publish(&mut d, raw, &[])
                .1
                .iter()
                .any(|s| s.contains("GitHub")));
        }
        for raw in [
            "https://github.com",
            "user@github.com",
            "git/v1.2",
            "a_b",
            "iPhone16",
        ] {
            assert!(d
                .bridge
                .controller
                .lexicon
                .composed(raw, &[], true)
                .is_empty());
        }
        d.bridge.executor.assert_zero_violations();
    }
}

#[test]
fn spaced_completion_is_only_written_after_selection_and_raw_remains_literal() {
    for platform in [Platform::Android, Platform::Harmony] {
        for raw_escape in [true, false] {
            let mut d = driver(platform);
            d.bridge.controller.daily.auto_space_letters = true;
            let (_, rows) = publish(&mut d, "dakaigith", &["打开"]);
            assert!(rows.iter().any(|s| s == "打开 GitHub"));
            assert_eq!(d.bridge.executor.writes, 0);
            let snapshot = d.bridge.controller.transaction.snapshot().unwrap();
            let target = if raw_escape {
                snapshot.raw()
            } else {
                snapshot
                    .candidates()
                    .iter()
                    .find(|c| c.text() == "打开 GitHub")
                    .unwrap()
            };
            let candidate = Some(Id(target.id().0));
            let revision = d.revision();
            ok(&d.send(Command::LockAndCommit {
                revision,
                candidate,
                learning: None,
            }));
            assert_eq!(d.bridge.executor.writes, 1);
            assert_eq!(
                d.bridge.executor.documents[&Id(10)],
                if raw_escape {
                    "dakaigith"
                } else {
                    "打开 GitHub"
                }
            );
        }
    }
}

#[test]
#[ignore = "requires generated production lexicon"]
fn installed_mixed_top_three_and_emoji() {
    let assets = std::path::PathBuf::from(std::env::var_os("OPENLESS_IME_TEST_ASSET_DIR").unwrap());
    let mut d = driver(Platform::Android);
    d.bridge.controller.lexicon = lexicon::Lexicon::load(&assets).unwrap();
    for (raw, native) in [
        ("youmeiyou", "有没有"),
        ("jiayou", "加油"),
        ("woaini", "我爱你"),
        ("woheni", "我和你"),
    ] {
        assert_eq!(publish(&mut d, raw, &[native]).0, native);
    }
    d.bridge.controller.pro.config.emoji = true;
    for (input, want) in [
        ("woxiangyongpy", "我想用Python"),
        ("dakaigith", "打开GitHub"),
        ("fageiwoem", "发给我email"),
        ("wohenkaixin", "我很开心😄"),
        ("woaini", "我爱你"),
        ("woheni", "我和你"),
        ("yongcan", "用can"),
        ("dakaiaizhushou", "打开AI助手"),
        ("kaixin", "😄"),
        ("jiayou", "💪"),
        ("xiexie", "🙏"),
        ("ok", "👌"),
    ] {
        let (top, rows) = publish(&mut d, input, &[]);
        println!("{input} preferred={top} {:?}", &rows[..rows.len().min(5)]);
        assert!(rows.iter().take(3).any(|s| s == want), "{input}: {rows:?}");
    }
}

#[test]
fn direct_english_and_pinyin_compete_without_raw_duplication() {
    let mut d = driver(Platform::Android);
    for (raw, target) in [
        ("hello", "hello"),
        ("email", "email"),
        ("bug", "bug"),
        ("wifi", "WiFi"),
        ("ok", "OK"),
        ("iphone", "iPhone"),
        ("macos", "macOS"),
        ("github", "GitHub"),
        ("api", "API"),
        ("chatgpt", "ChatGPT"),
        ("iPHONE", "iPHONE"),
    ] {
        assert_eq!(publish(&mut d, raw, &[raw, "部分"]).0, target, "{raw}");
    }
    for (raw, native) in [
        ("ai", "爱"),
        ("can", "餐"),
        ("he", "和"),
        ("woaini", "我爱你"),
        ("woheni", "我和你"),
        ("youmeiyou", "有没有"),
        ("buguo", "不过"),
    ] {
        assert_eq!(publish(&mut d, raw, &[native]).0, native, "{raw}");
    }
    for (raw, target) in [
        ("yongai", "用AI"),
        ("yongcan", "用can"),
        ("yonghe", "用he"),
        ("yongbug", "用bug"),
    ] {
        let (_, rows) = publish(&mut d, raw, &["用"]);
        assert!(rows.iter().any(|s| s == target), "{raw}: {rows:?}");
    }
}

#[test]
fn emoji_is_opt_in_and_supplemental_even_with_a_full_native_lane() {
    let mut d = driver(Platform::Harmony);
    for (raw, text, emoji) in [
        ("kaixin", "开心", "😄"),
        ("jiayou", "加油", "💪"),
        ("ok", "OK", "👌"),
        ("xiexie", "谢谢", "🙏"),
        ("wohenkaixin", "我很开心", "我很开心😄"),
        ("happy", "happy", "😄"),
    ] {
        let native = [text, "甲", "乙", "丙", "丁", "戊", "己"];
        d.bridge.controller.pro.config.emoji = false;
        assert!(!publish(&mut d, raw, &native).1.iter().any(|s| s == emoji));
        d.bridge.controller.pro.config.emoji = true;
        let (preferred, rows) = publish(&mut d, raw, &native);
        assert_ne!(preferred, emoji);
        assert!(rows.iter().take(5).any(|s| s == emoji), "{raw}: {rows:?}");
    }
    assert!(!publish(&mut d, "bukaixin", &["不开心"])
        .1
        .iter()
        .any(|s| s.contains('😄')));
}

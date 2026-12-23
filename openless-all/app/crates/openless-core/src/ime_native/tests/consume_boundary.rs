use super::*;
use crate::ime_native::tests::fixture;

#[test]
fn full_spellings_win_same_text_over_mixed_initial_consumption() {
    let mut engine = NativeImeEngine::new(Mode::Keys(Scheme::Full), vec![fixture(
        Kind::Pinyin,
        &[
            ("ni hao", "你好", 500),
            ("ni hao", "你号", 10),
            ("zhong guo", "中国", 500),
            ("zi guo", "自国", 10),
            ("wo shen me", "我什么", 500),
            ("wen shi me", "文什么", 10),
            ("dong zi", "动字", 500),
            ("da zi", "打字", 10),
        ],
    )]).unwrap();
    engine.set_models(Models::default());

    for (raw, text, full_end, mixed_end) in [
        ("nhao", "你好", 4, 2),
        ("zguo", "中国", 4, 2),
        ("wshenme", "我什么", 7, 6),
        ("wsme", "我什么", 4, 3),
        ("dzi", "动字", 3, 2),
    ] {
        let scope = ImeTransaction::new(SessionId(901)).scope();
        let policy = PrivacyPolicy { field: FieldKind::Normal, allow_personalization: false };
        let reply = engine.generate_text(raw, "", scope, policy).unwrap();
        let full = reply.choices.iter().position(|c| c.text == text && c.bytes == (0..full_end));
        assert!(full.is_some(), "{raw}: {:?}", reply.choices);
        assert!(reply.choices.iter().any(|c| c.text == text && c.bytes == (0..mixed_end)), "{raw}: {:?}", reply.choices);
        if full_end == raw.len() {
            if full_end == raw.len() {
            assert_eq!(full, Some(0), "{raw}: {:?}", reply.choices);
        }
        }
    }
}

#[test]
fn trailing_partial_syllable_recovers_the_intended_word() {
    // Generic tail completion: the typed suffix ends mid-syllable
    // (zhida aiming at zhi dao, nha at ni hao). The intended word must
    // enter the candidate page as a full-span completion claim through
    // the existing trie -- no word-specific handling anywhere.
    let mut engine = NativeImeEngine::new(FULL, vec![fixture(
        Kind::Pinyin,
        &[
            ("zhi dao", "知道", 501_255),
            ("zhi da", "之大", 400_000),
            ("ni hao", "你好", 332_885),
            ("na ha", "那哈", 300_000),
            ("zhong guo", "中国", 500_000),
            ("zi gu", "自古", 400_000),
            ("te bie", "特别", 501_036),
            ("te bi", "特比", 400_000),
            ("yi jing", "已经", 502_755),
            ("yi ji", "一级", 400_000),
            ("zhi", "知", 100_000),
            ("zhi dao a", "知道啊", 50_000),
        ],
    )])
    .unwrap();
    engine.set_models(Models::default());
    let scope = ImeTransaction::new(SessionId(902)).scope();
    let policy = PrivacyPolicy { field: FieldKind::Normal, allow_personalization: false };
    for (raw, expected) in [
        ("zhida", "知道"),
        ("nha", "你好"),
        ("zgu", "中国"),
        ("tebi", "特别"),
        ("yiji", "已经"),
    ] {
        let reply = engine.generate_text(raw, "", scope, policy).unwrap();
        assert!(
            reply.choices.iter().any(|c| c.text == expected && c.bytes == (0..raw.len())),
            "{raw} -> {expected}: {:?}",
            reply.choices.iter().map(|c| (c.text.as_str(), c.bytes.clone(), c.completion)).collect::<Vec<_>>()
        );
    }
    // Completed full spellings keep their exact (non-completion) lead.
    for (raw, expected) in [("zhidao", "知道"), ("nihao", "你好"), ("zhongguo", "中国")] {
        let reply = engine.generate_text(raw, "", scope, policy).unwrap();
        assert_eq!(reply.choices[0].text, expected, "{raw}");
        assert!(!reply.choices[0].completion, "{raw}");
    }
}

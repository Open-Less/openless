use super::*;

fn long_pack() -> Pack {
    let mut rows = vec![
        ("wo", "我".to_owned(), 10000),
        ("wo", "窝".to_owned(), 500),
        ("hen", "很".to_owned(), 1000),
        ("ming", "明".to_owned(), 1000),
        ("yue", "月".to_owned(), 1000),
        ("bu", "不".to_owned(), 1000),
        ("zhao", "照".to_owned(), 1000),
        ("ni", "你".to_owned(), 1000),
        ("hao", "好".to_owned(), 1000),
        ("wo hen", "我很".to_owned(), 9000),
        ("wo hen", "我恨".to_owned(), 8000),
        ("ni hao", "你好".to_owned(), 9000),
    ];
    for i in 0..40 {
        let ch = char::from_u32(0x4e00 + i).unwrap();
        rows.push((
            "wo hen ming yue bu zhao wo",
            format!("我很明月不照{ch}"),
            100000 - i,
        ));
        rows.push((
            "wo hen ming yue bu zhao wo ni hao",
            format!("我很明月不照{ch}你好"),
            200000 - i,
        ));
    }
    fixture(
        Kind::Pinyin,
        &rows
            .iter()
            .map(|(k, w, f)| (*k, w.as_str(), *f))
            .collect::<Vec<_>>(),
    )
}

#[test]
fn long_predictions_keep_short_words_singles_raw_and_selection_continues() {
    use openless_ime_engine::protocol::FieldKind as EngineField;
    for raw in ["wohenmingyuebuzhaowo", "whmybzw"] {
        for selected in ["我很", "我"] {
            let mut engine = NativeImeEngine::new(FULL, vec![long_pack()]).unwrap();
            engine.set_models(Models::default());
            let mut tx = session(raw);
            let (ticket, reply) = engine
                .query_ranked(&mut tx, &[], &|_, _| 0, EngineField::Normal)
                .unwrap();
            let end = match (raw.len(), selected) {
                (7, "我很") => 2,
                (7, _) => 1,
                (_, "我很") => 5,
                _ => 2,
            };
            assert!(
                reply
                    .choices
                    .iter()
                    .any(|c| c.text == raw && c.bytes == (0..raw.len())),
                "raw missing {raw}"
            );
            assert!(reply
                .choices
                .iter()
                .any(|c| c.bytes.end == raw.len() && c.text.chars().count() >= 5));
            let choice = reply
                .choices
                .iter()
                .find(|c| c.text == selected && c.bytes == (0..end))
                .unwrap_or_else(|| panic!("{raw} {selected}: {:?}", reply.choices));
            let id = choice.id;
            let revision = reply.stamp.revision;
            engine.publish(&mut tx, ticket, reply).unwrap();
            let lock = tx.press(revision, id).unwrap();
            tx.pending_commit(lock).unwrap();
            let Dispatch::Write(write) = tx
                .host_write(tx.scope(), tx.replace_anchor(), Target::Verified)
                .unwrap()
            else {
                panic!()
            };
            assert_eq!(write.text(), selected);
            assert_eq!(
                tx.ack(write.token, WriteResult::Applied).unwrap(),
                Some(0..end)
            );
            let remaining = format!("{}nihao", &raw[end..]);
            tx.refresh(0..0, &remaining, selected, " ").unwrap();
            let (_, next) = engine
                .query_ranked(&mut tx, &[], &|_, _| 0, EngineField::Normal)
                .unwrap();
            assert_eq!(next.raw, remaining);
            assert!(
                next.choices
                    .iter()
                    .any(|c| c.bytes.end == remaining.len() && c.text.ends_with("你好")),
                "{remaining}: {:?}",
                next.choices
            );
            let scope = tx.scope();
            let generated = engine.generate_text(raw, "", scope, tx.policy()).unwrap();
            assert!(generated
                .choices
                .iter()
                .any(|c| c.text == selected && c.bytes == (0..end)));
        }
    }
}

#[test]
fn indexed_search_keeps_edge_generation_bounded_on_ambiguous_input() {
    let pack = fixture(
        Kind::Pinyin,
        &[
            ("a a", "啊啊", 100),
            ("a a a a a a a a", "啊啊啊啊啊啊啊啊", 90),
        ],
    );
    let d = Dictionary::new(vec![pack]);
    for raw in ["aaaaaaaaaaaaaaaa", "zhzhzhzhzhzhzhzh", "whmybzw"] {
        let (_, stamp) = reserve(&mut session(raw), &d, FULL);
        let req = request(raw, stamp);
        let (edges, _) = phonetic::scan(&req, &d, 0);
        assert!(edges.len() <= 512, "{}", edges.len());
        let mut cache = Default::default();
        let first = decode(&req, &d, &mut cache).unwrap();
        let second = decode(&req, &d, &mut cache).unwrap();
        assert_eq!(first.choices, second.choices);
        assert_eq!(cache.reused, raw.len());
    }
}

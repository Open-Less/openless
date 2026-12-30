use super::*;
use crate::ime_context_lexicon::{LexiconHit, Source};
use crate::ime_learning::Semantics;
use std::fs;
use tx::{Candidate, CandidateSource, Dispatch, LearningSample, SessionId, Target, WriteResult};

fn editor(field: FieldKind, personal: bool) -> ImeTransaction {
    let mut ime = ImeTransaction::new(SessionId(42));
    ime.enter_editor(
        PrivacyPolicy {
            field,
            allow_personalization: personal,
        },
        Target::Verified,
    )
    .unwrap();
    ime.refresh(0..0, "nihao", "", "").unwrap();
    ime
}

fn candidates() -> [RerankCandidate; 3] {
    let mut native = RerankCandidate::new(1, "你好", Origin::Local);
    native.native = Some(NativeEvidence {
        rank: 0,
        consume_start: 0,
        consume_end: 5,
    });
    [
        native,
        RerankCandidate::new(2, "。您好！", Origin::Touch),
        RerankCandidate::raw("nihao"),
    ]
}

fn rank(
    store: &LearningStore,
    ime: &ImeTransaction,
    candidates: &[RerankCandidate],
    live: &LiveContext<'_>,
) -> FusedRanking {
    store
        .rank_fused(
            ime,
            &RerankRequest {
                input: "nihao",
                candidates,
                signals: &Signals::restricted(ime.policy()),
            },
            live,
        )
        .unwrap()
}

fn publish(ime: &mut ImeTransaction, ranking: &FusedRanking) -> u64 {
    let ticket = ime.reserve_candidates(CandidateSource::Local).unwrap();
    ime.publish(
        ticket,
        ranking
            .output
            .ranked
            .iter()
            .filter(|c| c.id != 0)
            .map(|c| Candidate::new(CandidateId(c.id), c.text.clone(), 0..5))
            .collect(),
    )
    .unwrap();
    ime.snapshot().unwrap().candidate_revision()
}

fn ack(ime: &mut ImeTransaction, lock: PressLock, result: WriteResult) -> Option<LearningSample> {
    ime.pending_commit(lock).unwrap();
    let Dispatch::Write(write) = ime
        .host_write(ime.scope(), ime.replace_anchor(), Target::Verified)
        .unwrap()
    else {
        panic!()
    };
    ime.ack(write.token, result).unwrap();
    ime.take_learning()
}

struct Rejections;
impl RejectionLookup for Rejections {
    fn rejection_count(&self, _: &str, word: &str) -> u32 {
        u32::from(word == "。您好！")
    }
}

#[test]
fn all_eight_dimensions_have_independent_contributions() {
    let mut ime = editor(FieldKind::Normal, true);
    let mut store = LearningStore::new(1, 1).unwrap();
    let rows = candidates();
    let output = rank(&store, &ime, &rows, &LiveContext::default());
    let rev = publish(&mut ime, &output);
    let lock = ime.press(rev, CandidateId(2)).unwrap();
    let sample = ack(&mut ime, lock, WriteResult::Applied).unwrap();
    store
        .record(
            sample,
            &ime,
            Semantics::Association {
                previous: "前文".into(),
            },
        )
        .unwrap();
    ime.refresh(0..0, "nihao", "", "").unwrap();
    let hits = [LexiconHit {
        text: rows[1].text.clone(),
        source: Source::Contacts,
        sources: vec![Source::Contacts],
        strength: 1,
    }];
    let signals = Signals::new(ime.policy(), Some("前文"), None, Some(&Rejections))
        .with_context_lexicon(&hits);
    let request = RerankRequest {
        input: "nihao",
        candidates: &rows,
        signals: &signals,
    };
    let ranking = store
        .rank_fused(
            &ime,
            &request,
            &LiveContext {
                tap_proximity: Some(&[(CandidateId(2), 0.8)]),
                app_context: Some(AppContext {
                    package: Some("local.chat"),
                    scene: AppScene::Chat,
                }),
                cursor_context: Some(CursorContext {
                    before: "原句。",
                    after: "！后文",
                }),
            },
        )
        .unwrap();
    let candidate = ranking.output.ranked.iter().find(|c| c.id == 2).unwrap();
    let features = &candidate.explanation.features;
    assert_eq!(
        features.iter().map(|f| f.value).collect::<Vec<_>>(),
        [200, 250, 850, -1000, 800, 1000, -1000, -1000]
    );
    assert_eq!(
        features.iter().map(|f| f.contribution).sum::<i64>(),
        candidate.score
    );
    assert_eq!(candidate.score, 82_500);
    assert!(candidate.explanation.rejected);
}

#[test]
fn tap_neighbor_and_scene_can_change_the_top_row() {
    let ime = editor(FieldKind::Normal, true);
    let store = LearningStore::new(1, 1).unwrap();
    let mut rows = candidates();
    let top = |rows: &[RerankCandidate], live: &LiveContext<'_>| {
        rank(&store, &ime, rows, live).output.ranked[0].id
    };
    assert_eq!(top(&rows, &LiveContext::default()), 1);
    assert_eq!(
        top(
            &rows,
            &LiveContext {
                tap_proximity: Some(&[(CandidateId(1), f32::NAN), (CandidateId(2), 7.)]),
                ..Default::default()
            }
        ),
        1
    );
    rows[0].native = None;
    assert_eq!(
        top(
            &rows,
            &LiveContext {
                tap_proximity: Some(&[(CandidateId(2), 0.95)]),
                ..Default::default()
            }
        ),
        2
    );
    rows[1] = RerankCandidate::new(2, "parse_arg", Origin::Local);
    assert_eq!(top(&rows, &LiveContext::default()), 1);
    assert_eq!(
        top(
            &rows,
            &LiveContext {
                app_context: Some(AppContext {
                    package: None,
                    scene: AppScene::Code
                }),
                ..Default::default()
            }
        ),
        2
    );
    assert_eq!(app_score(AppScene::Email, "x", "me@example.com"), 1.);
    assert_eq!(app_score(AppScene::Url, "x", "https://example.com"), 1.);
    assert_eq!(app_score(AppScene::Search, "query", "QUERY"), 1.);
}

#[test]
fn both_cursor_boundaries_change_ranking_for_middle_insertions() {
    let ime = editor(FieldKind::Normal, true);
    let store = LearningStore::new(1, 1).unwrap();
    let rows = [
        RerankCandidate::new(1, "。语句！", Origin::Local),
        RerankCandidate::new(2, "语句", Origin::Local),
        RerankCandidate::raw("nihao"),
    ];
    assert_eq!(
        rank(&store, &ime, &rows, &LiveContext::default())
            .output
            .ranked[0]
            .id,
        1
    );
    for (before, after) in [("前文。", ""), ("", "！后文")] {
        let live = LiveContext {
            cursor_context: Some(CursorContext { before, after }),
            ..Default::default()
        };
        assert_eq!(rank(&store, &ime, &rows, &live).output.ranked[0].id, 2);
    }
}

struct TestDir(PathBuf);
impl TestDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("openless-fusion-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn path(&self) -> PathBuf {
        self.0.join("weights.bin")
    }
}
impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn explicit_applied_alternative_learns_and_undo_last_restores_disk() {
    let dir = TestDir::new();
    let file = dir.path();
    let mut store = LearningStore::new(1, 1).unwrap();
    store.enable_fusion(&file).unwrap();
    let mut ime = editor(FieldKind::Normal, true);
    let rows = candidates();
    let live = LiveContext {
        tap_proximity: Some(&[(CandidateId(2), 0.8)]),
        ..Default::default()
    };
    for (id, fused_press, paused) in [
        (1, true, false),
        (2, false, false),
        (2, true, true),
        (2, true, false),
    ] {
        ime.refresh(0..0, "nihao", "", "").unwrap();
        let ranking = rank(&store, &ime, &rows, &live);
        let rev = publish(&mut ime, &ranking);
        let lock = if fused_press {
            ranking.press(&ime, rev, CandidateId(id))
        } else {
            ime.press(rev, CandidateId(id))
        }
        .unwrap();
        store.pause_fusion(paused); // Also enforces a pause between press and acknowledgement.
        let sample = ack(&mut ime, lock, WriteResult::Applied).unwrap();
        store.record(sample, &ime, Semantics::FrequentWord).unwrap();
        if id == 1 || !fused_press || paused {
            assert_eq!(store.fusion_weights(), DEFAULT_WEIGHTS);
            assert!(!file.exists());
        }
        store.pause_fusion(false);
    }
    let learned = store.fusion_weights();
    assert!(learned[0] < DEFAULT_WEIGHTS[0] && learned[4] > DEFAULT_WEIGHTS[4]);
    assert!(learned[4] - DEFAULT_WEIGHTS[4] < LR);
    assert_eq!(fs::metadata(&file).unwrap().len(), 32);
    assert_eq!(Model::open(&file).unwrap().weights(), learned);
    assert_eq!(store.undo_last(), Ok(true));
    assert_eq!(store.fusion_weights(), DEFAULT_WEIGHTS);
    assert_eq!(Model::open(&file).unwrap().weights(), DEFAULT_WEIGHTS);
}

#[test]
fn third_choice_trains_only_after_applied_and_against_the_displayed_top() {
    let dir = TestDir::new();
    let mut store = LearningStore::new(1, 1).unwrap();
    store.enable_fusion(&dir.path()).unwrap();
    let mut ime = editor(FieldKind::Normal, true);
    let [first, third, raw] = candidates();
    let mut second = RerankCandidate::new(3, "好啊", Origin::Local);
    second.native = first.native.map(|mut evidence| {
        evidence.rank = 1;
        evidence
    });
    let rows = [first, second, third, raw];
    let live = LiveContext::default();
    let ranking = rank(&store, &ime, &rows, &live);
    assert_eq!(ranking.output.ranked[2].id, 2);
    let revision = publish(&mut ime, &ranking);
    let lock = ranking.press(&ime, revision, CandidateId(2)).unwrap();
    assert!(ack(&mut ime, lock, WriteResult::NotApplied).is_none());
    assert!(!dir.path().exists());

    ime = editor(FieldKind::Normal, true);
    let ranking = rank(&store, &ime, &rows, &live);
    let ticket = ime.reserve_candidates(CandidateSource::Local).unwrap();
    ime.publish(
        ticket,
        vec![
            Candidate::new(CandidateId(3), "好啊".into(), 0..5),
            Candidate::new(CandidateId(2), rows[2].text.clone(), 0..5),
        ],
    )
    .unwrap();
    let revision = ime.snapshot().unwrap().candidate_revision();
    let lock = ranking.press(&ime, revision, CandidateId(2)).unwrap();
    let sample = ack(&mut ime, lock, WriteResult::Applied).unwrap();
    assert!(sample.fusion_difference.is_none());
    store.record(sample, &ime, Semantics::FrequentWord).unwrap();
    assert!(!dir.path().exists());

    ime.refresh(0..0, "nihao", "", "").unwrap();
    let ranking = rank(&store, &ime, &rows, &live);
    let revision = publish(&mut ime, &ranking);
    let lock = ranking.press(&ime, revision, CandidateId(2)).unwrap();
    let sample = ack(&mut ime, lock, WriteResult::Applied).unwrap();
    store.record(sample, &ime, Semantics::FrequentWord).unwrap();
    assert!(store.fusion_weights()[0] < DEFAULT_WEIGHTS[0]);
}

#[test]
fn pairwise_margin_improves_and_every_axis_is_clamped() {
    let dir = TestDir::new();
    let mut model = Model::open(&dir.path()).unwrap();
    let difference = [-0.1, 0., 0., 0., 0.13, 0., 0., 0.];
    assert!(dot(model.weights(), difference) < 0.);
    for sequence in 1..=100 {
        model
            .learn(
                EventId {
                    replica: 1,
                    sequence,
                },
                difference,
            )
            .unwrap();
    }
    assert!(dot(model.weights(), difference) > 0.);
    assert_eq!(step(DEFAULT_WEIGHTS, [100.; 8]), MAX_WEIGHTS);
    assert_eq!(step(DEFAULT_WEIGHTS, [-100.; 8]), MIN_WEIGHTS);
    let bytes = [
        f32::INFINITY,
        f32::NAN,
        999.,
        -999.,
        999.,
        -999.,
        999.,
        -999.,
    ]
    .into_iter()
    .flat_map(f32::to_le_bytes)
    .collect::<Vec<_>>();
    fs::write(dir.path(), bytes).unwrap();
    assert_eq!(
        Model::open(&dir.path()).unwrap().weights(),
        [
            DEFAULT_WEIGHTS[0],
            DEFAULT_WEIGHTS[1],
            MAX_WEIGHTS[2],
            MIN_WEIGHTS[3],
            MAX_WEIGHTS[4],
            MIN_WEIGHTS[5],
            MAX_WEIGHTS[6],
            MIN_WEIGHTS[7]
        ]
    );
    fs::write(dir.path(), [0; 33]).unwrap();
    assert_eq!(
        Model::open(&dir.path()).err().unwrap().kind(),
        io::ErrorKind::InvalidData
    );
}

#[test]
fn sensitive_fields_and_password_scene_drop_live_signals_and_feedback() {
    let dir = TestDir::new();
    let mut store = LearningStore::new(1, 1).unwrap();
    store.enable_fusion(&dir.path()).unwrap();
    let rows = candidates();
    let mut ime = editor(FieldKind::Normal, true);
    let live = LiveContext {
        tap_proximity: Some(&[(CandidateId(2), 1.)]),
        app_context: Some(AppContext {
            package: None,
            scene: AppScene::Password,
        }),
        cursor_context: Some(CursorContext {
            before: "。",
            after: "！",
        }),
    };
    let ranking = rank(&store, &ime, &rows, &live);
    assert!(ranking.rows.is_empty());
    assert!(ranking
        .output
        .ranked
        .iter()
        .all(|c| c.explanation.features[1..].iter().all(|f| f.value == 0)));
    let revision = publish(&mut ime, &ranking);
    let lock = ranking.press(&ime, revision, CandidateId(2)).unwrap();
    assert!(ack(&mut ime, lock, WriteResult::Applied).is_none());
    assert!(!dir.path().exists());
    for field in [FieldKind::Password, FieldKind::Unknown] {
        let ime = editor(field, true);
        let ranking = rank(
            &store,
            &ime,
            &rows,
            &LiveContext {
                app_context: None,
                ..live
            },
        );
        assert!(ranking.rows.is_empty());
        assert!(ranking
            .output
            .ranked
            .iter()
            .all(|c| c.explanation.features[1..].iter().all(|f| f.value == 0)));
    }
}

#[test]
fn model_save_reopens_bare_relative_filename() {
    let path = PathBuf::from(format!("openless-fusion-{}.bin", uuid::Uuid::new_v4()));
    let model = Model::open(&path).unwrap();
    let weights = MIN_WEIGHTS;
    let result = model.save(weights).and_then(|()| Model::open(&path));
    crate::fs_ops::remove_file(&path).unwrap();
    assert_eq!(result.unwrap().weights(), weights);
}

#[test]
fn model_save_propagates_directory_sync_failure_after_publication() {
    let dir = TestDir::new();
    let path = dir.path();
    let model = Model::open(&path).unwrap();
    model.save(DEFAULT_WEIGHTS).unwrap();
    let error = model
        .save_with_directory_sync(MIN_WEIGHTS, |parent| {
            assert_eq!(parent, dir.0);
            assert_eq!(Model::open(&path).unwrap().weights(), MIN_WEIGHTS);
            Err(io::Error::other("injected directory sync failure"))
        })
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Other);
    assert_eq!(error.to_string(), "injected directory sync failure");
    assert_eq!(Model::open(&path).unwrap().weights(), MIN_WEIGHTS);
    assert_eq!(crate::fs_ops::metadata(&path).unwrap().len(), 32);
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
}

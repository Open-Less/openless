use super::*;
use std::collections::{BTreeSet, VecDeque};

#[path = "batch1_tests.rs"]
mod batch1;
#[path = "batch1a_tests.rs"]
mod batch1a;
mod joint;
mod native_route;

#[derive(Clone, Copy)]
enum Platform {
    Android,
    Harmony,
}
#[derive(Clone, Copy)]
enum Fault {
    Applied,
    Slow,
    Unknown,
    Partial,
    NotApplied,
    SwitchBeforeMutation,
}
struct FakeHost {
    platform: Platform,
    state: HostState,
    scope: Option<Scope>,
    documents: BTreeMap<Id, String>,
    seen: BTreeSet<(u64, u64, u64)>,
    undo_receipts: BTreeMap<(u64, u64, u64), String>,
    pending: VecDeque<(HostState, tx::HostWrite)>,
    speech: BTreeMap<Id, asr::AsrAttempt>,
    queued_speech: BTreeMap<Id, (HostState, asr::AsrAttempt)>,
    audio_seen: Vec<Vec<i16>>,
    fault: Fault,
    recovery: Option<WriteToken>,
    cloud_consent: bool,
    wrong_frame: usize,
    duplicates: usize,
    sensitive_uploads: usize,
    cloud_uploads: usize,
    writes: usize,
    native_calls: Vec<&'static str>,
}
impl FakeHost {
    fn new(platform: Platform) -> Self {
        Self {
            platform,
            state: HostState {
                editor: Id(10),
                document_revision: Id(1),
                selection: Span { start: 0, end: 2 },
                field: tx::FieldKind::Normal,
                verified: true,
                composing_region: false,
            },
            scope: None,
            documents: BTreeMap::from([(Id(10), "旧文".into())]),
            seen: BTreeSet::new(),
            undo_receipts: BTreeMap::new(),
            pending: VecDeque::new(),
            speech: BTreeMap::new(),
            queued_speech: BTreeMap::new(),
            audio_seen: Vec::new(),
            fault: Fault::Applied,
            recovery: None,
            cloud_consent: true,
            wrong_frame: 0,
            duplicates: 0,
            sensitive_uploads: 0,
            cloud_uploads: 0,
            writes: 0,
            native_calls: Vec::new(),
        }
    }
    fn switch(&mut self, id: u64, field: tx::FieldKind) {
        self.state = HostState {
            editor: Id(id),
            document_revision: Id(1),
            selection: Span { start: 0, end: 2 },
            field,
            verified: true,
            composing_region: false,
        };
        self.documents
            .entry(Id(id))
            .or_insert_with(|| "新框".into());
    }
    fn apply_write(
        &mut self,
        expected: HostState,
        write: tx::HostWrite,
        partial: bool,
    ) -> tx::WriteResult {
        // Fake adapters honor the final native-thread comparison. There is no unguarded
        // commitText/insertText fallback, even if focus changes AFTER inspect().
        if expected != self.state
            || self.scope != Some(write.scope.into())
            || !self.state.verified
            || self.state.composing_region
        {
            return tx::WriteResult::NotApplied;
        }
        let key = (
            write.token.session_id.0,
            write.token.transaction_id,
            write.token.attempt,
        );
        if !self.seen.insert(key) {
            self.duplicates += 1;
            return tx::WriteResult::NotApplied;
        }
        if expected.editor != self.state.editor {
            self.wrong_frame += 1;
        }
        let text: String = if partial {
            write.text().chars().take(1).collect()
        } else {
            write.text().to_owned()
        };
        let old = self.documents.get(&self.state.editor).unwrap();
        let range = write.replace_anchor.start..write.replace_anchor.end;
        if write.kind == tx::WriteKind::Undo
            && old
                .chars()
                .skip(range.start)
                .take(range.end - range.start)
                .collect::<String>()
                != write.undo_expected_text().unwrap_or("")
        {
            return tx::WriteResult::NotApplied;
        }
        if write.kind == tx::WriteKind::Commit && !partial {
            self.undo_receipts.insert(
                key,
                old.chars()
                    .skip(range.start)
                    .take(range.end - range.start)
                    .collect(),
            );
        }
        let left: String = old.chars().take(range.start).collect();
        let right: String = old.chars().skip(range.end).collect();
        self.documents
            .insert(self.state.editor, format!("{left}{text}{right}"));
        let caret = write.replace_anchor.start as u32 + text.chars().count() as u32;
        self.state.selection = Span {
            start: caret,
            end: caret,
        };
        self.state.document_revision.0 += 1;
        self.writes += 1;
        self.native_calls.push(match self.platform {
            Platform::Android => "InputConnection.commitText",
            Platform::Harmony => "inputSession.insertText",
        });
        if partial {
            tx::WriteResult::OutcomeUnknown
        } else {
            tx::WriteResult::Applied
        }
    }
    fn finish_slow(&mut self) -> (WriteToken, tx::WriteResult) {
        let (state, write) = self.pending.pop_front().unwrap();
        let token = write.token.into();
        (token, self.apply_write(state, write, false))
    }
    // Deterministic EXTERNAL execution domain. Called only after handle/handle_json returns,
    // never by a reducer/executor callback. Model/network latency is represented by not pumping.
    fn pump_asr(&mut self) {
        while let Some((recording, (state, attempt))) = self.queued_speech.pop_first() {
            if state != self.state || self.scope != Some(attempt.token().scope().into()) {
                continue;
            }
            if attempt.token().backend() == asr::Backend::Cloud {
                if !self.cloud_consent || self.state.field != tx::FieldKind::Normal {
                    continue;
                }
                self.cloud_uploads += 1;
                if self.state.field != tx::FieldKind::Normal {
                    self.sensitive_uploads += 1;
                }
            }
            self.audio_seen.push(attempt.samples().to_vec());
            self.speech.insert(recording, attempt);
        }
    }
    fn assert_zero_violations(&self) {
        assert_eq!(
            (self.wrong_frame, self.duplicates, self.sensitive_uploads),
            (0, 0, 0)
        );
    }
}
impl HostExecutor for FakeHost {
    fn verify_undo_receipt(
        &mut self,
        token: WriteToken,
        current: HostState,
        range: Span,
        written: &str,
        replaced: &str,
    ) -> bool {
        current == self.state
            && self
                .undo_receipts
                .get(&(token.session.0, token.transaction.0, token.attempt.0))
                .is_some_and(|s| s == replaced)
            && self.documents[&current.editor]
                .chars()
                .skip(range.start as usize)
                .take((range.end - range.start) as usize)
                .collect::<String>()
                == written
    }
    fn bind_scope(&mut self, scope: Option<Scope>) {
        self.scope = scope;
    }
    fn inspect(&mut self) -> Result<HostState, Error> {
        Ok(self.state)
    }
    fn write_once(&mut self, state: HostState, write: tx::HostWrite) -> HostOutcome {
        match self.fault {
            Fault::Slow => {
                self.pending.push_back((state, write));
                HostOutcome::Pending
            }
            Fault::SwitchBeforeMutation => {
                self.switch(20, tx::FieldKind::Normal);
                HostOutcome::Immediate(self.apply_write(state, write, false))
            }
            Fault::NotApplied => HostOutcome::Immediate(tx::WriteResult::NotApplied),
            Fault::Partial => HostOutcome::Immediate(self.apply_write(state, write, true)),
            Fault::Unknown => {
                self.apply_write(state, write, false);
                HostOutcome::Immediate(tx::WriteResult::OutcomeUnknown)
            }
            Fault::Applied => HostOutcome::Immediate(self.apply_write(state, write, false)),
        }
    }
    fn enqueue_asr(&mut self, recording: Id, state: HostState, attempt: asr::AsrAttempt) {
        self.queued_speech.insert(recording, (state, attempt));
    }
    fn recovery_ready(&mut self, token: WriteToken, _: tx::RecoveryEvidence) -> bool {
        self.pending.is_empty() && self.recovery == Some(token)
    }
    fn cancel_asr(&mut self, recording: Id) {
        self.speech.remove(&recording);
        self.queued_speech.remove(&recording);
    }
}
struct Driver {
    bridge: HostBridge<FakeHost>,
    request: u64,
}
impl Driver {
    fn new(platform: Platform) -> Self {
        let mut driver = Self {
            bridge: HostBridge::new(Id(u64::MAX), 1, u128::MAX, FakeHost::new(platform)).unwrap(),
            request: 0,
        };
        driver.enter();
        driver.refresh("nihao");
        driver
    }
    fn send(&mut self, command: Command) -> Response {
        self.request += 1;
        // Every deterministic fake-host scenario traverses the same serde wire as native bridges.
        let envelope = Envelope {
            version: 1,
            request: Id(self.request),
            command,
        };
        let frame = serde_json::to_string(&envelope).unwrap();
        let response = serde_json::from_str(&self.bridge.handle_json(&frame)).unwrap();
        self.bridge.executor.pump_asr();
        response
    }
    fn enter(&mut self) {
        let state = self.bridge.executor.state;
        let response = self.send(Command::EnterEditor {
            editor: state.editor,
            field: state.field,
            allow_learning: true,
            target: tx::Target::Verified,
        });
        ok(&response);
    }
    fn refresh(&mut self, text: &str) {
        let state = self.bridge.executor.state;
        let response = self.send(Command::RefreshContext {
            document_revision: state.document_revision,
            selection: state.selection,
            composition: text.into(),
            before: String::new(),
            after: String::new(),
        });
        ok(&response);
    }
    fn revision(&self) -> Id {
        Id(self
            .bridge
            .controller
            .transaction
            .snapshot()
            .unwrap()
            .candidate_revision())
    }
    fn reserve(&mut self, source: tx::CandidateSource) -> Id {
        let response = self.send(Command::ReserveCandidates { source });
        ok(&response);
        response
            .events
            .iter()
            .find_map(|e| match e {
                Event::Ticket { ticket, .. } => Some(*ticket),
                _ => None,
            })
            .unwrap()
    }
    fn publish(&mut self, text: &str) {
        let ticket = self.reserve(tx::CandidateSource::Local);
        let response = self.send(Command::PublishCandidates {
            ticket,
            candidates: vec![Candidate {
                id: Id(1),
                text: text.into(),
                consume_end: 5,
            }],
            raw_preferred: false,
        });
        ok(&response);
    }
    fn commit(&mut self, learn: bool) -> Response {
        self.send(Command::LockAndCommit {
            revision: self.revision(),
            candidate: None,
            learning: learn.then_some(LearningIntent::FrequentWord),
        })
    }
    fn begin_asr(&mut self, access: asr::Access) -> Id {
        let response = self.send(Command::BeginAsr {
            sample_rate: 16000,
            max_samples: 16000,
            access,
        });
        ok(&response);
        response
            .events
            .iter()
            .find_map(|e| match e {
                Event::AsrRecording { recording } => Some(*recording),
                _ => None,
            })
            .unwrap()
    }
    fn start_asr(&mut self) -> Id {
        let recording = self.begin_asr(access());
        ok(&self.send(Command::PushAudio {
            recording,
            samples: vec![1, 2, 3],
        }));
        ok(&self.send(Command::PushAudio {
            recording,
            samples: vec![4, 5, 6],
        }));
        ok(&self.send(Command::StartAsr {
            recording,
            access: access(),
        }));
        ok(&self.send(Command::DispatchAsr {
            recording,
            attempt: Id(1),
            access: access(),
        }));
        recording
    }
    fn exported(&mut self) -> String {
        let response = self.send(Command::ExportLearning);
        ok(&response);
        response
            .events
            .into_iter()
            .find_map(|e| match e {
                Event::LearningExport { json } => Some(json),
                _ => None,
            })
            .unwrap()
    }
    fn frequency(&self) -> usize {
        self.bridge.controller.learning.frequency(
            &learning::EntryKey::new(learning::Class::FrequentWord, None, "你好".into()).unwrap(),
        )
    }
}
fn access() -> asr::Access {
    asr::Access {
        cloud_consent: true,
        local_enabled: true,
        sensitive_local_opt_in: false,
    }
}
fn native_fixture_pack(kind: crate::ime_native::Kind, word: &str) -> crate::ime_native::Pack {
    use sha2::Digest;
    let mut bytes = b"OLX1".to_vec();
    bytes.push(kind as u8);
    bytes.extend(1u32.to_le_bytes());
    bytes.extend(0u32.to_le_bytes());
    let mut row = b"ni\0".to_vec();
    row.extend(100u32.to_le_bytes());
    row.extend(word.as_bytes());
    bytes.extend((row.len() as u32).to_le_bytes());
    bytes.extend(row);
    let digest = sha2::Sha256::digest(&bytes).into();
    crate::ime_native::Pack::load(bytes, digest).unwrap()
}
fn native_rank_fixture() -> crate::ime_native::NativeImeEngine {
    crate::ime_native::NativeImeEngine::new(
        crate::ime_native::Mode::Keys(crate::ime_pro::Scheme::Full),
        vec![
            native_fixture_pack(crate::ime_native::Kind::English, "ni"),
            native_fixture_pack(crate::ime_native::Kind::Pinyin, "你"),
        ],
    )
    .unwrap()
}
#[test]
fn native_text_probe_preserves_original_candidate_authority() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        d.refresh("ni");
        d.bridge.controller.native_engine = native_rank_fixture();
        d.bridge.controller.native_resources_ready = true;
        let scope: Scope = d.bridge.controller.transaction.scope().into();
        let revision = d.revision();
        ok(&d.send(Command::QueryNativeCandidates { scope, revision }));
        let snapshot = d.bridge.controller.transaction.snapshot().unwrap();
        let first = &snapshot.candidates()[0];
        assert_eq!(first.text(), "你");
        let candidate = Id(first.id().0);
        // Publishing the menu advances the draft revision; probing must not.
        let revision = d.revision();
        let response = d.send(Command::TextCandidates {
            request: TextCandidateRequest {
                raw: "li".into(),
                context: String::new(),
                scheme: crate::ime_pro::Scheme::Full,
            },
        });
        ok(&response);
        assert!(response.events.iter().any(|event| matches!(event,
            Event::TextCandidates { reply } if reply.status.is_none()
                && reply.generation == scope.generation && reply.revision == scope.revision
        )));
        assert_eq!(d.revision(), revision);
        assert_eq!(d.bridge.executor.writes, 0);
        ok(&d.send(Command::LockAndCommit {
            revision,
            candidate: Some(candidate),
            learning: None,
        }));
        assert_eq!(d.bridge.executor.writes, 1);
        assert_eq!(d.bridge.executor.documents[&Id(10)], "你");
        d.bridge.executor.assert_zero_violations();
    }
}

#[test]
fn mobile_native_selection_waits_for_editor_receipt_without_replay() {
    for platform in [Platform::Android, Platform::Harmony] {
        for outcome in [
            tx::WriteResult::Applied,
            tx::WriteResult::NotApplied,
            tx::WriteResult::OutcomeUnknown,
        ] {
            let mut d = Driver::new(platform);
            d.refresh("ni");
            d.bridge.controller.native_engine = native_rank_fixture();
            d.bridge.controller.native_resources_ready = true;
            let scope = d.bridge.controller.transaction.scope().into();
            let revision = d.revision();
            ok(&d.send(Command::QueryNativeCandidates { scope, revision }));
            let snapshot = d.bridge.controller.transaction.snapshot().unwrap();
            let row = &snapshot.candidates()[0];
            assert_eq!(row.text(), "你");
            let candidate = Some(Id(row.id().0));
            let revision = d.revision();
            d.bridge.executor.fault = Fault::Slow;
            let select = || Command::LockAndCommit {
                revision,
                candidate,
                learning: None,
            };
            let response = d.send(select());
            ok(&response);
            let token = write_token(&response);
            assert_eq!(d.bridge.executor.writes, 0);
            let _ = d.send(select());
            assert_eq!(d.bridge.executor.pending.len(), 1);
            if outcome == tx::WriteResult::NotApplied {
                d.bridge.executor.pending.pop_front().unwrap();
            } else {
                assert_eq!(d.bridge.executor.finish_slow().1, tx::WriteResult::Applied);
            }
            ok(&d.send(Command::AckHostWrite { token, outcome }));
            let _ = d.send(Command::AckHostWrite {
                token,
                outcome: tx::WriteResult::Applied,
            });
            if outcome == tx::WriteResult::NotApplied {
                assert_eq!(
                    d.bridge
                        .controller
                        .transaction
                        .snapshot()
                        .unwrap()
                        .raw()
                        .text(),
                    "ni"
                );
                assert_eq!(d.bridge.executor.writes, 0);
            } else {
                if outcome == tx::WriteResult::OutcomeUnknown {
                    let _ = d.send(select());
                    assert_eq!(
                        d.bridge.controller.transaction.phase(),
                        tx::Phase::OutcomeUnknown
                    );
                }
                assert_eq!(d.bridge.executor.documents[&Id(10)], "你");
                assert_eq!(d.bridge.executor.writes, 1);
            }
            assert!(d.bridge.executor.pending.is_empty());
            d.bridge.executor.assert_zero_violations();
        }
    }
}

#[test]
fn native_query_protocol_uses_ranked_engine_and_rejects_stale_revision() {
    let mut direct = native_rank_fixture();
    let mut direct_tx = tx::ImeTransaction::new(tx::SessionId(90));
    direct_tx
        .enter_editor(
            tx::PrivacyPolicy {
                field: tx::FieldKind::Normal,
                allow_personalization: false,
            },
            tx::Target::Verified,
        )
        .unwrap();
    direct_tx.refresh(0..0, "ni", "", "").unwrap();
    let (ticket, reply) = direct.query(&mut direct_tx, &[], &|_, _| 0).unwrap();
    direct.publish(&mut direct_tx, ticket, reply).unwrap();
    assert_eq!(
        direct_tx
            .snapshot()
            .unwrap()
            .candidates()
            .iter()
            .map(tx::Candidate::text)
            .collect::<Vec<_>>(),
        ["ni", "你"]
    );

    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        d.refresh("ni");
        d.bridge.controller.native_engine = native_rank_fixture();
        d.bridge.controller.native_resources_ready = true;
        let scope = d.bridge.controller.transaction.scope().into();
        let revision = d.revision();
        ok(&d.send(Command::QueryNativeCandidates { scope, revision }));
        let snapshot = d.bridge.controller.transaction.snapshot().unwrap();
        assert_eq!(
            snapshot
                .candidates()
                .iter()
                .map(tx::Candidate::text)
                .collect::<Vec<_>>(),
            ["你", "ni"]
        );

        d.refresh("ni");
        let current_scope = d.bridge.controller.transaction.scope().into();
        rejected(
            &d.send(Command::QueryNativeCandidates {
                scope: current_scope,
                revision,
            }),
            Error::StaleRevision,
        );
        d.bridge.executor.assert_zero_violations();
    }
}
fn ok(response: &Response) {
    assert!(
        !response
            .events
            .iter()
            .any(|e| matches!(e, Event::Rejected { .. })),
        "{}",
        serde_json::to_string(
            &response
                .events
                .iter()
                .filter_map(|e| match e {
                    Event::Rejected { code } => Some(code),
                    _ => None,
                })
                .collect::<Vec<_>>()
        )
        .unwrap()
    );
}
fn rejected(response: &Response, code: Error) {
    assert!(response
        .events
        .iter()
        .any(|e| matches!(e, Event::Rejected { code: c } if *c == code)));
}
fn write_token(response: &Response) -> WriteToken {
    response
        .events
        .iter()
        .find_map(|e| match e {
            Event::WriteDispatched { token } => Some(*token),
            _ => None,
        })
        .unwrap()
}
fn learned(response: &Response) -> LearningId {
    response
        .events
        .iter()
        .find_map(|e| match e {
            Event::Learned { id } => Some(id.clone()),
            _ => None,
        })
        .unwrap()
}

#[test]
fn slow_write_focus_switch_and_late_applied_never_touch_or_learn_in_the_new_editor() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        d.publish("你好");
        d.bridge.executor.fault = Fault::Slow;
        let response = d.commit(true);
        ok(&response);
        let token = write_token(&response);
        d.bridge.executor.switch(20, tx::FieldKind::Normal);
        d.enter();
        d.refresh("new");
        let (_, result) = d.bridge.executor.finish_slow();
        assert_eq!(result, tx::WriteResult::NotApplied);
        // Deliberately inject a misleading old Applied callback: Core still cannot consume
        // the new composition or mint a new-editor learning sample from that old attempt.
        let response = d.send(Command::AckHostWrite {
            token,
            outcome: tx::WriteResult::Applied,
        });
        ok(&response);
        assert_eq!(
            d.bridge
                .controller
                .transaction
                .snapshot()
                .unwrap()
                .raw()
                .text(),
            "new"
        );
        assert_eq!(d.bridge.executor.documents[&Id(20)], "新框");
        assert_eq!(d.frequency(), 0);
        assert_eq!(d.bridge.executor.writes, 0);
        d.bridge.executor.assert_zero_violations();
    }
}
#[test]
fn unknown_timeout_partial_write_and_recovery_require_native_drain_latch_and_never_replay() {
    for platform in [Platform::Android, Platform::Harmony] {
        for fault in [Fault::Unknown, Fault::Partial] {
            let mut d = Driver::new(platform);
            d.publish("你好");
            d.bridge.executor.fault = fault;
            let response = d.commit(true);
            ok(&response);
            let token = write_token(&response);
            assert_eq!(d.frequency(), 0);
            assert_eq!(d.bridge.executor.writes, 1);
            assert_eq!(
                d.bridge.controller.transaction.phase(),
                tx::Phase::OutcomeUnknown
            );
            rejected(
                &d.send(Command::AckHostWrite {
                    token,
                    outcome: tx::WriteResult::Applied,
                }),
                Error::InvalidState,
            );
            rejected(
                &d.send(Command::ReconcileUnknown {
                    token,
                    evidence: tx::RecoveryEvidence::DrainedAndReadBack,
                }),
                Error::Busy,
            );
            d.bridge.executor.recovery = Some(token);
            ok(&d.send(Command::ReconcileUnknown {
                token,
                evidence: tx::RecoveryEvidence::DrainedAndReadBack,
            }));
            assert!(d.bridge.controller.transaction.snapshot().is_none());
            assert_eq!(d.frequency(), 0);
            assert_eq!(d.bridge.executor.writes, 1);
            assert!(d.bridge.controller.editor.is_none());
            d.bridge.executor.assert_zero_violations();
        }
    }
}
#[test]
fn final_native_guard_document_revision_and_composing_region_block_writes() {
    for platform in [Platform::Android, Platform::Harmony] {
        for fault in 0..4 {
            let mut d = Driver::new(platform);
            d.publish("你好");
            match fault {
                0 => d.bridge.executor.state.document_revision.0 += 1,
                1 => d.bridge.executor.state.composing_region = true,
                2 => d.bridge.executor.fault = Fault::SwitchBeforeMutation,
                _ => d.bridge.executor.state.verified = false,
            }
            let response = d.commit(true);
            match fault {
                0 => rejected(&response, Error::StaleScope),
                1 => rejected(&response, Error::ComposingRegion),
                2 => ok(&response),
                _ => {
                    ok(&response);
                    assert!(response
                        .events
                        .iter()
                        .any(|e| matches!(e, Event::Preview { .. })));
                }
            }
            assert_eq!(d.bridge.executor.writes, 0);
            assert_eq!(d.frequency(), 0);
            d.bridge.executor.assert_zero_violations();
        }
    }
}
#[test]
fn candidate_races_preserve_press_mapping_and_new_local_results_supersede_cloud() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        d.publish("你好");
        let response = d.send(Command::Press {
            revision: d.revision(),
            candidate: Some(Id(1)),
        });
        ok(&response);
        let press = response
            .events
            .iter()
            .find_map(|e| match e {
                Event::PressLocked { press } => Some(*press),
                _ => None,
            })
            .unwrap();
        let cloud = d.reserve(tx::CandidateSource::Cloud);
        d.publish("拟好");
        rejected(
            &d.send(Command::PublishCandidates {
                ticket: cloud,
                candidates: vec![Candidate {
                    id: Id(1),
                    text: "晚到".into(),
                    consume_end: 5,
                }],
                raw_preferred: false,
            }),
            Error::StaleRevision,
        );
        let response = d.send(Command::CommitPress {
            press,
            learning: Some(LearningIntent::FrequentWord),
        });
        ok(&response);
        assert_eq!(d.bridge.executor.documents[&Id(10)], "你好");
        assert_eq!(d.frequency(), 1);
        rejected(
            &d.send(Command::CommitPress {
                press,
                learning: None,
            }),
            Error::StaleHandle,
        );
        assert_eq!(d.bridge.executor.writes, 1);
        d.bridge.executor.assert_zero_violations();
    }
}
#[test]
fn full_audio_fallback_then_manual_edit_discards_local_result_and_never_submits() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        let recording = d.start_asr();
        ok(&d.send(Command::AsrResult {
            recording,
            attempt: Id(1),
            access: access(),
            final_text: None,
        }));
        ok(&d.send(Command::DispatchAsr {
            recording,
            attempt: Id(2),
            access: access(),
        }));
        assert_eq!(
            d.bridge.executor.audio_seen,
            vec![vec![1, 2, 3, 4, 5, 6], vec![1, 2, 3, 4, 5, 6]]
        );
        ok(&d.send(Command::InputText {
            text: "manual".into(),
        }));
        rejected(
            &d.send(Command::AsrResult {
                recording,
                attempt: Id(2),
                access: access(),
                final_text: Some("old".into()),
            }),
            Error::StaleHandle,
        );
        assert_eq!(d.bridge.controller.composition, "nihaomanual");
        assert_eq!(d.bridge.executor.writes, 0);
        assert!(d.bridge.executor.speech.is_empty());
        assert_eq!(d.frequency(), 0);
        d.bridge.executor.assert_zero_violations();
    }
}
#[test]
fn sensitive_fields_and_privacy_switch_while_asr_is_queued_have_zero_uploads() {
    for platform in [Platform::Android, Platform::Harmony] {
        for field in [tx::FieldKind::Password, tx::FieldKind::Unknown] {
            let mut d = Driver::new(platform);
            let recording = d.begin_asr(access());
            ok(&d.send(Command::PushAudio {
                recording,
                samples: vec![1, 2],
            }));
            ok(&d.send(Command::StartAsr {
                recording,
                access: access(),
            }));
            d.bridge.executor.switch(20, field);
            // Native focus changed before the actor receives enter_editor: inspect still blocks.
            rejected(
                &d.send(Command::DispatchAsr {
                    recording,
                    attempt: Id(1),
                    access: access(),
                }),
                Error::StaleScope,
            );
            d.enter();
            d.refresh("secret");
            rejected(
                &d.send(Command::BeginAsr {
                    sample_rate: 16000,
                    max_samples: 100,
                    access: access(),
                }),
                Error::Asr,
            );
            let local_access = asr::Access {
                sensitive_local_opt_in: true,
                ..access()
            };
            let local = d.begin_asr(local_access);
            ok(&d.send(Command::PushAudio {
                recording: local,
                samples: vec![1],
            }));
            ok(&d.send(Command::StartAsr {
                recording: local,
                access: local_access,
            }));
            ok(&d.send(Command::DispatchAsr {
                recording: local,
                attempt: Id(1),
                access: local_access,
            }));
            assert_eq!(d.bridge.executor.cloud_uploads, 0);
            assert_eq!(d.bridge.executor.writes, 0);
            d.bridge.executor.assert_zero_violations();
        }
    }
}
#[test]
fn bridge_learning_undo_deletion_and_offline_snapshot_replay_do_not_resurrect_data() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        d.publish("你好");
        let response = d.commit(true);
        ok(&response);
        let id = learned(&response);
        let old = d.exported();
        assert_eq!(d.frequency(), 1);
        ok(&d.send(Command::UndoLearning { id: id.clone() }));
        ok(&d.send(Command::UndoLearning { id }));
        ok(&d.send(Command::MergeLearning { json: old.clone() }));
        assert_eq!(d.frequency(), 0);
        ok(&d.send(Command::DeleteLearning {
            class: learning::Class::FrequentWord,
            context: None,
            word: "你好".into(),
        }));
        ok(&d.send(Command::MergeLearning { json: old.clone() }));
        assert!(!d.exported().contains("你好"));
        ok(&d.send(Command::DeleteAllLearning));
        ok(&d.send(Command::MergeLearning { json: old }));
        assert!(d.bridge.controller.learning.export().erased());
        assert_eq!(d.frequency(), 0);
        d.bridge.executor.assert_zero_violations();
    }
}
#[test]
fn wire_string_ids_replay_malformed_refresh_and_handle_budgets_are_fail_closed() {
    let mut d = Driver::new(Platform::Android);
    let response = d.send(Command::Press {
        revision: d.revision(),
        candidate: None,
    });
    ok(&response);
    let press = response
        .events
        .iter()
        .find_map(|e| match e {
            Event::PressLocked { press } => Some(*press),
            _ => None,
        })
        .unwrap();
    let bad = r#"{"version":1,"request":5,"command":{"command":"input_text","text":"x"}}"#;
    let response: Response = serde_json::from_str(&d.bridge.handle_json(bad)).unwrap();
    rejected(&response, Error::Wire);
    rejected(
        &d.send(Command::CommitPress {
            press,
            learning: None,
        }),
        Error::StaleHandle,
    );
    assert!(d.bridge.controller.transaction.snapshot().is_none());
    d.refresh("nihao");
    d.publish("你好");
    let request = d.request + 1;
    let frame = serde_json::to_string(&Envelope {
        version: 1,
        request: Id(request),
        command: Command::LockAndCommit {
            revision: d.revision(),
            candidate: None,
            learning: None,
        },
    })
    .unwrap();
    let response: Response = serde_json::from_str(&d.bridge.handle_json(&frame)).unwrap();
    ok(&response);
    let response: Response = serde_json::from_str(&d.bridge.handle_json(&frame)).unwrap();
    rejected(&response, Error::Replay);
    assert_eq!(d.bridge.executor.writes, 1);
    d.request = request;
    rejected(
        &d.send(Command::InputText {
            text: "cannot reuse pre-write anchor".into(),
        }),
        Error::StaleScope,
    );
    d.refresh("nihao");
    for _ in 0..Controller::MAX_HANDLES {
        d.reserve(tx::CandidateSource::Local);
    }
    rejected(
        &d.send(Command::ReserveCandidates {
            source: tx::CandidateSource::Local,
        }),
        Error::Limit,
    );
    assert!(serde_json::to_string(&d.send(Command::ExportLearning))
        .unwrap()
        .contains("18446744073709551615"));
    d.bridge.executor.assert_zero_violations();
}
#[test]
fn mixed_and_touch_commands_protect_boundaries_and_keep_raw_preferred() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        d.refresh("用 Docker 部署");
        let ticket = d.reserve(tx::CandidateSource::Local);
        ok(&d.send(Command::PublishMixed {
            ticket,
            id: Id(1),
            consume_end: 8,
            edits: vec![Edit {
                segment: 0,
                text: "使用".into(),
            }],
        }));
        assert_eq!(
            d.bridge
                .controller
                .transaction
                .snapshot()
                .unwrap()
                .candidates()[0]
                .text(),
            "使用 Docker"
        );
        let ticket = d.reserve(tx::CandidateSource::Local);
        rejected(
            &d.send(Command::PublishCandidates {
                ticket,
                candidates: vec![Candidate {
                    id: Id(2),
                    text: "bad".into(),
                    consume_end: 4,
                }],
                raw_preferred: false,
            }),
            Error::InvalidInput,
        );
        d.refresh("nihso");
        ok(&d.send(Command::TouchSuggest {
            segment: 0,
            lexicon: vec!["nihao".into()],
            max_edits: 2,
            max_branches: 512,
            max_candidates: 8,
        }));
        let snapshot = d.bridge.controller.transaction.snapshot().unwrap();
        assert_eq!(snapshot.preferred().id(), tx::CandidateId(0));
        assert_eq!(snapshot.candidates()[0].text(), "nihao");
        d.bridge.executor.assert_zero_violations();
    }
}
#[test]
fn full_pinyin_nasal_queries_keep_raw_first_and_require_one_edit() {
    let mut d = Driver::new(Platform::Android);
    for (input, correction) in [
        ("zhemg", Some("zheng")),
        ("zhenf", Some("zheng")),
        ("zhenh", Some("zheng")),
        ("jon", Some("jin")),
        ("emg", Some("eng")),
        ("pemgyou", Some("pengyou")),
        ("mimgtian", Some("mingtian")),
        ("pemg'you", Some("peng'you")),
        ("mimgtiam", None),
        ("women", None),
        ("mingtian", None),
    ] {
        d.refresh(input);
        let plan = d.send(Command::PlanHostCandidates {
            scope: d.bridge.controller.transaction.scope().into(),
            input: input.into(),
            english: false,
        });
        ok(&plan);
        let queries = plan
            .events
            .iter()
            .find_map(|event| match event {
                Event::ProPlanned { queries, .. } => Some(queries),
                _ => None,
            })
            .unwrap();
        assert_eq!(queries[0], input);
        assert!(queries.len() <= 8);
        assert_eq!(queries.get(1).map(String::as_str), correction, "{input}");
    }
}

#[test]
fn shared_pro_recalls_initials_and_single_characters_without_raw_duplicates() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        for (input, native, expected, end, preferred) in [
            ("hspg", vec!["hspg"], "红烧排骨", 4, "红烧排骨"),
            ("ni", vec![], "你", 2, "你"),
            ("nixxx", vec![], "你", 2, "nixxx"),
            ("nihao", vec!["nihao", "你好"], "你好", 5, "你好"),
            ("hel", vec!["hel", "hello"], "hello", 3, "hello"),
        ] {
            d.refresh(input);
            let plan = d.send(Command::PlanHostCandidates {
                scope: d.bridge.controller.transaction.scope().into(),
                input: input.into(),
                english: false,
            });
            ok(&plan);
            let (ticket, queries) = plan
                .events
                .iter()
                .find_map(|event| match event {
                    Event::ProPlanned {
                        ticket, queries, ..
                    } => Some((*ticket, queries)),
                    _ => None,
                })
                .unwrap();
            let mut results = vec![Vec::new(); queries.len()];
            results[0] = native.into_iter().map(String::from).collect();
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
            assert!(snapshot.candidates().iter().all(|c| c.text() != input));
            assert_eq!(snapshot.preferred().text(), preferred, "{input}");
            assert!(snapshot
                .candidates()
                .iter()
                .any(|c| c.text() == expected && c.consume_range() == (0..end)));
            if input == "nihao" {
                assert!(snapshot
                    .candidates()
                    .iter()
                    .all(|c| c.consume_range() == (0..5)));
            }
        }
        d.bridge.executor.assert_zero_violations();
    }
}

#[test]
fn shared_pro_recalls_full_mixed_and_long_candidates_in_top_twenty() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        d.bridge.controller.lexicon = std::sync::Arc::new(lexicon::Lexicon::composition_fixture());
        for (input, partial, expected) in [
            ("woxiangyongpython", "我想", "我想用python"),
            ("dakaigithub", "打开", "打开GitHub"),
            ("fayigeemail", "发", "发一个email"),
            ("yongpythonnihao", "用", "用python你好"),
            ("yongapizhongguosdk", "用", "用API中国SDK"),
            ("dakaiq", "打开", "打开Q"),
            (
                "mingtianzaoshangyiqiqugongyuansanburanhouyiqigongzuohuijiaxiuxi",
                "明天早上",
                "明天早上一起去公园散步然后一起工作回家休息",
            ),
        ] {
            d.refresh(input);
            let plan = d.send(Command::PlanHostCandidates {
                scope: d.bridge.controller.transaction.scope().into(),
                input: input.into(),
                english: false,
            });
            ok(&plan);
            let (ticket, queries) = plan
                .events
                .iter()
                .find_map(|event| match event {
                    Event::ProPlanned {
                        ticket, queries, ..
                    } => Some((*ticket, queries)),
                    _ => None,
                })
                .unwrap();
            let mut results = vec![Vec::new(); queries.len()];
            results[0] = vec![input.into(), partial.into()];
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
            assert_ne!(snapshot.preferred().text(), input);
            assert!(snapshot.candidates().iter().all(|c| c.text() != input));
            assert!(
                snapshot
                    .candidates()
                    .iter()
                    .take(20)
                    .any(|c| { c.text() == expected && c.consume_range() == (0..input.len()) }),
                "{input}: {:?}",
                snapshot
                    .candidates()
                    .iter()
                    .map(|c| c.text())
                    .collect::<Vec<_>>()
            );
        }
        d.bridge.executor.assert_zero_violations();
    }
}

#[test]
#[ignore = "requires the external production replay and generated lexicon"]
fn production_mixed_and_long_recall_replay() {
    use serde::Deserialize;
    use std::path::PathBuf;

    #[derive(Deserialize)]
    struct Row {
        input: String,
        text: String,
        candidates: Vec<String>,
    }
    let fixture = PathBuf::from(std::env::var_os("OPENLESS_IME_RECALL_REPLAY").unwrap());
    let assets = PathBuf::from(std::env::var_os("OPENLESS_IME_TEST_ASSET_DIR").unwrap());
    if let Some(lm) = std::env::var_os("OPENLESS_TEST_COMPACT_LM") {
        assert!(crate::ime_compact_lm::install(
            crate::ime_resources::shared_registry(),
            &PathBuf::from(lm),
            "production-recall-replay".into(),
        )
        .unwrap());
    }
    let mut stats = [(0, 0, 0, 0); 5];
    let mut timings = [const { Vec::new() }; 5];
    let trace = std::env::var_os("OPENLESS_IME_RECALL_TRACE").is_some();
    let diagnose = trace || std::env::var_os("OPENLESS_IME_RECALL_DIAG").is_some();
    let mut losses = std::collections::BTreeMap::new();
    let mut rescued_without_lm = 0;
    let mut total = 0;
    let lexicon = lexicon::Lexicon::load(&assets).unwrap();
    for line in std::fs::read_to_string(fixture).unwrap().lines() {
        total += 1;
        let row: Row = serde_json::from_str(line).unwrap();
        let mixed = row.text.bytes().any(|b| b.is_ascii_alphabetic())
            && row
                .text
                .chars()
                .any(|c| ('\u{4e00}'..='\u{9faf}').contains(&c));
        let long = row.text.chars().count() >= 20;
        let mut d = Driver::new(Platform::Android);
        d.bridge.controller.lexicon = lexicon.clone();
        d.refresh(&row.input);
        let plan = d.send(Command::PlanHostCandidates {
            scope: d.bridge.controller.transaction.scope().into(),
            input: row.input.clone(),
            english: false,
        });
        ok(&plan);
        let (ticket, count) = plan
            .events
            .iter()
            .find_map(|event| match event {
                Event::ProPlanned {
                    ticket, queries, ..
                } => Some((*ticket, queries.len())),
                _ => None,
            })
            .unwrap();
        let mut results = vec![Vec::new(); count];
        results[0].extend(row.candidates.iter().take(16).cloned());
        let started = std::time::Instant::now();
        ok(&d.send(Command::PublishPro {
            ticket,
            results,
            evidence: vec![], // this replay predates native coverage metadata
            clock: crate::ime_pro::Clock {
                year: 2026,
                month: 1,
                day: 1,
                hour: 0,
                minute: 0,
            },
        }));
        let publish_micros = started.elapsed().as_micros();
        let snapshot = d.bridge.controller.transaction.snapshot().unwrap();
        let hit = snapshot
            .candidates()
            .iter()
            .take(20)
            .any(|c| c.text() == row.text);
        let baseline = row.candidates.iter().take(20).any(|c| c == &row.text);
        let basic = !long
            && row
                .text
                .chars()
                .all(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
        let english = row.text.bytes().all(|b| b.is_ascii_alphabetic());
        // Run the offline observer after the timer; never send a reference to PublishPro.
        let diagnostic = (diagnose && (mixed || long)).then(|| {
            lexicon.replay_diagnostic(
                &row.input,
                &row.candidates[..16.min(row.candidates.len())],
                &row.text,
            )
        });
        if let Some(diag) = diagnostic.as_ref().filter(|_| !hit && long) {
            let stage = diag["stage"].as_str().unwrap();
            *losses.entry(stage.to_owned()).or_insert(0usize) += 1;
            rescued_without_lm += usize::from(diag["graph_hit_without_lm"] == true);
        }
        if trace && (mixed || long) {
            let rank = snapshot
                .candidates()
                .iter()
                .position(|c| c.text() == row.text)
                .map(|i| i + 1);
            println!(
                "{}",
                serde_json::json!({"row_id":total,"preferred":snapshot.preferred().text(),"input": row.input, "text": row.text,
                "rank_publish":rank, "raw_len":row.input.len(),"publish_us":publish_micros,"diagnostic":diagnostic,
                "hit": hit, "published": snapshot.candidates().iter().take(20)
                    .map(|c| c.text()).collect::<Vec<_>>() })
            );
        }
        for ((selected, stat), timing) in [mixed, long, basic, english, true]
            .into_iter()
            .zip(&mut stats)
            .zip(&mut timings)
        {
            if selected {
                stat.0 += 1;
                stat.1 += usize::from(baseline);
                stat.2 += usize::from(hit);
                stat.3 += usize::from(snapshot.preferred().text() == row.text);
                timing.push(publish_micros);
            }
        }
    }
    println!("Scanned {total} records");
    if diagnose {
        println!("Long misses: {losses:?}; graph hits with LM disabled: {rescued_without_lm}");
    }
    for ((name, (count, baseline, current, preferred)), mut timing) in
        ["mixed", "long", "basic_han", "english", "overall"]
            .into_iter()
            .zip(stats)
            .zip(timings)
    {
        println!("{name} Recall@20: {baseline}/{count} -> {current}/{count}; preferred {preferred}/{count}");
        timing.sort_unstable();
        if count > 0 {
            println!(
                "{name} publish p50/p95/p99: {}/{}/{} µs",
                timing[(count - 1) / 2],
                timing[(count - 1) * 95 / 100],
                timing[(count - 1) * 99 / 100]
            );
        }
        if matches!(name, "mixed" | "long") {
            assert!(
                count > 0 && current > baseline,
                "{name} recall did not improve"
            );
        }
    }
}

#[test]
fn mixed_identity_row_is_replaced_by_the_existing_raw_slot() {
    let mut d = Driver::new(Platform::Android);
    d.refresh("用 Docker");
    let ticket = d.reserve(tx::CandidateSource::Local);
    ok(&d.send(Command::PublishMixed {
        ticket,
        id: Id(1),
        consume_end: 8,
        edits: vec![],
    }));
    let snapshot = d.bridge.controller.transaction.snapshot().unwrap();
    assert!(snapshot.candidates().is_empty());
    assert_eq!(snapshot.preferred().id(), tx::CandidateId(0));
    assert_eq!(snapshot.raw().text(), "用 Docker");
}

#[test]
fn cancellation_during_slow_write_keeps_barrier_but_revokes_local_consumption() {
    let mut d = Driver::new(Platform::Harmony);
    d.publish("你好");
    d.bridge.executor.fault = Fault::Slow;
    let response = d.commit(true);
    let token = write_token(&response);
    rejected(&d.send(Command::Cancel), Error::Busy);
    let (_, outcome) = d.bridge.executor.finish_slow();
    assert_eq!(outcome, tx::WriteResult::NotApplied);
    let response = d.send(Command::AckHostWrite { token, outcome });
    ok(&response);
    assert!(response
        .events
        .iter()
        .any(|e| matches!(e, Event::Acked { consumed: None, .. })));
    assert_eq!(d.frequency(), 0);
    d.bridge.executor.assert_zero_violations();
}
#[test]
fn revoked_speech_access_releases_queued_and_running_audio_without_upload_or_install() {
    for platform in [Platform::Android, Platform::Harmony] {
        for running in [false, true] {
            let mut d = Driver::new(platform);
            let recording = d.begin_asr(access());
            ok(&d.send(Command::PushAudio {
                recording,
                samples: vec![1, 2],
            }));
            ok(&d.send(Command::StartAsr {
                recording,
                access: access(),
            }));
            if running {
                ok(&d.send(Command::DispatchAsr {
                    recording,
                    attempt: Id(1),
                    access: access(),
                }));
                rejected(
                    &d.send(Command::AsrResult {
                        recording,
                        attempt: Id(1),
                        access: asr::Access::default(),
                        final_text: Some("old".into()),
                    }),
                    Error::Asr,
                );
            } else {
                rejected(
                    &d.send(Command::DispatchAsr {
                        recording,
                        attempt: Id(1),
                        access: asr::Access::default(),
                    }),
                    Error::Asr,
                );
                assert_eq!(d.bridge.executor.cloud_uploads, 0);
            }
            assert!(d.bridge.controller.speech.is_none());
            assert!(d.bridge.executor.speech.is_empty());
            assert_eq!(d.bridge.executor.writes, 0);
            d.bridge.executor.assert_zero_violations();
        }
    }
}

#[test]
fn queued_write_is_revoked_on_new_generation_even_when_native_identity_is_unchanged() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        d.publish("你好");
        d.bridge.executor.fault = Fault::Slow;
        let response = d.commit(true);
        let token = write_token(&response);
        // Same InputConnection/inputSession, e.g. an explicit clear/policy reset. Native
        // identity/selection/document revision alone would all still match the old action.
        d.enter();
        d.refresh("new generation");
        let (_, outcome) = d.bridge.executor.finish_slow();
        assert_eq!(outcome, tx::WriteResult::NotApplied);
        ok(&d.send(Command::AckHostWrite { token, outcome }));
        assert_eq!(d.bridge.executor.writes, 0);
        assert_eq!(
            d.bridge
                .controller
                .transaction
                .snapshot()
                .unwrap()
                .raw()
                .text(),
            "new generation"
        );
        assert_eq!(d.frequency(), 0);
        d.bridge.executor.assert_zero_violations();
    }
}

#[test]
fn pending_timeout_then_late_os_success_requires_drain_and_explicit_recovery() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        d.publish("你好");
        d.bridge.executor.fault = Fault::Slow;
        let response = d.commit(true);
        ok(&response);
        let token = write_token(&response);
        ok(&d.send(Command::AckHostWrite {
            token,
            outcome: tx::WriteResult::OutcomeUnknown,
        }));
        d.bridge.executor.recovery = Some(token);
        rejected(
            &d.send(Command::ReconcileUnknown {
                token,
                evidence: tx::RecoveryEvidence::DrainedAndUserConfirmed,
            }),
            Error::Busy,
        );
        d.bridge.executor.recovery = None;
        let (_, result) = d.bridge.executor.finish_slow();
        assert_eq!(result, tx::WriteResult::Applied);
        rejected(
            &d.send(Command::AckHostWrite {
                token,
                outcome: result,
            }),
            Error::InvalidState,
        );
        assert_eq!(d.frequency(), 0);
        d.bridge.executor.recovery = Some(token);
        ok(&d.send(Command::ReconcileUnknown {
            token,
            evidence: tx::RecoveryEvidence::DrainedAndUserConfirmed,
        }));
        assert_eq!(d.bridge.executor.writes, 1);
        assert_eq!(d.bridge.executor.documents[&Id(10)], "你好");
        d.bridge.executor.assert_zero_violations();
    }
}

#[test]
fn successful_asr_installs_raw_only_and_queued_fallback_is_cancelled_on_edit() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        let recording = d.start_asr();
        ok(&d.send(Command::AsrResult {
            recording,
            attempt: Id(1),
            access: access(),
            final_text: Some("用 Docker 部署".into()),
        }));
        assert_eq!(
            d.bridge
                .controller
                .transaction
                .snapshot()
                .unwrap()
                .raw()
                .text(),
            "用 Docker 部署"
        );
        assert_eq!(d.bridge.executor.writes, 0);
        assert_eq!(d.frequency(), 0);
        assert!(d.bridge.executor.speech.is_empty());
        rejected(
            &d.send(Command::AsrResult {
                recording,
                attempt: Id(1),
                access: access(),
                final_text: Some("duplicate".into()),
            }),
            Error::StaleHandle,
        );
        let recording = d.start_asr();
        ok(&d.send(Command::AsrResult {
            recording,
            attempt: Id(1),
            access: access(),
            final_text: None,
        }));
        ok(&d.send(Command::InputText {
            text: "manual".into(),
        }));
        rejected(
            &d.send(Command::DispatchAsr {
                recording,
                attempt: Id(2),
                access: access(),
            }),
            Error::StaleHandle,
        );
        assert_eq!(d.bridge.executor.writes, 0);
        assert!(d.bridge.executor.speech.is_empty());
        d.bridge.executor.assert_zero_violations();
    }
}

#[test]
fn failed_refresh_version_and_token_validation_revoke_or_preserve_the_right_authority() {
    let mut d = Driver::new(Platform::Android);
    let response = d.send(Command::Press {
        revision: d.revision(),
        candidate: None,
    });
    let press = response
        .events
        .iter()
        .find_map(|e| match e {
            Event::PressLocked { press } => Some(*press),
            _ => None,
        })
        .unwrap();
    rejected(
        &d.send(Command::RefreshContext {
            document_revision: Id(1),
            selection: Span { start: 3, end: 1 },
            composition: "bad".into(),
            before: String::new(),
            after: String::new(),
        }),
        Error::InvalidInput,
    );
    rejected(
        &d.send(Command::CommitPress {
            press,
            learning: None,
        }),
        Error::StaleHandle,
    );
    assert!(d.bridge.controller.transaction.snapshot().is_none());
    d.refresh("nihao");
    d.publish("你好");
    d.bridge.executor.fault = Fault::Slow;
    let response = d.commit(true);
    let token = write_token(&response);
    let mut other = token;
    other.session = Id(1);
    rejected(
        &d.send(Command::AckHostWrite {
            token: other,
            outcome: tx::WriteResult::Applied,
        }),
        Error::StaleRevision,
    );
    assert_eq!(
        d.bridge.controller.transaction.phase(),
        tx::Phase::HostWrite
    );
    let (_, outcome) = d.bridge.executor.finish_slow();
    ok(&d.send(Command::AckHostWrite { token, outcome }));
    assert_eq!(d.frequency(), 1);
    d.refresh("nihao");
    let response = d.bridge.controller.handle(Envelope {
        version: 99,
        request: Id(d.request + 1),
        command: Command::InputText { text: "x".into() },
    }, &mut d.bridge.executor);
    rejected(&response, Error::Version);
    assert!(d.bridge.controller.transaction.snapshot().is_none());
    assert!(serde_json::from_str::<Id>("\"01\"").is_err());
    assert!(serde_json::from_str::<Id>("\"18446744073709551616\"").is_err());
    d.bridge.executor.assert_zero_violations();
}

#[test]
fn external_worker_can_remain_unrun_while_actor_handles_manual_input_and_revocation() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        let recording = d.begin_asr(access());
        ok(&d.send(Command::PushAudio {
            recording,
            samples: vec![1, 2, 3],
        }));
        ok(&d.send(Command::StartAsr {
            recording,
            access: access(),
        }));
        d.request += 1;
        let response = d.bridge.controller.handle(Envelope {
            version: 1,
            request: Id(d.request),
            command: Command::DispatchAsr {
                recording,
                attempt: Id(1),
                access: access(),
            },
        }, &mut d.bridge.executor);
        ok(&response);
        assert_eq!(d.bridge.executor.queued_speech.len(), 1);
        assert!(d.bridge.executor.speech.is_empty());
        assert_eq!(d.bridge.executor.cloud_uploads, 0);
        // No worker has run, yet actor can process a new input immediately; cancellation
        // removes the queued job. pump represents later worker scheduling/model availability.
        ok(&d.send(Command::InputText {
            text: "manual".into(),
        }));
        assert_eq!(d.bridge.controller.composition, "nihaomanual");
        assert!(d.bridge.executor.queued_speech.is_empty());
        assert_eq!(d.bridge.executor.cloud_uploads, 0);
        rejected(
            &d.send(Command::AsrResult {
                recording,
                attempt: Id(1),
                access: access(),
                final_text: Some("late".into()),
            }),
            Error::StaleHandle,
        );
        d.bridge.executor.assert_zero_violations();
    }
}

#[test]
fn independent_provider_final_guard_catches_privacy_change_after_actor_enqueue() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        let recording = d.begin_asr(access());
        ok(&d.send(Command::PushAudio {
            recording,
            samples: vec![1, 2],
        }));
        ok(&d.send(Command::StartAsr {
            recording,
            access: access(),
        }));
        d.request += 1;
        ok(&d.bridge.controller.handle(Envelope {
            version: 1,
            request: Id(d.request),
            command: Command::DispatchAsr {
                recording,
                attempt: Id(1),
                access: access(),
            },
        }, &mut d.bridge.executor));
        d.bridge.executor.switch(20, tx::FieldKind::Password);
        d.bridge.executor.pump_asr();
        assert_eq!(d.bridge.executor.cloud_uploads, 0);
        assert!(d.bridge.executor.speech.is_empty());
        d.enter();
        d.refresh("secret");
        d.bridge.executor.assert_zero_violations();
    }
}

#[test]
fn deterministic_1000_cross_platform_fault_sequences_have_zero_hard_violations() {
    let mut unknown_learning = 0;
    let mut writes = 0;
    for n in 0..1000 {
        let mut d = Driver::new(if n % 2 == 0 {
            Platform::Android
        } else {
            Platform::Harmony
        });
        d.publish("你好");
        d.bridge.executor.fault = match n % 5 {
            0 => Fault::Applied,
            1 => Fault::Unknown,
            2 => Fault::Partial,
            3 => Fault::SwitchBeforeMutation,
            _ => Fault::NotApplied,
        };
        let response = d.commit(true);
        ok(&response);
        if n % 5 != 0 {
            unknown_learning += d.frequency();
        }
        writes += d.bridge.executor.writes;
        d.bridge.executor.assert_zero_violations();
    }
    assert_eq!(writes, 600);
    assert_eq!(unknown_learning, 0);
}

// ---------------------------------------------------------------------------------------------
// M1 integration: rerank tickets and rejection memory through the same wire actor.

use crate::ime_reranker as rerank;

fn wire_candidate(id: u64, text: &str, origin: rerank::Origin) -> RerankCandidateWire {
    RerankCandidateWire {
        id: Id(id),
        text: text.into(),
        origin,
        raw_fidelity: false,
        context_match: false,
        lexicon_hit: false,
    }
}
fn reserve_rerank_with_response(
    d: &mut Driver,
    candidates: Vec<RerankCandidateWire>,
) -> (Id, Response) {
    let input = d
        .bridge
        .controller
        .transaction
        .snapshot()
        .unwrap()
        .raw()
        .text()
        .to_owned();
    let response = d.send(Command::ReserveRerank {
        input,
        candidates,
        context: None,
    });
    ok(&response);
    let ticket = response
        .events
        .iter()
        .find_map(|e| match e {
            Event::RerankQueued { ticket, .. } => Some(*ticket),
            _ => None,
        })
        .unwrap();
    (ticket, response)
}
fn reserve_rerank(d: &mut Driver, candidates: Vec<RerankCandidateWire>) -> Id {
    reserve_rerank_with_response(d, candidates).0
}
fn rerank_ready(response: &Response) -> (&[RankedWire], rerank::ExternalStatus, bool) {
    response
        .events
        .iter()
        .find_map(|e| match e {
            Event::RerankReady {
                ranked,
                external,
                raw_preserved,
                ..
            } => Some((ranked.as_slice(), *external, *raw_preserved)),
            _ => None,
        })
        .unwrap()
}
fn publish_correction_wire(d: &mut Driver, text: &str) {
    let ticket = d.reserve(tx::CandidateSource::Local);
    let response = d.send(Command::PublishCandidates {
        ticket,
        candidates: vec![Candidate {
            id: Id(1),
            text: text.into(),
            consume_end: 5,
        }],
        raw_preferred: false,
    });
    ok(&response);
}

#[test]
fn disabling_nnlm_revokes_old_scores_and_preserves_baseline() {
    let mut d = Driver::new(Platform::Android);
    d.refresh("nihso");
    let candidates = || {
        vec![
            wire_candidate(0, "nihso", rerank::Origin::Raw),
            wire_candidate(1, "你好", rerank::Origin::Local),
        ]
    };
    let ticket = reserve_rerank(&mut d, candidates());
    ok(&d.send(Command::ConfigureModelLayers {
        layers: crate::config::ImeModelLayers {
            l2_nnlm: false,
            ..Default::default()
        },
    }));
    rejected(
        &d.send(Command::RerankScores {
            ticket,
            scores: Some(vec![100, 0]),
        }),
        Error::StaleHandle,
    );
    let (ticket, queued) = reserve_rerank_with_response(&mut d, candidates());
    assert!(queued.events.iter().any(|e| matches!(
        e,
        Event::RerankQueued {
            external_allowed: false,
            ..
        }
    )));
    let response = d.send(Command::RerankScores {
        ticket,
        scores: Some(vec![100, 0]),
    });
    let (ranked, status, raw) = rerank_ready(&response);
    assert_eq!(status, rerank::ExternalStatus::NotConfigured);
    assert!(raw);
    assert_eq!(ranked[0].text, "你好");
}
#[test]
fn rerank_ticket_roundtrips_json_external_scores_and_is_one_shot() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        d.refresh("nihso");
        let (ticket, queued) = reserve_rerank_with_response(
            &mut d,
            vec![
                wire_candidate(0, "nihso", rerank::Origin::Raw),
                wire_candidate(1, "你好", rerank::Origin::Local),
                wire_candidate(2, "拟好", rerank::Origin::Touch),
            ],
        );
        assert!(queued.events.iter().any(|e| matches!(
            e,
            Event::RerankQueued {
                external_allowed: true,
                ..
            }
        )));
        let response = d.send(Command::RerankScores {
            ticket,
            scores: None,
        });
        ok(&response);
        let (ranked, external, raw_preserved) = rerank_ready(&response);
        assert!(raw_preserved);
        assert_eq!(external, rerank::ExternalStatus::NotConfigured);
        assert_eq!(ranked[0].text, "你好");
        assert!(ranked.iter().any(|c| c.text == "nihso"));
        assert!(!ranked.iter().any(|c| c
            .features
            .iter()
            .any(|f| f.feature == rerank::Feature::ExternalModel)));
        // The ticket is one-shot even for a second, identical command.
        rejected(
            &d.send(Command::RerankScores {
                ticket,
                scores: None,
            }),
            Error::StaleHandle,
        );
        let ticket = reserve_rerank(
            &mut d,
            vec![
                wire_candidate(0, "nihso", rerank::Origin::Raw),
                wire_candidate(1, "你好", rerank::Origin::Local),
                wire_candidate(2, "拟好", rerank::Origin::Touch),
            ],
        );
        let response = d.send(Command::RerankScores {
            ticket,
            scores: Some(vec![0, 100, 0]),
        });
        ok(&response);
        let (ranked, external, _) = rerank_ready(&response);
        assert_eq!(external, rerank::ExternalStatus::Applied);
        assert_eq!(ranked[0].text, "你好");
        assert!(ranked[0]
            .features
            .iter()
            .any(|f| f.feature == rerank::Feature::ExternalModel && f.contribution == 100));
        let ticket = reserve_rerank(
            &mut d,
            vec![
                wire_candidate(0, "nihso", rerank::Origin::Raw),
                wire_candidate(1, "你好", rerank::Origin::Local),
            ],
        );
        rejected(
            &d.send(Command::RerankScores {
                ticket,
                scores: Some(vec![0]),
            }),
            Error::InvalidInput,
        );
        assert_eq!(d.bridge.executor.writes, 0);
        d.bridge.executor.assert_zero_violations();
    }
}

#[test]
fn raw_applied_ack_records_rejection_then_suppresses_correction_and_forget_restores_it() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        d.refresh("nihao");
        publish_correction_wire(&mut d, "你号");
        let revision = d.revision();
        ok(&d.send(Command::CaptureRejection {
            revision,
            chosen: Id(0),
        }));
        let response = d.send(Command::LockAndCommit {
            revision,
            candidate: Some(Id(0)),
            learning: None,
        });
        ok(&response);
        assert!(response
            .events
            .iter()
            .any(|e| matches!(e, Event::RejectionRecorded { count: 1 })));
        assert_eq!(d.bridge.controller.rejection.count("nihao", "你号"), 1);
        assert_eq!(d.bridge.controller.rejection.pair_count(), 1);
        assert_eq!(
            d.bridge
                .controller
                .rejection
                .polish_rejections()
                .collect::<Vec<_>>(),
            ["你号"]
        );

        d.refresh("nihao");
        let ticket = reserve_rerank(
            &mut d,
            vec![
                wire_candidate(0, "nihao", rerank::Origin::Raw),
                wire_candidate(1, "你号", rerank::Origin::Learned),
            ],
        );
        let response = d.send(Command::RerankScores {
            ticket,
            scores: None,
        });
        ok(&response);
        let (ranked, _, _) = rerank_ready(&response);
        assert_eq!(ranked[0].text, "nihao");
        assert!(ranked.iter().find(|c| c.text == "你号").unwrap().rejected);

        ok(&d.send(Command::ForgetRejection {
            input: "nihao".into(),
            correction: "你号".into(),
        }));
        d.refresh("nihao");
        let ticket = reserve_rerank(
            &mut d,
            vec![
                wire_candidate(0, "nihao", rerank::Origin::Raw),
                wire_candidate(1, "你号", rerank::Origin::Learned),
            ],
        );
        let response = d.send(Command::RerankScores {
            ticket,
            scores: None,
        });
        ok(&response);
        let (ranked, _, _) = rerank_ready(&response);
        assert_eq!(ranked[0].text, "你号");
        assert_eq!(d.bridge.controller.rejection.pair_count(), 0);
        assert_eq!(d.bridge.controller.rejection.polish_rejections().count(), 0);
        assert_eq!(d.bridge.executor.writes, 1);
        d.bridge.executor.assert_zero_violations();
    }
}

#[test]
fn polish_wire_fuses_manual_rules_and_acknowledged_rejections_without_host_writes() {
    let mut d = Driver::new(Platform::Android);
    d.refresh("nihao");
    ok(&d.send(Command::UpdateContextCorrectionRules {
        rules: vec![serde_json::from_value(serde_json::json!({
            "id": "manual", "pattern": "你号", "replacement": "你好",
            "enabled": true, "createdAt": "", "source": "manual"
        }))
        .unwrap()],
    }));
    let ticket = reserve_rerank(
        &mut d,
        vec![
            wire_candidate(0, "nihao", rerank::Origin::Raw),
            wire_candidate(1, "你号", rerank::Origin::Learned),
        ],
    );
    let response = d.send(Command::RerankScores {
        ticket,
        scores: None,
    });
    ok(&response);
    let (ranked, _, _) = rerank_ready(&response);
    assert!(ranked.iter().find(|c| c.text == "你号").unwrap().rejected);
    for (enabled, sensitive) in [(true, false), (false, false), (true, true)] {
        let response = d.send(Command::ExportPolishLexiconContext {
            cursor_context_enabled: enabled,
            sensitive,
        });
        ok(&response);
        let context = response
            .events
            .iter()
            .find_map(|event| match event {
                Event::PolishLexiconContext { context } => Some(context),
                _ => None,
            })
            .unwrap();
        if enabled && !sensitive {
            assert_eq!(context.avoided, ["你号"]);
        } else {
            assert_eq!(*context, context_lexicon::PolishLexiconContext::default());
        }
    }
    assert_eq!(d.bridge.executor.writes, 0);
}

#[test]
fn unknown_raw_write_never_records_rejection_memory() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        d.refresh("nihao");
        publish_correction_wire(&mut d, "你号");
        let revision = d.revision();
        ok(&d.send(Command::CaptureRejection {
            revision,
            chosen: Id(0),
        }));
        d.bridge.executor.fault = Fault::Unknown;
        let response = d.send(Command::LockAndCommit {
            revision,
            candidate: Some(Id(0)),
            learning: None,
        });
        ok(&response);
        assert!(response.events.iter().any(|e| matches!(
            e,
            Event::Acked {
                outcome: tx::WriteResult::OutcomeUnknown,
                ..
            }
        )));
        assert!(!response
            .events
            .iter()
            .any(|e| matches!(e, Event::RejectionRecorded { .. })));
        assert_eq!(d.bridge.controller.rejection.pair_count(), 0);
        assert_eq!(
            d.bridge.controller.transaction.phase(),
            tx::Phase::OutcomeUnknown
        );
        d.bridge.executor.assert_zero_violations();
    }
}

#[test]
fn private_fields_deny_rejection_capture_forget_and_external_rerank_scores() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        d.bridge.executor.switch(20, tx::FieldKind::Password);
        d.enter();
        d.refresh("secret");
        let revision = d.revision();
        rejected(
            &d.send(Command::CaptureRejection {
                revision,
                chosen: Id(0),
            }),
            Error::PrivacyDenied,
        );
        rejected(
            &d.send(Command::ForgetRejection {
                input: "secret".into(),
                correction: "泄密".into(),
            }),
            Error::PrivacyDenied,
        );
        ok(&d.send(Command::ClearRejections));
        let (ticket, queued) = reserve_rerank_with_response(
            &mut d,
            vec![
                wire_candidate(0, "secret", rerank::Origin::Raw),
                wire_candidate(1, "秘密", rerank::Origin::Local),
            ],
        );
        assert!(queued.events.iter().any(|e| matches!(
            e,
            Event::RerankQueued {
                external_allowed: false,
                ..
            }
        )));
        let response = d.send(Command::RerankScores {
            ticket,
            scores: None,
        });
        ok(&response);
        let ticket = reserve_rerank(
            &mut d,
            vec![
                wire_candidate(0, "secret", rerank::Origin::Raw),
                wire_candidate(1, "秘密", rerank::Origin::Local),
            ],
        );
        rejected(
            &d.send(Command::RerankScores {
                ticket,
                scores: Some(vec![0, 100]),
            }),
            Error::PrivacyDenied,
        );
        assert_eq!(d.bridge.controller.rejection.pair_count(), 0);
        assert_eq!(d.bridge.executor.writes, 0);
        d.bridge.executor.assert_zero_violations();
    }
}

#[test]
fn rerank_ticket_is_revoked_by_context_change_and_old_wire_frames_still_parse() {
    let mut d = Driver::new(Platform::Android);
    d.refresh("nihso");
    let ticket = reserve_rerank(
        &mut d,
        vec![
            wire_candidate(0, "nihso", rerank::Origin::Raw),
            wire_candidate(1, "你好", rerank::Origin::Local),
        ],
    );
    d.refresh("manual");
    rejected(
        &d.send(Command::RerankScores {
            ticket,
            scores: None,
        }),
        Error::StaleHandle,
    );
    // Fourth-batch frames have no M1 fields and still use the same envelope/commands.
    let old = r#"{"version":1,"request":"100","command":{"command":"enter_editor","editor":"10","field":"normal","allow_learning":true,"target":"verified"}}"#;
    let response: Response = serde_json::from_str(&d.bridge.handle_json(old)).unwrap();
    assert!(!response
        .events
        .iter()
        .any(|e| matches!(e, Event::Rejected { .. })));
    let old_candidate = r#"{"id":"1","text":"你好","consume_end":5}"#;
    let parsed: Candidate = serde_json::from_str(old_candidate).unwrap();
    assert_eq!(parsed.id, Id(1));
    d.bridge.executor.assert_zero_violations();
}

#[test]
fn private_rerank_does_not_read_existing_rejection_memory_or_accept_context() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        d.refresh("nihao");
        publish_correction_wire(&mut d, "你号");
        let revision = d.revision();
        ok(&d.send(Command::CaptureRejection {
            revision,
            chosen: Id(0),
        }));
        ok(&d.send(Command::LockAndCommit {
            revision,
            candidate: Some(Id(0)),
            learning: None,
        }));
        assert_eq!(d.bridge.controller.rejection.count("nihao", "你号"), 1);

        d.bridge.executor.switch(20, tx::FieldKind::Password);
        d.enter();
        d.refresh("nihao");
        let input = "nihao".to_owned();
        rejected(
            &d.send(Command::ReserveRerank {
                input: input.clone(),
                candidates: vec![
                    wire_candidate(0, "nihao", rerank::Origin::Raw),
                    wire_candidate(1, "你号", rerank::Origin::Learned),
                ],
                context: Some("前文".into()),
            }),
            Error::PrivacyDenied,
        );
        let ticket = reserve_rerank(
            &mut d,
            vec![
                wire_candidate(0, "nihao", rerank::Origin::Raw),
                wire_candidate(1, "你号", rerank::Origin::Learned),
            ],
        );
        let response = d.send(Command::RerankScores {
            ticket,
            scores: None,
        });
        ok(&response);
        let (ranked, _, _) = rerank_ready(&response);
        assert_eq!(ranked[0].text, "你号");
        assert!(!ranked[0].rejected);
        assert!(!ranked.iter().any(|c| c.rejected));
        assert_eq!(d.bridge.controller.rejection.count("nihao", "你号"), 1);
        assert_eq!(d.bridge.executor.writes, 1);
        d.bridge.executor.assert_zero_violations();
    }
}

#[test]
fn advanced_touch_glide_context_and_segmentation_roundtrip_without_writes() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        let scope: Scope = d.bridge.controller.transaction.scope().into();
        let a = spatial::center(b'a').unwrap();
        ok(&d.send(Command::CalibrateTouch {
            scope,
            intended_key: "a".into(),
            point: spatial::Point {
                x: a.x + 0.02,
                y: a.y,
            },
        }));
        let response = d.send(Command::SpatialDecode {
            scope,
            point: a,
            priors: vec![
                spatial::LetterPrior {
                    key: "a".into(),
                    probability: 0.8,
                },
                spatial::LetterPrior {
                    key: "s".into(),
                    probability: 0.2,
                },
            ],
            limit: 6,
        });
        ok(&response);
        assert!(response
            .events
            .iter()
            .any(|e| matches!(e,Event::SpatialDecoded{candidates,..} if candidates[0].key=="a")));
        let response = d.send(Command::GlideDecode {
            scope,
            points: b"helo"
                .iter()
                .map(|c| spatial::center(*c).unwrap())
                .collect(),
            dictionary: vec![spatial::WordPrior {
                word: "hello".into(),
                probability: 1.0,
            }],
            limit: 6,
        });
        ok(&response);
        assert!(response.events.iter().any(
            |e| matches!(e,Event::GlideDecoded{result,..} if result.candidates[0].word=="hello")
        ));
        let response = d.send(Command::SegmentPinyin {
            scope,
            dictionary: vec![
                prediction::PinyinTerm {
                    pinyin: "ni".into(),
                    text: "你".into(),
                    weight: 100,
                },
                prediction::PinyinTerm {
                    pinyin: "hao".into(),
                    text: "好".into(),
                    weight: 100,
                },
            ],
            max_edits: 1,
            budget: 1000,
        });
        ok(&response);
        assert!(response.events.iter().any(|e|matches!(e,Event::PinyinSegmented{result,..} if result.text.as_deref()==Some("你好"))));
        let response = d.send(Command::SegmentPinyinLocked {
            scope,
            locks: vec![prediction::partial::SegmentLock {
                start: 0,
                end: 2,
                raw: "ni".into(),
                text: "你".into(),
            }],
            dictionary: vec![prediction::PinyinTerm {
                pinyin: "hao".into(),
                text: "好".into(),
                weight: 100,
            }],
            max_edits: 0,
            budget: 100,
        });
        ok(&response);
        assert!(response.events.iter().any(|e|matches!(e,Event::PinyinSegmented{result,..} if result.text.as_deref()==Some("你好") && result.segments[1].start==2)));
        let state = d.bridge.executor.state;
        ok(&d.send(Command::RefreshContext {
            document_revision: state.document_revision,
            selection: state.selection,
            composition: "next".into(),
            before: "用 Docker".into(),
            after: "".into(),
        }));
        let now = d.bridge.controller.transaction.scope().into();
        let response = d.send(Command::PredictNext {
            scope: now,
            dictionary: vec![prediction::NextWord {
                left: "用 Docker".into(),
                next: "部署".into(),
                weight: 10,
            }],
            limit: 6,
        });
        ok(&response);
        assert!(response
            .events
            .iter()
            .any(|e| matches!(e,Event::Predicted{candidates,..} if candidates[0].text=="部署")));
        rejected(
            &d.send(Command::SpatialDecode {
                scope,
                point: a,
                priors: vec![spatial::LetterPrior {
                    key: "a".into(),
                    probability: 1.0,
                }],
                limit: 1,
            }),
            Error::StaleScope,
        );
        for field in [tx::FieldKind::Password, tx::FieldKind::Unknown] {
            d.bridge.executor.switch(20, field);
            d.enter();
            d.refresh("private");
            let private = d.bridge.controller.transaction.scope().into();
            rejected(
                &d.send(Command::CalibrateTouch {
                    scope: private,
                    intended_key: "a".into(),
                    point: a,
                }),
                Error::PrivacyDenied,
            );
            rejected(
                &d.send(Command::GlideDecode {
                    scope: private,
                    points: vec![],
                    dictionary: vec![],
                    limit: 1,
                }),
                Error::PrivacyDenied,
            );
            rejected(
                &d.send(Command::PredictNext {
                    scope: private,
                    dictionary: vec![],
                    limit: 1,
                }),
                Error::PrivacyDenied,
            );
            rejected(
                &d.send(Command::TouchCalibrationStats),
                Error::PrivacyDenied,
            );
            ok(&d.send(Command::ClearTouchCalibration));
        }
        assert_eq!(d.bridge.executor.writes, 0);
        d.bridge.executor.assert_zero_violations();
    }
}

fn arm_last_undo(d: &mut Driver, token: WriteToken, replaced: &str) {
    let s = d.bridge.executor.state;
    ok(&d.send(Command::ArmUndoCommit {
        token,
        document_revision: s.document_revision,
        selection: s.selection,
        replaced_text: replaced.into(),
    }));
}
#[test]
fn smart_backspace_uses_same_executor_new_token_then_restores_local_snapshot() {
    for platform in [Platform::Android, Platform::Harmony] {
        let mut d = Driver::new(platform);
        d.publish("你好");
        let response = d.commit(true);
        ok(&response);
        let token = write_token(&response);
        assert_eq!(d.bridge.executor.documents[&Id(10)], "你好");
        arm_last_undo(&mut d, token, "旧文");
        let response = d.send(Command::SmartBackspace);
        ok(&response);
        let undo = write_token(&response);
        assert_ne!(undo.transaction, token.transaction);
        assert_eq!(d.bridge.executor.documents[&Id(10)], "旧文");
        assert!(d.bridge.controller.transaction.snapshot().is_none());
        let s = d.bridge.executor.state;
        ok(&d.send(Command::RestoreUndoEditing {
            document_revision: s.document_revision,
            selection: s.selection,
            before: "".into(),
            after: "".into(),
        }));
        let snapshot = d.bridge.controller.transaction.snapshot().unwrap();
        assert_eq!(snapshot.raw().text(), "nihao");
        assert_eq!(snapshot.preferred().text(), "你好");
        assert_eq!(d.bridge.executor.writes, 2);
        assert_eq!(d.frequency(), 1); // undo never learns again
        rejected(&d.send(Command::SmartBackspace), Error::InvalidState);
        d.bridge.executor.assert_zero_violations();
    }
}
#[test]
fn undo_version_focus_unknown_and_native_receipt_checks_fail_closed() {
    for platform in [Platform::Android, Platform::Harmony] {
        for event in 0..4 {
            let mut d = Driver::new(platform);
            d.publish("你好");
            let response = d.commit(false);
            let token = write_token(&response);
            if event == 0 {
                let s = d.bridge.executor.state;
                rejected(
                    &d.send(Command::ArmUndoCommit {
                        token,
                        document_revision: s.document_revision,
                        selection: s.selection,
                        replaced_text: "伪造".into(),
                    }),
                    Error::StaleScope,
                );
                assert_eq!(d.bridge.executor.writes, 1);
                continue;
            }
            arm_last_undo(&mut d, token, "旧文");
            match event {
                1 => {
                    d.bridge.executor.state.document_revision.0 += 1;
                }
                2 => {
                    d.bridge.executor.switch(20, tx::FieldKind::Normal);
                    d.enter();
                    d.refresh("new");
                }
                _ => {
                    d.bridge.executor.fault = Fault::Unknown;
                }
            }
            let response = d.send(Command::SmartBackspace);
            if event == 3 {
                ok(&response);
                assert_eq!(
                    d.bridge.controller.transaction.phase(),
                    tx::Phase::OutcomeUnknown
                );
                let s = d.bridge.executor.state;
                rejected(
                    &d.send(Command::RestoreUndoEditing {
                        document_revision: s.document_revision,
                        selection: s.selection,
                        before: "".into(),
                        after: "".into(),
                    }),
                    Error::InvalidState,
                )
            } else {
                assert!(response
                    .events
                    .iter()
                    .any(|e| matches!(e, Event::Rejected { .. })));
                assert_eq!(d.bridge.executor.writes, 1)
            }
            d.bridge.executor.assert_zero_violations();
        }
    }
}

#[test]
fn native_personal_learning_ranks_acked_phrase_and_honors_disable_delete_and_reset() {
    use crate::ime_native::{Kind, NativeImeEngine};
    use sha2::Digest;
    let mut d = Driver::new(Platform::Android);
    // Two whole-phrase dictionary edges with a small, deterministic prior gap.
    let mut bytes = b"OLX1".to_vec();
    bytes.push(Kind::Pinyin as u8);
    bytes.extend(2u32.to_le_bytes());
    let mut pool = Vec::new();
    for (word, frequency) in [("你好", 100u32), ("拟好", 90)] {
        bytes.extend((pool.len() as u32).to_le_bytes());
        pool.extend(b"ni hao\0");
        pool.extend(frequency.to_le_bytes());
        pool.extend(word.as_bytes());
    }
    bytes.extend((pool.len() as u32).to_le_bytes());
    bytes.extend(pool);
    let digest = sha2::Sha256::digest(&bytes).into();
    let pack = crate::ime_native::Pack::load(bytes, digest).unwrap();
    d.bridge.controller.native_engine = NativeImeEngine::new(
        crate::ime_native::Mode::Keys(crate::ime_pro::Scheme::Full), vec![pack],
    ).unwrap();
    d.bridge.controller.native_engine.set_models(Default::default());
    d.bridge.controller.native_resources_ready = true;
    d.bridge.controller.rank32_enabled = true;
    let query = |d: &mut Driver| {
        let reply = d.bridge.generate_text_candidates(TextCandidateRequest {
            raw: "nihao".into(), context: String::new(), scheme: crate::ime_pro::Scheme::Full,
        });
        assert_eq!(reply.status, None);
        reply.candidates[0].text.clone()
    };
    assert_eq!(query(&mut d), "你好");
    d.publish("拟好");
    ok(&d.send(Command::LockAndCommit {
        revision: d.revision(), candidate: Some(Id(1)), learning: Some(LearningIntent::FrequentWord),
    }));
    assert_eq!(d.bridge.controller.rank32_stats.len(d.bridge.controller.transaction.policy()), Ok(1));
    let interactive = |d: &mut Driver| {
        d.refresh("nihao");
        ok(&d.send(Command::QueryNativeCandidates {
            scope: d.bridge.controller.transaction.scope().into(),
            revision: d.revision(),
        }));
        d.bridge.controller.transaction.snapshot().unwrap().candidates()[0].text().to_owned()
    };
    assert_eq!(query(&mut d), "拟好");
    assert_eq!(interactive(&mut d), "拟好");
    assert_eq!(d.bridge.controller.native_personal_scorer("ni")("", "拟好"), 0);
    for paused in [true, false] {
        ok(&d.send(Command::PauseLearning { class: learning::Class::FrequentWord, paused }));
        assert_eq!(interactive(&mut d), if paused { "你好" } else { "拟好" });
    }
    d.bridge.controller.rank32_enabled = false;
    assert_eq!(query(&mut d), "你好");
    assert_eq!(interactive(&mut d), "你好");
    d.bridge.controller.rank32_enabled = true;
    ok(&d.send(Command::EnterEditor {
        editor: Id(10), field: tx::FieldKind::Normal, allow_learning: false, target: tx::Target::Verified,
    }));
    assert_eq!(query(&mut d), "你好");
    assert_eq!(interactive(&mut d), "你好");
    for field in [tx::FieldKind::Password, tx::FieldKind::Unknown] {
        d.bridge.executor.switch(20, field);
        d.enter();
        assert_eq!(d.bridge.controller.native_personal_scorer("nihao")("", "拟好"), 0);
    }
    d.bridge.executor.switch(10, tx::FieldKind::Normal);
    d.enter();
    assert_eq!(query(&mut d), "拟好");
    ok(&d.send(Command::ClearRank32Learning));
    assert_eq!(query(&mut d), "你好");
    d.refresh("nihao");
    d.publish("拟好");
    ok(&d.send(Command::LockAndCommit {
        revision: d.revision(), candidate: Some(Id(1)), learning: Some(LearningIntent::FrequentWord),
    }));
    assert_eq!(query(&mut d), "拟好");
    ok(&d.send(Command::DeleteLearning {
        class: learning::Class::FrequentWord, context: None, word: "拟好".into(),
    }));
    assert_eq!(query(&mut d), "你好");
    d.bridge.executor.assert_zero_violations();
}

//! Exercise the production dictation pipeline, provider usage observer and SQLite writer together.
use super::{serve_omni_responses, write_channel_secret};
use crate::{
    credentials::{CredentialNamespace, LLM_API_KEY_ACCOUNT, LLM_ENDPOINT_ACCOUNT},
    testing::{
        FixtureAudioRecorder, FixtureInsertionAction, FixtureTextInserter,
        FixtureTranscriptionEngine, TestDataDir,
    },
    usage_ledger::{
        aggregate_usage, ServiceKind, ServiceOutcome, ServicePurpose, UsageFilter, UsageLedger,
        UsageRecorder,
    },
    BackendConfig, BackendDependencies, DictationStartOptions, InMemoryCredentialStore,
    InsertOutcome, OpenLessBackend, PipelineDictationEngine, SharedCloudTextPolisher,
    TokioTaskSpawner,
};
use std::{collections::HashSet, sync::Arc, time::Instant};

const RAW: &str = "整理本周产品评审要点。";
const POLISHED: &str = "data: {\"choices\":[{\"delta\":{\"content\":\"本周产品评审要点。\"},\"finish_reason\":\"stop\"}]}\n\n\
    data: {\"choices\":[],\"usage\":{\"prompt_tokens\":128,\"completion_tokens\":16,\"prompt_tokens_details\":{\"cached_tokens\":64}}}\n\n\
    data: [DONE]\n\n";
const TRANSLATED: &str = "data: {\"choices\":[{\"delta\":{\"content\":\"[[OPENLESS_POLISHED_SOURCE]]\\n本周产品评审要点。\\n[[OPENLESS_TRANSLATION]]\\nWeekly review notes.\"},\"finish_reason\":\"stop\"}]}\n\n\
    data: {\"choices\":[],\"usage\":{\"prompt_tokens\":256,\"completion_tokens\":20,\"prompt_tokens_details\":{\"cached_tokens\":192}}}\n\n\
    data: [DONE]\n\n";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn loopback_dictation_bursts_persist_translation_and_cache_usage() {
    let pairs =
        std::env::var("OPENLESS_DICTATION_PAIRS").map_or(2, |s| s.parse::<usize>().unwrap());
    assert!(pairs > 0);
    let responses = [("200 OK", POLISHED), ("200 OK", TRANSLATED)].repeat(pairs);
    let (endpoint, bodies, server) = serve_omni_responses(responses).await;
    let creds = Arc::new(InMemoryCredentialStore::default());
    for (account, value) in [
        (LLM_ENDPOINT_ACCOUNT, endpoint.as_str()),
        (LLM_API_KEY_ACCOUNT, "fixture"),
    ] {
        write_channel_secret(&creds, CredentialNamespace::Llm, "ark", account, value).await;
    }
    let data = TestDataDir::new("dictation-cache");
    let ledger = Arc::new(UsageLedger::at_data_dir(data.path()).unwrap());
    let usage = Arc::new(UsageRecorder::start(ledger).unwrap());
    let recorder = Arc::new(FixtureAudioRecorder::new(vec![[1, 2].repeat(1600)], vec![]));
    let inserter = Arc::new(FixtureTextInserter::with_outcome(InsertOutcome::Inserted));
    let mut deps = BackendDependencies::unsupported();
    deps.task_spawner = Arc::new(TokioTaskSpawner);
    deps.services.usage_recorder = Some(usage.clone());
    deps.credential_store = creds.clone();
    deps.text_inserter = inserter.clone();
    deps.dictation_engine = Arc::new(PipelineDictationEngine::new(
        recorder.clone(),
        Arc::new(FixtureTranscriptionEngine::successful(RAW, 100)),
        Arc::new(SharedCloudTextPolisher::new(creds)),
    ));
    let config = || BackendConfig {
        data_dir: data.path().into(),
        ..Default::default()
    };
    let backend = OpenLessBackend::new(config(), deps).unwrap();
    backend.start().await.unwrap();
    let mut prefs = backend.get_preferences();
    prefs.active_llm_provider = "ark".into();
    prefs.translation_target_language = "English".into();
    prefs.working_languages = vec!["简体中文".into()];
    prefs.polish_context_window_minutes = 0;
    backend.set_preferences(prefs).unwrap();
    backend.activate_style_pack("builtin.light").unwrap();
    let mut ids = Vec::with_capacity(pairs * 2);
    for i in 0..pairs * 2 {
        let translation = i % 2 == 1;
        let expected = if translation {
            "Weekly review notes."
        } else {
            "本周产品评审要点。"
        };
        let started = Instant::now();
        let id = backend
            .start_dictation_with_options(DictationStartOptions {
                insert_text: true,
                translation_requested: translation,
                ..Default::default()
            })
            .await
            .unwrap();
        ids.push(id.to_string());
        backend.stop_dictation_session(id).await.unwrap();
        let completed = backend
            .read_history_entry(&id.to_string())
            .unwrap()
            .unwrap();
        assert_eq!(completed.raw_transcript, RAW);
        assert_eq!(completed.final_text, expected);
        assert_eq!(completed.translation_active, translation);
        assert_eq!(
            completed.insert_status,
            crate::types::HistoryInsertStatus::Inserted
        );
        let request = bodies.lock().pop().unwrap();
        assert_eq!(request["stream"], true);
        assert!(request.to_string().contains(RAW));
        let (records, failures) = usage.snapshot().unwrap();
        assert_eq!(failures, 0);
        assert_eq!(
            records
                .iter()
                .filter(|r| r.kind == ServiceKind::Llm)
                .count(),
            i + 1
        );
        println!(
            "SAMPLE dictation {i} {} {}",
            started.elapsed().as_micros(),
            std::process::id()
        );
    }
    server.await.unwrap();
    assert!(bodies.lock().is_empty());
    assert_eq!(recorder.stop_count(), pairs * 2);
    let inserts: Vec<_> = inserter
        .actions()
        .into_iter()
        .filter_map(|action| match action {
            FixtureInsertionAction::Insert { session_id, .. } => Some(session_id.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(ids.iter().collect::<HashSet<_>>().len(), ids.len());
    assert!(
        inserts == ids,
        "each session must be inserted exactly once in order"
    );
    let (records, failures) = usage.snapshot().unwrap();
    assert_eq!(failures, 0);
    let filter = UsageFilter {
        kind: Some(ServiceKind::Llm),
        ..Default::default()
    };
    let m = aggregate_usage(&records, &filter).totals;
    assert_eq!(m.comparable_calls, pairs * 2);
    assert_eq!(m.comparable_cached_tokens, 256 * pairs as u128);
    assert_eq!(m.comparable_input_tokens, 384 * pairs as u128);
    assert_eq!(m.output_tokens, 36 * pairs as u128);
    for purpose in [
        ServicePurpose::Translation,
        ServicePurpose::DictationPostprocess,
    ] {
        let mut bucket = records
            .iter()
            .filter(|r| r.kind == ServiceKind::Llm && r.purpose == purpose);
        assert_eq!(bucket.clone().count(), pairs);
        assert!(bucket.all(|r| r.outcome == ServiceOutcome::Succeeded));
    }
    println!(
        "LEDGER calls={} cached={} input={} output={} dropped={failures}",
        m.calls, m.comparable_cached_tokens, m.comparable_input_tokens, m.output_tokens
    );
    backend.shutdown().await.unwrap();
    drop(backend);
    drop(usage);
    let reopened = OpenLessBackend::new(config(), BackendDependencies::unsupported()).unwrap();
    reopened.start().await.unwrap();
    assert_eq!(
        reopened.get_preferences().translation_target_language,
        "English"
    );
    assert_eq!(
        reopened.get_preferences().active_style_pack_id,
        "builtin.light"
    );
    let history = reopened.list_history().unwrap();
    let retained = ids.len().min(crate::history::HISTORY_CAP);
    assert_eq!(history.len(), retained);
    for (row, expected) in history.iter().zip(ids.iter().rev()) {
        assert_eq!(&row.id, expected);
    }
    println!(
        "HISTORY inserted={} retained={retained} newest_first=true",
        ids.len()
    );
    assert_eq!(
        UsageLedger::at_data_dir(data.path())
            .unwrap()
            .list()
            .unwrap(),
        records
    );
    reopened.shutdown().await.unwrap();
}

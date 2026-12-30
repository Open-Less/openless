use super::*;

#[test]
fn history_snapshot_uses_one_revision_and_the_stores_tie_breaker() {
    let (backend, _) = backend();
    let day = backend.clock.today_local().to_string();
    backend
        .append_history(history_session("saved"), 0, None)
        .unwrap();
    for app in ["Zulu", "Echo", "Delta", "Charlie", "Bravo", "Alpha", "Zulu"] {
        backend.activity.bump_app(&day, Some(app)).unwrap();
    }
    backend.record_activity(&day, 100, 200).unwrap();
    let snapshot = backend.history_snapshot().unwrap();
    assert_eq!(snapshot.revision, backend.history_revision());
    assert_eq!(snapshot.records[0].id, "saved");
    assert_eq!(
        snapshot.overview.apps,
        [
            ("Zulu".into(), 2),
            ("Alpha".into(), 1),
            ("Bravo".into(), 1),
            ("Charlie".into(), 1),
            ("Delta".into(), 1),
        ]
    );
    assert_eq!(snapshot.overview.total, 1);
}

#[test]
fn usage_keeps_local_voice_after_clearing_the_ledger() {
    use crate::history::report::ReportPeriod;
    use crate::usage_ledger::{ServicePurpose, UsageLedger, UsageRecorder};
    let dir = TestDataDir::new("usage-report");
    let mut deps = BackendDependencies::unsupported();
    let ledger = Arc::new(UsageLedger::at_data_dir(dir.path()).unwrap());
    deps.services.usage_recorder = Some(Arc::new(UsageRecorder::start(ledger).unwrap()));
    let core = OpenLessBackend::new(
        BackendConfig {
            data_dir: dir.path().to_owned(),
            ..Default::default()
        },
        deps,
    )
    .unwrap();
    let mut voice = history_session("voice");
    voice.asr_provider = Some("speech".into());
    voice.llm_provider = Some("text".into());
    voice.translation_active = true;
    let mut note = history_session("note");
    note.source = HistorySource::QuickNote;
    for row in [voice, note] {
        core.append_history(row, 0, None).unwrap();
    }
    core.clear_usage().unwrap();
    let report = core.usage_report(ReportPeriod::Last7Days).unwrap();
    assert_eq!(report.all.daily_counts().0, 1);
    assert_eq!(report.all.duration_ms, Some(1000));
    assert_eq!(report.all.recognition_calls, 1);
    assert_eq!(report.all.text_calls, 1);
    assert_eq!(report.all.total_calls(), 2);
    let empty = report.slice(Some(ServicePurpose::Translation));
    assert_eq!(empty.days.len(), 7);
    assert_eq!(empty.daily_counts(), (0, 0, 0.0));
    assert_eq!(empty.duration_ms, None);
    assert_eq!(core.list_history().unwrap().len(), 2);
}

#[test]
fn usage_observes_the_inclusive_local_window_and_unknown_audio_length() {
    use crate::history::report::ReportPeriod;
    use crate::usage_ledger::report::UsageReport;
    let now: jiff::ZonedDateTime = "2024-03-12T15:00:00-04:00[America/New_York]"
        .parse()
        .unwrap();
    let history = [
        "2024-03-06T04:59:59.999Z",
        "2024-03-06T05:00:00Z",
        "2024-03-12T19:00:00Z",
        "2024-03-12T19:00:00.001Z",
        "bad-time",
    ]
    .into_iter()
    .map(|time| {
        let mut entry = history_session(time);
        entry.created_at = time.into();
        if time == "2024-03-12T19:00:00Z" {
            entry.pipeline_mode = Some("multimodal".into());
            entry.llm_provider = Some("omni".into());
            entry.asr_provider = Some("ignored".into());
            entry.duration_ms = None;
        }
        entry
    })
    .collect();
    let report =
        UsageReport::from_records(&now, ReportPeriod::Last7Days, history, vec![], 4).unwrap();
    assert_eq!(report.missed, 4);
    assert_eq!(report.all.daily_counts().0, 2);
    assert_eq!(report.all.days[0].1, 1);
    assert_eq!(report.all.days[6].1, 1);
    assert_eq!(report.all.duration_ms, None);
    assert_eq!(report.all.multimodal_calls, 1);
    assert_eq!(report.all.recognition_calls, 0);
}

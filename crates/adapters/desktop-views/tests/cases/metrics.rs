use super::*;

#[test]
fn overview_distinguishes_today_from_the_period_and_archive_and_links_to_services() {
    let mut h = Harness::open();
    h.see("overview.metricChars");
    h.see("12");
    h.see("overview.metricTotal");
    h.see("241");
    h.core.archive.replace((10, 500));
    h.event(EventPayload::Changed(Feature::History));
    h.see("10");
    h.see("500");
    assert!(!h.visible("241"));
    h.see("overview.metricAvg");
    h.click("overview.serviceHint.llm");
    h.see("settings.providers.pipelineModeLabel");
}

#[test]
fn translation_languages_and_usage_cache_are_independent() {
    let mut h = Harness::open();
    h.route("nav.group.tools", "nav.translation");
    h.click("中文");
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..})if settings.capture.working_languages.contains(&LanguageTag("zh".into()))&&settings.translation_language.is_none()));
    h.click("shell.footer.usage");
    h.see("ledger.rate");
    h.see("desktop.percent 30.0");
    h.see("18 / 60");
    h.see("usage.cacheCoverage 1 2");
    h.see("usage.cacheStatusPartial");
    h.see("ledger.reads 18");
    h.see("ledger.writes 9");
    h.see("ledger.asr");
    h.click("ledger.services");
    h.see("ledger.cache");
    h.see("Text · Revision");
}

#[test]
fn day_navigation_pointer_seeking_and_dsp_slider_reach_their_controls() {
    let mut h = Harness::open();
    h.hover_day();
    h.click("nav.history");
    h.click("history.playRecording");
    h.seek_fraction("desktop.pause", 0.75);
    h.expect(|c| {
        matches!(
            c,
            Command::History(HistoryCommand::PlayFrom {
                recording: RecordingId(18),
                position_ms: 48_750
            })
        )
    });
    h.click("shell.footer.settings");
    h.click("modal.sections.advanced");
    h.click("settings.advancedPages.voiceEnhancementTitle");
    h.seek_fraction("settings.recording.dsp.strength", 0.75);
    h.expect(|c|matches!(c,Command::Lifecycle(LifecycleCommand::ProposeSettings{settings,..})if settings.capture.dsp.noise_strength==75));
}

#[test]
fn overview_can_expand_the_application_ranking_and_open_the_exact_recent_item() {
    let mut h = Harness::open();
    h.see("overview.activityActiveDays");
    h.see("overview.activityPeakDay");
    h.see("overview.activityDailyAverage");
    assert!(!h.visible("Notes"));
    h.tab_to("overview.activityAppsLabel");
    h.input(Input::Key(Key::Enter));
    h.see("Notes");
    h.click("overview.activityAppsLabel");
    assert!(!h.visible("Notes"));
    h.click("overview.metricName.duration");
    h.click("overview.period.last30Days");
    h.click_nth("common.copy", 1);
    assert!(
        h.effects()
            .iter()
            .any(|e| matches!(e,Effect::Copy(s) if s=="记录二"))
    );
    h.click("记录二");
    h.see("history.title");
    h.click("history.playRecording");
    h.expect(|c| matches!(c, Command::History(HistoryCommand::Play(RecordingId(18)))));
}

#[test]
fn usage_can_switch_to_purpose_and_services_and_changes_report_period() {
    let mut h = Harness::open();
    h.click("shell.footer.usage");
    h.click("ledger.purpose");
    h.see("ledger.dictation");
    h.click("ledger.services");
    h.see("Cloud ASR");
    h.click("overview.period.last30Days");
    assert!(h.core.queries.lock().unwrap().iter().any(|q|matches!(q,SnapshotRequest::Usage(query) if query.time.as_ref().is_some_and(|t|t.end_exclusive.0-t.start_inclusive.0==30*86400000))));
}

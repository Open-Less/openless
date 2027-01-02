use super::*;
use openless_facade::lifecycle::{Diagnostic, DiagnosticResult, HISTORY_MAX, HISTORY_MIN};
use openless_facade::providers::{HotwordTrace, ProviderCommand, TraceControl};
#[derive(Default)]
pub(super) struct Probe {
    request: Option<u64>,
    operation: Option<OperationId>,
    result: Option<DiagnosticResult>,
    trace: Option<HotwordTrace>,
    polling: Option<u64>,
    next_tick: u64,
}
impl Desktop {
    pub(crate) fn cancel_diagnostics(&mut self) {
        let previous = std::mem::take(&mut self.settings.diagnostics);
        if let Some(trace) = previous.trace {
            self.command(Command::Providers(ProviderCommand::HotwordTrace(
                TraceControl::Stop(trace.generation),
            )))
        }
        if let Some(id) = previous.operation {
            self.command(Command::Cancel(id))
        }
    }
    pub(crate) fn poll_hotwords(&mut self) {
        let probe = &self.settings.diagnostics;
        if let Some(trace) = &probe.trace
            && probe.polling.is_none()
            && self.env.uptime.0 >= probe.next_tick
        {
            self.trace_request(TraceControl::Read(trace.generation));
        }
    }
    fn trace_request(&mut self, action: TraceControl) {
        let request = self.new_id();
        self.settings.diagnostics.polling = Some(request);
        self.start_tracked(
            Command::Providers(ProviderCommand::HotwordTrace(action)),
            move |d| {
                if d.settings.diagnostics.polling == Some(request) {
                    d.cancel_diagnostics()
                }
            },
            |_, _| {},
            move |d, _, reply| {
                if d.settings.diagnostics.polling != Some(request) {
                    if matches!(action, TraceControl::Start)
                        && let Ok(OperationOutput::HotwordTrace(Some(trace))) = reply
                    {
                        d.command(Command::Providers(ProviderCommand::HotwordTrace(
                            TraceControl::Stop(trace.generation),
                        )))
                    }
                    return;
                }
                d.settings.diagnostics.polling = None;
                match reply {
                    Ok(OperationOutput::HotwordTrace(Some(trace))) => {
                        d.settings.diagnostics.trace = Some(trace);
                        d.settings.diagnostics.next_tick =
                            d.env.uptime.0.saturating_add(1_000_000_000);
                    }
                    Ok(OperationOutput::HotwordTrace(None)) => d.cancel_diagnostics(),
                    _ => {
                        d.cancel_diagnostics();
                        d.error("settings.debug.hotwordError")
                    }
                }
            },
        );
    }
    fn diagnose(&mut self, task: Diagnostic) {
        self.cancel_diagnostics();
        let request = self.new_id();
        self.settings.diagnostics.request = Some(request);
        self.start_tracked(
            Command::Lifecycle(LifecycleCommand::Diagnose(task)),
            move |d| {
                if d.settings.diagnostics.request == Some(request) {
                    d.cancel_diagnostics()
                }
            },
            move |d, id| {
                if d.settings.diagnostics.request == Some(request) {
                    d.settings.diagnostics.operation = Some(id)
                } else {
                    d.command(Command::Cancel(id))
                }
            },
            move |d, _, result| {
                if d.settings.diagnostics.request != Some(request) {
                    return;
                }
                // The one-shot probe and live provider trace can complete in either order.
                d.settings.diagnostics.request = None;
                d.settings.diagnostics.operation = None;
                match result {
                    Ok(OperationOutput::Diagnostic(value)) => {
                        d.settings.diagnostics.result = Some(value)
                    }
                    Err(error) => d.operation_error(error),
                    _ => {}
                }
            },
        );
    }
    pub(super) fn diagnostics(&self, u: &Ui, privacy: bool) -> Control {
        let options: &[(&str, Diagnostic)] = if privacy {
            &[
                ("settings.permissions.checkNetwork", Diagnostic::Network),
                ("desktop.hotkeyRetry", Diagnostic::RetryHotkeys),
            ]
        } else {
            &[
                ("uiRefinement.startup", Diagnostic::Startup),
                ("settings.debug.cursorProbeBtn", Diagnostic::Cursor),
            ]
        };
        let state = &self.settings.diagnostics;
        let mut actions = vec![];
        for &(key, task) in options {
            actions.push(
                u.button(key, Button::Secondary, move |d| d.diagnose(task))
                    .active_if(state.request.is_none()),
            )
        }
        if !privacy {
            if state.trace.is_some() || state.polling.is_some() {
                actions.push(u.button(
                    "settings.debug.hotwordStop",
                    Button::Secondary,
                    Self::cancel_diagnostics,
                ));
            } else {
                actions.push(
                    u.button("settings.debug.hotwordStart", Button::Secondary, |d| {
                        d.diagnose(Diagnostic::Hotwords);
                        d.trace_request(TraceControl::Start);
                    })
                    .active_if(state.request.is_none()),
                );
            }
        }
        if state.request.is_some() {
            actions.push(u.button("common.cancel", Button::Ghost, Self::cancel_diagnostics))
        }
        let mut body = vec![u.row(actions).wrap()];
        let duration = |v| {
            u.text(
                u.count("common.durationMillis", v),
                13.,
                Weight::Medium,
                u.p.ink,
            )
            .width(136.)
        };
        match state.result.as_ref() {
            Some(DiagnosticResult::Startup {
                core_ms,
                storage_ms,
                window_ms,
                first_frame_ms,
            }) => {
                for (name, value) in [
                    ("desktop.startupStorage", storage_ms),
                    ("desktop.startupCore", core_ms),
                    ("desktop.startupWindow", window_ms),
                    ("desktop.startupFrame", first_frame_ms),
                ] {
                    body.push(u.row(vec![u.label(name).grow(), duration(*value)]))
                }
            }
            Some(DiagnosticResult::Cursor {
                application,
                selected_chars,
                writable,
            }) => {
                body.push(u.document(application));
                body.push(u.text(
                    u.count("diagnostics.characters", selected_chars),
                    13.,
                    Weight::Medium,
                    u.p.ink,
                ));
                body.push(u.label(if *writable {
                    "diagnostics.writable"
                } else {
                    "settings.riskRead"
                }));
            }
            Some(DiagnosticResult::Network { elapsed_ms }) => body.push(u.row(vec![
                u.label("settings.permissions.networkOk").grow(),
                duration(*elapsed_ms),
            ])),
            Some(DiagnosticResult::HotkeysReady) => {
                body.push(u.label("settings.permissions.hotkeyInstalled"))
            }
            Some(DiagnosticResult::Hotwords(words)) => {
                body.push(u.hint("settings.debug.hotwordDesc"));
                body.push(u.document(u.fmt(
                    "settings.debug.hotwordCandidates",
                    &[("n", words.len().to_string())],
                )));
            }
            None => {}
        }
        if let Some(trace) = &state.trace {
            if trace.requests.is_empty() {
                body.push(u.hint("settings.debug.hotwordWait"))
            }
            for row in trace.requests.iter().rev() {
                body.push(u.document(format!(
                    "{} · {}",
                    row.service.0,
                    u.fmt(
                        "settings.debug.hotwordCandidates",
                        &[("n", row.candidate_count.to_string())]
                    )
                )));
                if row.sent.is_empty() {
                    body.push(u.hint("settings.debug.hotwordNone"))
                } else {
                    body.push(u.document(row.sent.join(" · ")))
                }
            }
        }
        if let Some(p) = self.preferences().map(|v| &v.settings) {
            if privacy {
                body.extend([
                    self.preference_input(
                        u,
                        "settings.recording.historyRetentionLabel",
                        p.desktop.history_retention_days.to_string(),
                        |p, v| p.desktop.history_retention_days = v,
                    ),
                    self.preference_input(
                        u,
                        "settings.recording.historyMaxEntriesLabel",
                        p.desktop
                            .history_limit
                            .map_or_else(String::new, |v| v.to_string()),
                        |p, v: Limit<HISTORY_MIN, HISTORY_MAX>| p.desktop.history_limit = v.0,
                    ),
                    self.preference_input(
                        u,
                        "settings.recording.polishContextWindowLabel",
                        p.capture.polish_context_minutes.to_string(),
                        |p, v| p.capture.polish_context_minutes = v,
                    ),
                ]);
            } else {
                body.extend([
                    u.toggle(
                        "settings.recording.recordAudioForDebugLabel",
                        p.desktop.debug_audio,
                        |d, v| d.edit_preferences(move |p| p.desktop.debug_audio = v),
                    ),
                    u.toggle(
                        "settings.recording.debugArchiveProcessedLabel",
                        p.desktop.archive_processed,
                        |d, v| d.edit_preferences(move |p| p.desktop.archive_processed = v),
                    ),
                    u.toggle(
                        "settings.recording.debugArchiveRawLabel",
                        p.desktop.archive_raw,
                        |d, v| d.edit_preferences(move |p| p.desktop.archive_raw = v),
                    ),
                    self.preference_input(
                        u,
                        "settings.recording.audioRecordingMaxEntriesLabel",
                        p.desktop
                            .audio_limit
                            .map_or_else(String::new, |v| v.to_string()),
                        |p, v: Limit<1, { u32::MAX }>| p.desktop.audio_limit = v.0,
                    ),
                ]);
            }
        }
        self.settings_rows(u, body)
    }
    pub(super) fn preference_input<T: std::str::FromStr + Clone + 'static>(
        &self,
        u: &Ui,
        key: &'static str,
        current: String,
        update: fn(&mut Preferences, T),
    ) -> Control {
        let value = self.settings.edits.get(key).unwrap_or(&current);
        let field = u.editor(
            ("option", key),
            key,
            value,
            Field::Single,
            move |d, value| {
                d.settings.edits.insert(key, value);
            },
        );
        let save = u
            .tap(
                ("save", key),
                u.t("channelEditor.save"),
                Kind::Button(Button::Secondary),
                move |d| {
                    if let Some(value) = d.settings.edits.get(key) {
                        match value.parse() {
                            Ok(value) => {
                                d.edit_preferences(move |p| update(p, value));
                                d.settings.edits.remove(key);
                            }
                            Err(_) => d.error("settings.invalidNumber"),
                        }
                    }
                },
            )
            .active_if(value != &current);
        let description = match key {
            "settings.recording.historyMaxEntriesLabel" => {
                Some("settings.recording.historyMaxEntriesDesc")
            }
            "settings.recording.audioRecordingMaxEntriesLabel" => {
                Some("settings.recording.audioRecordingMaxEntriesDesc")
            }
            "settings.recording.autoEnterAfterInsertDelayLabel" => {
                Some("settings.recording.autoEnterAfterInsertDelayDesc")
            }
            "settings.recording.polishSkipMaxCharsLabel" => {
                Some("settings.recording.polishSkipMaxCharsDesc")
            }
            "settings.recording.historyRetentionLabel" => {
                Some("settings.recording.historyRetentionDesc")
            }
            _ => None,
        };
        self.input_setting(u, field, save, description)
    }
}
#[derive(Clone)]
pub(super) struct Bounded<const MIN: u32, const MAX: u32>(pub u32);
impl<const MIN: u32, const MAX: u32> std::str::FromStr for Bounded<MIN, MAX> {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, ()> {
        s.trim()
            .parse()
            .ok()
            .filter(|value| (MIN..=MAX).contains(value))
            .map(Self)
            .ok_or(())
    }
}

#[derive(Clone)]
pub(super) struct Limit<const MIN: u32, const MAX: u32>(pub Option<u32>);
impl<const MIN: u32, const MAX: u32> std::str::FromStr for Limit<MIN, MAX> {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, ()> {
        if s.trim().is_empty() {
            Ok(Self(None))
        } else {
            s.parse::<Bounded<MIN, MAX>>().map(|v| Self(Some(v.0)))
        }
    }
}
pub(super) type Optional = Limit<0, { u32::MAX }>;

use super::*;

#[derive(Default)]
pub(super) struct Player {
    recording: Option<RecordingId>,
    position: u64,
    operation: Option<OperationId>,
    request: u64,
}
impl Desktop {
    pub(crate) fn show_record_list(&mut self) {
        self.history.detail = false;
    }
    pub(crate) fn record_key(&mut self, searching: bool, key: openless_desktop_ui_kit::Key) {
        use openless_desktop_ui_kit::Key;
        if !matches!(self.nav.page, Route::History | Route::Notes) {
            return;
        }
        let list = self.notes() as usize;
        let history = &self.history;
        let selected = history
            .records
            .iter()
            .position(|r| Some(r.id) == history.selected[list]);
        match key {
            Key::Escape if searching => self.search_records(String::new()),
            Key::Escape if history.selecting => {
                self.history.selecting = false;
                self.history.copying = None;
                self.history.checked.clear();
            }
            Key::Escape if history.playback.recording.is_some() => {
                self.stop_playback();
                self.history.playback = Player::default();
            }
            Key::Escape => self.show_record_list(),
            Key::Down | Key::Up | Key::Enter => {
                let next = match (selected, key) {
                    (Some(i), Key::Down) => i + 1,
                    (Some(i), Key::Up) => i.saturating_sub(1),
                    _ => selected.unwrap_or(0),
                };
                let Some(row) = history.records.get(next) else {
                    return;
                };
                let detail = key == Key::Enter || (!searching && history.detail);
                let id = row.id;
                self.select_record(id);
                self.history.reveal = Some(identity(("record", id)));
                self.history.detail = detail;
            }
            Key::Space | Key::Left | Key::Right if !searching => {
                let Some(row) = selected.map(|i| &history.records[i]) else {
                    return;
                };
                let Some(audio) = row.recording else { return };
                let player = &history.playback;
                let loaded = player.recording == Some(audio);
                let playing = player.operation.is_some() && loaded;
                if key == Key::Space {
                    if playing {
                        self.stop_playback()
                    } else {
                        self.play(audio, if loaded { player.position } else { 0 })
                    }
                } else if loaded {
                    let ms = if key == Key::Left {
                        player.position.saturating_sub(2000)
                    } else {
                        player
                            .position
                            .saturating_add(2000)
                            .min(row.duration.as_millis() as u64)
                    };
                    if playing {
                        self.play(audio, ms)
                    } else {
                        self.history.playback.position = ms
                    }
                }
            }
            _ => {}
        }
    }
    pub(crate) fn playback_progress(
        &mut self,
        operation: OperationId,
        recording: RecordingId,
        position_ms: u64,
    ) {
        let player = &mut self.history.playback;
        if player.operation == Some(operation) && player.recording == Some(recording) {
            player.position = position_ms;
        }
    }
    pub(super) fn stop_playback(&mut self) {
        self.history.playback.request = self.new_id();
        if let Some(id) = self.history.playback.operation.take() {
            self.command(Command::History(HistoryCommand::StopPlayback(id)));
        }
    }
    pub(super) fn play(&mut self, recording: RecordingId, position: u64) {
        self.stop_playback();
        let request = self.history.playback.request;
        self.history.playback.recording = Some(recording);
        self.history.playback.position = position;
        let command = if position == 0 {
            HistoryCommand::Play(recording)
        } else {
            HistoryCommand::PlayFrom {
                recording,
                position_ms: position,
            }
        };
        self.start(
            Command::History(command),
            move |d, id| {
                if d.history.playback.request == request {
                    d.history.playback.operation = Some(id)
                } else {
                    d.command(Command::History(HistoryCommand::StopPlayback(id)))
                }
            },
            move |d, id, result| {
                if d.history.playback.operation == Some(id) {
                    d.history.playback = Player::default();
                    if let Err(error) = result {
                        d.operation_error(error)
                    }
                }
            },
        );
    }
    pub(super) fn playback(&self, u: &Ui, recording: RecordingId, duration_ms: u64) -> Control {
        let state = &self.history.playback;
        let current = state.recording == Some(recording);
        let position_ms = if current { state.position } else { 0 };
        let playing = current && state.operation.is_some();
        let caption = if playing {
            "desktop.pause"
        } else {
            "history.playRecording"
        };
        u.live(
            ("play", recording),
            u.t(caption),
            Kind::Playback {
                playing,
                position_ms,
                duration_ms,
            },
            move |d, event| match event {
                Intent::Activate(_) if playing => d.stop_playback(),
                Intent::Activate(_) => d.play(recording, position_ms),
                Intent::Seek(_, ms) if playing => d.play(recording, ms),
                Intent::Seek(_, ms) => {
                    d.history.playback.position = ms;
                    d.history.playback.recording = Some(recording);
                }
                _ => {}
            },
        )
    }
}

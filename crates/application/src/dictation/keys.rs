use super::*;
use openless_assist_contract::{AssistCommand, SelectionTask};
use openless_knowledge_contract::{KnowledgeChange, KnowledgeCommand, KnowledgeCommit};
use openless_lifecycle_contract::{CliIntent, LifecycleCommand};

impl Speech {
    pub(super) fn listen(&mut self, p: &Preferences) -> ResultOf {
        let mut shortcuts = vec![];
        let mut bindings = vec![];
        for (action, key) in &p.capture.shortcuts {
            shortcuts.push(key.clone());
            {
                bindings.push((
                    *action,
                    key.gesture,
                    GestureRecognizer::new(key.clone()).map_err(error)?,
                ))
            }
        }
        if p.capture.quick_translate_taps.is_some() && p.translation_language.is_some() {
            for key in [Key::Shift(Side::Left), Key::Shift(Side::Right)] {
                if !shortcuts.iter().any(|s| s.chord.contains(&key)) {
                    shortcuts.push(Shortcut {
                        chord: vec![key],
                        gesture: Gesture::Toggle,
                    });
                }
            }
        }
        // Release the native hook before registering its replacement.
        self.keys = None;
        self.keys = Some(self.core.ports.dictation.hotkeys.listen(shortcuts));
        self.bindings = bindings;
        Ok(())
    }
    pub(super) async fn key(&mut self, event: KeyEvent) -> ResultOf {
        if event.key == Key::Escape
            && event.pressed
            && self.active.session.is_none()
            && let Some(id) = self
                .earlier
                .back()
                .and_then(|p| p.session.as_ref().map(|s| s.id))
        {
            return self.cancel_earlier(id).await;
        }
        if event.key == Key::Escape
            && event.pressed
            && self.active.session.is_some()
            && self.active.engine.committed()
        {
            self.active.retire_edits();
            return Ok(());
        }
        if event.key == Key::FinishRecording {
            if event.pressed
                && self
                    .active
                    .session
                    .as_ref()
                    .is_some_and(|s| s.owner == Some(HotkeyAction::Dictation))
                && self.active.engine.toggle_session()
                && self
                    .active
                    .settings
                    .as_ref()
                    .is_some_and(|p| p.capture.enter_to_finish)
                && let Some(id) = self.active.engine.input_session()
            {
                self.active
                    .engine
                    .command(DictationCommand::Stop(id))
                    .map_err(error)?;
            }
            return Ok(());
        }
        let owner = self.active.session.as_ref().and_then(|s| s.owner);
        let mut activation = None;
        let mut hold = None;
        for (action, gesture, recognizer) in &mut self.bindings {
            if let Some(pressed) = recognizer.key(event.clone()) {
                activation.get_or_insert((*action, *gesture, pressed));
            }
            if Some(*action) == owner {
                hold = recognizer.held_chord();
            }
        }
        self.active
            .engine
            .bound_key(event, hold, activation.is_some())
            .map_err(error)?;
        self.changed_target();
        if let Some((action, gesture, pressed)) = activation {
            use HotkeyAction::*;
            let command = match action {
                Dictation | Qa | Translation | QuickNote | LessComputerVoice | SelectionVoice => {
                    if let Some(session) = &self.active.session
                        && !(pressed && action == Dictation && self.can_overlap())
                    {
                        if session.owner == Some(action)
                            && pressed != (gesture == Gesture::Hold)
                            && matches!(
                                self.active.engine.state(),
                                DictationState::Listening { .. }
                            )
                        {
                            self.active
                                .engine
                                .command(DictationCommand::Stop(session.id))
                                .map_err(error)?;
                        }
                        return Ok(());
                    }
                    if !pressed {
                        return Ok(());
                    }
                    let prefs = self.active.settings.as_ref().ok_or(InvalidInput)?;
                    if action == Dictation
                        && prefs.voice_activation
                        && prefs.capture.link_shortcut
                        && prefs.capture.wake_phrase.is_some()
                        && !matches!(self.idle, standby::Idle::Blocked(_))
                    {
                        return self.pause(!self.paused);
                    }
                    let (purpose, command) = match action {
                        Qa => {
                            let conversation = self.core.events.read(|s| {
                                if let openless_assist_contract::AssistState::Conversation {
                                    session,
                                    ..
                                } = s.assist
                                {
                                    Some(session)
                                } else {
                                    None
                                }
                            });
                            (
                                Purpose::Assist(VoiceTask::Ask {
                                    conversation,
                                    attachments: vec![],
                                    allow_web_fallback: prefs.desktop.search.service
                                        != openless_assist_contract::SearchService::Off,
                                }),
                                manual(),
                            )
                        }
                        QuickNote => (Purpose::Note, DictationCommand::StartNote),
                        SelectionVoice => (Purpose::Assist(VoiceTask::Selection), manual()),
                        LessComputerVoice => {
                            let server = prefs.capture.computer_server.clone();
                            let tool = prefs.capture.computer_tool.clone();
                            if server.trim().is_empty() || tool.trim().is_empty() {
                                self.core.events.emit(EventPayload::OpenComputer(action));
                                return Ok(());
                            }
                            (
                                Purpose::Assist(VoiceTask::Computer { server, tool }),
                                manual(),
                            )
                        }
                        _ => {
                            let mut target = automatic();
                            if action == Translation {
                                target.translate_to =
                                    Some(prefs.translation_language.clone().ok_or(InvalidInput)?)
                            }
                            (
                                Purpose::Deliver,
                                DictationCommand::Start {
                                    activation: Activation::Shortcut(gesture),
                                    target,
                                },
                            )
                        }
                    };
                    self.start(&Job::new(self.core.id()), purpose, command)
                        .await?;
                    if let Some(session) = &mut self.active.session {
                        session.owner = Some(action);
                        if action == Dictation
                            && self.active.engine.toggle_session()
                            && self
                                .active
                                .settings
                                .as_ref()
                                .is_some_and(|p| p.capture.enter_to_finish)
                        {
                            self.core.ports.dictation.hotkeys.consume_enter(true);
                        }
                    }
                    return Ok(());
                }
                _ if !pressed => return Ok(()),
                OpenApp => Command::Lifecycle(LifecycleCommand::Dispatch(CliIntent::ShowMain)),
                SelectionPolish => Command::Assist(AssistCommand::Preview(SelectionTask::Polish)),
                LessComputerPanel | LessComputerQuick => {
                    self.core.events.emit(EventPayload::OpenComputer(action));
                    return Ok(());
                }
                SwitchStyle | StylePack(_) | SkipAutoStyle => {
                    let k = self.core.library_state().await?;
                    let style = match action {
                        StylePack(id) if k.styles.iter().any(|p| p.id == id) => {
                            StyleTarget::Selected(id)
                        }
                        StylePack(_) => return Ok(()),
                        SkipAutoStyle => StyleTarget::SkipAutomatic,
                        _ => {
                            let next = self
                                .core
                                .library()
                                .cycle(k.revision)
                                .await
                                .map_err(crate::knowledge::error)?;
                            self.core.changed(Feature::Knowledge);
                            StyleTarget::Selected(next.active_style.ok_or(InvalidInput)?)
                        }
                    };
                    if let Some(s) = &self.active.session {
                        let mut target = s.target.clone();
                        target.style = style;
                        return self.retarget(s.id, target);
                    }
                    if let StylePack(id) = action {
                        Command::Knowledge(KnowledgeCommand::Update(KnowledgeCommit {
                            expected_revision: k.revision,
                            changes: vec![KnowledgeChange::SelectStyle(Some(id))],
                        }))
                    } else {
                        return Ok(());
                    }
                }
            };
            self.core.internal(command);
            return Ok(());
        }
        Ok(())
    }
}

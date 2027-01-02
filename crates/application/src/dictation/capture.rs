use super::*;
impl Speech {
    pub(super) fn configure(&mut self) -> ResultOf {
        let mut preferences = self.core.preferences.borrow().clone();
        // Migrated Command bindings mean Control on non-Apple keyboards.
        if self.core.options.platform != crate::Platform::MacOs
            && let Some(prefs) = &mut preferences
        {
            for (_, binding) in &mut prefs.capture.shortcuts {
                for key in &mut binding.chord {
                    if let Key::Named(name) = key
                        && (name.eq_ignore_ascii_case("cmd")
                            || name.eq_ignore_ascii_case("command"))
                    {
                        *name = "Ctrl".into();
                    }
                }
            }
        }
        if let Some(settings) = &mut preferences {
            let c = &mut settings.capture;
            if !(-50..=50).contains(&c.dsp.gain_db) {
                c.dsp.gain_db = 0;
            }
            if c.insertion.auto_enter_delay_ms > openless_lifecycle_contract::AUTO_ENTER_MAX_MS {
                c.insertion.auto_enter = false;
                c.insertion.auto_enter_delay_ms = 0;
            }
            if settings
                .translation_language
                .as_ref()
                .is_some_and(|tag| !openless_domain_dictation::valid_language(tag))
            {
                c.quick_translate_taps = None;
            }
        }
        if self.active.settings == preferences {
            return Ok(());
        }
        if self.active.session.is_some() && preferences.is_some() {
            return Ok(());
        }
        self.disarm();
        if let Some(settings) = preferences.as_ref() {
            if self.active.settings.as_ref().is_none_or(|old| {
                old.capture.link_shortcut != settings.capture.link_shortcut
                    || old.voice_activation != settings.voice_activation
                    || old.capture.wake_phrase.is_some() != settings.capture.wake_phrase.is_some()
            }) {
                self.paused = settings.voice_activation
                    && settings.capture.wake_phrase.is_some()
                    && settings.capture.link_shortcut;
            }
            validate(settings)?;
            if self.active.settings.as_ref().is_none_or(|old| {
                old.capture.microphone != settings.capture.microphone
                    || old.voice_activation != settings.voice_activation
            }) {
                self.suspended = false;
            }
            if self.keys.is_none()
                || self.active.settings.as_ref().is_none_or(|old| {
                    old.capture.enter_to_finish != settings.capture.enter_to_finish
                        || old.capture.shortcuts != settings.capture.shortcuts
                        || old.capture.quick_translate_taps != settings.capture.quick_translate_taps
                        || old.translation_language != settings.translation_language
                })
            {
                self.listen(settings)?;
            }
            self.active
                .engine
                .configure(super::settings(settings))
                .map_err(error)?;
            self.active
                .engine
                .command(DictationCommand::SetVoiceActivation(
                    settings.voice_activation,
                ))
                .map_err(error)?;
        } else {
            if self.active.engine.committed() && self.active.session.is_some() {
                return Ok(());
            }
            self.keys = None;
            self.active
                .engine
                .command(DictationCommand::SetVoiceActivation(false))
                .map_err(error)?;
            if let Some(session) = &self.active.session {
                self.active
                    .engine
                    .command(DictationCommand::Cancel(session.id))
                    .map_err(error)?;
            }
        }
        self.active.settings = preferences;
        Ok(())
    }
    pub(super) fn input(&mut self) -> ResultOf {
        let id = self.active.engine.input_session().filter(|_| {
            !self.suspended
                && !self
                    .active
                    .session
                    .as_ref()
                    .is_some_and(|s| matches!(s.purpose, Purpose::Remote(_)))
        });
        if self.source == id {
            return Ok(());
        }
        self.source = None;
        self.mic = None;
        self.reference = None;
        if let Some(id) = id {
            let settings = self
                .active
                .settings
                .as_ref()
                .ok_or(Audio(AudioError::PermissionDenied))?;
            let p = &self.core.ports.dictation;
            // Never capture on a system fallback when the selected device is unavailable.
            p.microphone
                .select(settings.capture.microphone.as_deref())
                .map_err(Audio)?;
            self.mic = Some(p.microphone.capture(id));
            if settings.capture.echo_cancellation {
                self.reference = Some(p.reference.reference(id))
            }
            self.source = Some(id);
        }
        Ok(())
    }
    pub(super) async fn start(
        &mut self,
        job: &Job,
        purpose: Purpose,
        cmd: DictationCommand,
    ) -> ResultOf {
        if self.active.session.is_some() {
            if !matches!(purpose, Purpose::Deliver) {
                return Err(InvalidInput);
            }
            self.park()?;
        }
        self.configure()?;
        self.active
            .settings
            .as_ref()
            .ok_or(Audio(AudioError::PermissionDenied))?;
        self.active.engine.command(cmd).map_err(error)?;
        self.begin(job, purpose).await
    }
    pub(super) async fn begin(&mut self, job: &Job, purpose: Purpose) -> ResultOf {
        let (id, target) = match self.active.engine.state().clone() {
            DictationState::Listening {
                session, target, ..
            }
            | DictationState::Processing { session, target } => (session, target),
            _ => return Err(InvalidInput),
        };
        let tail = self.transfer(&purpose, id);
        let settings = self
            .active
            .settings
            .as_ref()
            .ok_or(Audio(AudioError::PermissionDenied))?;
        let source = match &purpose {
            Purpose::Assist(VoiceTask::Computer { .. }) => RecordSource::VoiceEdit,
            Purpose::Assist(VoiceTask::Selection) => RecordSource::SelectionVoiceEdit,
            Purpose::Assist(VoiceTask::Ask { .. }) => RecordSource::Qa,
            Purpose::Note => RecordSource::QuickNote,
            Purpose::Remote(_) | Purpose::Deliver => RecordSource::Dictation,
        };
        self.core.edit_observation.send_replace(());
        if !matches!(purpose, Purpose::Remote(_)) {
            self.suspended = false
        }
        // Remote speech may target the caret but may not include local ambient text.
        let cursor = matches!(purpose, Purpose::Deliver)
            .then(|| self.core.cursor_consent())
            .flatten();
        let insert = match purpose {
            Purpose::Remote(source) => self
                .core
                .ports
                .assistance
                .remote
                .insert_on_host(source)
                .map_err(OperationError::Remote)?,
            _ => purpose.delivery(),
        };
        let binding = if insert {
            crate::document::Grant::acquire(&self.core).await.ok()
        } else {
            None
        };
        if binding.is_some() {
            self.active
                .engine
                .bind(id, &self.core.destination())
                .await
                .map_err(error)?
        }
        let binding = match (binding, self.active.engine.bound_target()) {
            (Some(grant), Some(target)) => grant.bind(&self.core, target).await.ok(),
            (grant, None) => grant,
            _ => None,
        };
        let mut entry = job.wait(self.core.entry(source)).await??;
        if purpose.delivery() {
            entry.row.application = self.active.engine.scene().map(|s| s.application.clone());
        }
        let library = job.wait(self.core.library_state()).await??;
        if let StyleTarget::Selected(style) = target.style
            && !library.styles.iter().any(|p| p.id == style)
        {
            return Err(InvalidInput);
        }
        let configuration = Arc::new(job.wait(self.core.configuration()).await??);
        if !matches!(purpose, Purpose::Assist(VoiceTask::Ask { .. })) {
            job.commit()?;
        }
        if let Purpose::Assist(task) = &purpose {
            self.core
                .assist
                .send(job, assist::Input::Listen(id, task.clone()))
                .await?;
        }
        let voice = self.active.engine.activated_by_voice();
        let deadline = if voice {
            settings.capture.voice_timeout_seconds.map(|n| {
                MonotonicTick(
                    self.core
                        .ports
                        .lifecycle
                        .clock
                        .monotonic()
                        .0
                        .saturating_add(u64::from(n) * 1_000_000_000),
                )
            })
        } else {
            None
        };
        let commands = if voice {
            Some(
                openless_domain_dictation::VoiceCommands::new(
                    None,
                    settings.capture.finish_phrase.as_deref(),
                )
                .map_err(error)?,
            )
        } else {
            None
        };
        let omni = purpose.delivery()
            && configuration.pipeline == openless_providers_contract::Pipeline::Multimodal;
        self.active.session = Some(Session {
            id,
            purpose,
            owner: None,
            materials: None,
            received_copy: false,
            shared_copy: false,
            overlapping: !self.earlier.is_empty(),
            blocked_by: self
                .earlier
                .iter()
                .find_map(|p| p.session.as_ref()?.blocked_by),
            ambient: binding
                .as_ref()
                .zip(cursor)
                .map(|(grant, token)| grant.with_cursor(token)),
            binding,
            target,
            entry,
            library,
            live_route: !omni
                && live::supported(&configuration, settings.capture.stable_transcription),
            configuration,
            language: settings.capture.language.clone(),
            rendered: 0,
            voice: commands,
            deadline,
        });
        let cue = settings.capture.audio_cue;
        let effect = HostEffect::BeginCapture {
            session: id,
            mute: settings.capture.mute_during_recording,
            cue,
            display: settings.desktop.display_target,
            insertion: settings.capture.insertion.clone(),
        };
        self.core
            .ports
            .dictation
            .effects
            .apply(effect)
            .await
            .map_err(Audio)?;
        self.host_capture = Some((id, cue));
        if self.core.jobs.closed_ask(id) {
            return Err(OperationError::Cancelled);
        }
        self.input()?;
        for frame in tail {
            if self.active.engine.input_session() != Some(id) {
                break;
            }
            self.audio(id, frame).await?;
        }
        self.start_references();
        self.indicators = true;
        self.core.ports.dictation.hotkeys.recording(true);
        self.publish();
        let _ = self
            .core
            .ports
            .lifecycle
            .tray
            .set_state(TrayState::Recording)
            .await;
        if self.core.jobs.closed_ask(id) {
            return Err(OperationError::Cancelled);
        }
        if self
            .active
            .settings
            .as_ref()
            .is_some_and(|p| p.desktop.show_capsule)
        {
            let _ = self.core.window(Window::Capsule, WindowAction::Show).await;
        }
        Ok(())
    }
    pub(super) async fn audio(&mut self, id: SessionId, frame: AudioFrame) -> ResultOf {
        let archive = self
            .active
            .settings
            .as_ref()
            .map(|p| &p.desktop)
            .filter(|p| p.debug_audio && self.active.session.is_some());
        let host = &*self.core.ports.dictation.effects;
        if archive.is_some_and(|d| d.archive_raw) {
            host.archive(id, false, frame.clone()).map_err(Audio)?
        }
        self.active
            .engine
            .audio_with(
                id,
                frame,
                Some(host),
                archive.is_some_and(|d| d.archive_processed),
            )
            .map_err(error)?;
        if let DictationState::Listening {
            level_per_mille, ..
        } = *self.active.engine.state()
        {
            let state = self.active.engine.state().clone();
            self.core.events.publish(
                EventPayload::AudioLevel {
                    session: id,
                    per_mille: level_per_mille,
                },
                |s| s.dictation = state,
            );
        }
        Ok(())
    }
    pub(super) fn publish(&self) {
        let visible = if self.active.session.is_some() {
            &self.active
        } else {
            self.earlier.back().unwrap_or(&self.active)
        };
        let mut activity = DictationActivity::default();
        if let Some(session) = &visible.session {
            activity.session = Some(session.id);
            activity.translating = session.target.translate_to.is_some();
            if let Some(m) = &session.materials {
                activity.references = m.items.kinds();
                activity.notice = m.items.notice();
            }
        }
        activity.pending = self
            .earlier
            .iter()
            .filter_map(|p| p.session.as_ref().map(|s| s.id))
            .filter(|id| Some(*id) != activity.session)
            .collect();
        self.core.events.change(Feature::Dictation, |s| {
            s.dictation = visible.engine.state().clone();
            s.activity = activity;
        });
    }
    pub(super) fn retarget(&mut self, id: SessionId, target: DictationTarget) -> ResultOf {
        let s = self
            .active
            .session
            .as_ref()
            .filter(|s| s.id == id && s.purpose.delivery())
            .ok_or(InvalidInput)?;
        if let StyleTarget::Selected(style) = target.style
            && !s.library.styles.iter().any(|v| v.id == style)
        {
            return Err(InvalidInput);
        }
        self.active
            .engine
            .command(DictationCommand::Retarget {
                session: id,
                target,
            })
            .map_err(error)?;
        self.changed_target();
        Ok(())
    }
    pub(super) fn changed_target(&mut self) {
        if let Some(s) = self.active.session.as_mut()
            && let DictationState::Listening { target, .. } = self.active.engine.state()
            && s.target != *target
        {
            if self
                .active
                .inference
                .as_ref()
                .is_some_and(|v| !v.recognition)
            {
                self.active.inference = None
            }
            s.target = target.clone();
            s.rendered = 0;
            if s.omni() {
                s.entry.row.original_text.clear();
            }
            s.entry.row.polish_channel = None;
            self.publish();
        }
    }
    pub(super) async fn end_capture(&mut self) {
        self.copies = None;
        self.core.ports.dictation.hotkeys.consume_enter(false);
        if let Some((session, cue)) = self.host_capture.take()
            && let Err(e) = self
                .core
                .ports
                .dictation
                .effects
                .apply(HostEffect::EndCapture { session, cue })
                .await
        {
            self.core.events.emit(EventPayload::OperationFailed {
                operation: self.core.id(),
                error: Audio(e),
            })
        }
    }
    pub(super) async fn reset(&mut self) {
        self.end_capture().await;
        self.active.live = None;
        self.active.inference = None;
        let session = self.active.session.take();
        if let DictationState::Listening { session, .. }
        | DictationState::Processing { session, .. } = *self.active.engine.state()
        {
            let _ = self
                .active
                .engine
                .command(DictationCommand::Cancel(session));
        }
        if let Some(Purpose::Remote(source)) = session.as_ref().map(|s| &s.purpose) {
            let _ = self
                .core
                .ports
                .assistance
                .remote
                .send(openless_remote_contract::RemoteReply::Failed(*source))
                .await;
        }
        if let Some(s) = session
            && matches!(s.purpose, Purpose::Assist(_))
        {
            let listening = self.core.events.read(|v| {
                matches!(v.assist, openless_assist_contract::AssistState::Listening { session, .. } if session == s.id)
            });
            if listening {
                let _ = self
                    .core
                    .assist
                    .send(&Job::new(self.core.id()), assist::Input::Abort(s.id))
                    .await;
            }
        }
        if self.earlier.is_empty() {
            self.clear_indicators().await;
        } else {
            let _ = self
                .core
                .ports
                .lifecycle
                .tray
                .set_state(TrayState::Processing)
                .await;
        }
        self.publish();
        if !*self.core.shutdown.borrow() && self.configure().is_ok() {
            let _ = self.input();
        }
    }
    pub(super) async fn clear_indicators(&mut self) {
        if std::mem::take(&mut self.indicators) {
            self.core.ports.dictation.hotkeys.recording(false);
            let _ = self
                .core
                .ports
                .lifecycle
                .tray
                .set_state(TrayState::Idle)
                .await;
            let _ = self.core.window(Window::Capsule, WindowAction::Hide).await;
        }
    }
}

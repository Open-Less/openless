//! In-session style and translation selection.

use super::*;

impl OpenLessBackend {
    /// Accept the only mutable dictation intent into the current session. The
    /// engine only uses it during final polish, so synchronize at the common
    /// stop boundary instead of racing engine registration during Starting.
    pub async fn update_dictation_translation_requested(
        &self,
        requested: bool,
    ) -> Result<(), BackendError> {
        self.change_dictation_translation(None, Some(requested))
    }

    /// Toggle only the capture that owned the completed native Shift gesture.
    /// Startup retains raw intent until context capture resolves the effective mode.
    pub fn toggle_dictation_translation_for_session(
        &self,
        session_id: SessionId,
    ) -> Result<(), BackendError> {
        self.change_dictation_translation(Some(session_id), None)
    }

    fn change_dictation_translation(
        &self,
        expected_session_id: Option<SessionId>,
        requested: Option<bool>,
    ) -> Result<(), BackendError> {
        let preferences = self.get_preferences();
        {
            let mut state = self.state.write().expect("backend state lock poisoned");
            ensure_running(&state)?;
            if !matches!(
                state.dictation.phase,
                DictationPhase::Starting | DictationPhase::Recording
            ) {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "dictation translation can only change before finalization",
                ));
            }
            let session_id = state.dictation.session_id.ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "no active dictation session",
                )
            })?;
            if expected_session_id.is_some_and(|expected| expected != session_id) {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "translation gesture belongs to a recording that has ended",
                ));
            }
            let requested = requested.unwrap_or_else(|| {
                !state
                    .dictation_translation_requested
                    .unwrap_or(state.dictation.translation_active)
            });
            state.dictation_translation_requested = Some(requested);
            let effective = if let Some(context) = state.dictation_context.as_ref() {
                let updated = Arc::new(context.with_translation_requested(requested));
                let effective = updated.polish.translation_active;
                state.dictation_context = Some(updated);
                effective
            } else {
                // Startup has not frozen its context yet. Retain the raw intent
                // above; capture completion resolves it against the frozen
                // target/working languages, rather than losing this key edge.
                crate::shared_types::translation_effective(
                    requested,
                    &preferences.translation_target_language,
                    &preferences.working_languages,
                )
            };
            if state.dictation.translation_active != effective {
                state.dictation.translation_active = effective;
                self.events.publish(
                    Some(session_id),
                    BackendEventKind::DictationStateChanged(state.dictation.clone()),
                );
            }
        }
        Ok(())
    }

    pub fn dictation_translation_target(&self) -> Option<DictationTranslationTarget> {
        let state = self.state.read().expect("backend state lock poisoned");
        let context = state.dictation_context.as_ref()?;
        Some(DictationTranslationTarget {
            session_id: state.dictation.session_id?,
            target_language: context.polish.translation_target_language.clone(),
            working_languages: context.polish.working_languages.clone(),
            mutable: state.running
                && state.dictation.phase == DictationPhase::Recording
                && context.polish.translation_active,
        })
    }

    /// Returns start-time styles, including installed packs. No picker choice
    /// mutates global preferences or the original insertion target.
    pub fn dictation_style_target(&self) -> Option<DictationStyleTarget> {
        let state = self.state.read().expect("backend state lock poisoned");
        Self::style_target(&state)
    }

    /// Rust host-only receipt/view; the public style DTO and IPC stay unchanged.
    /// Target, epoch and picker eligibility come from the same state lock.
    pub fn dictation_style_target_with_epoch(&self) -> Option<(DictationStyleTarget, u64, bool)> {
        let state = self.state.read().expect("backend state lock poisoned");
        Some((
            Self::style_target(&state)?,
            state.dictation_style_epoch,
            state.dictation_style_picker_enabled,
        ))
    }

    pub fn dictation_picker_state(&self) -> Option<DictationPickerState> {
        let state = self.state.read().expect("backend state lock poisoned");
        Self::picker_state(&state)
    }

    /// Input hooks must see the output target and picker epoch from the same capture.
    pub fn hotkey_picker_state(&self) -> Option<DictationPickerState> {
        let state = self.state.read().expect("backend state lock poisoned");
        if matches!(
            state.output_target(),
            Some(
                DictationOutputTarget::AskComposer
                    | DictationOutputTarget::Qa
                    | DictationOutputTarget::VoiceEdit
            )
        ) {
            return None;
        }
        Self::picker_state(&state).filter(|target| target.enabled)
    }

    fn picker_state(state: &MutableState) -> Option<DictationPickerState> {
        if !state.running
            || !matches!(
                state.dictation.phase,
                DictationPhase::Starting | DictationPhase::Recording
            )
        {
            return None;
        }
        Some(DictationPickerState {
            session_id: state.dictation.session_id?,
            epoch: state.dictation_style_epoch,
            mutable: state.dictation_context.is_some(),
            skip_auto: state.dictation.skip_auto_style,
            enabled: state.dictation_style_picker_enabled,
        })
    }

    /// Also available when the session has ended, to fence an absent host view.
    pub fn dictation_style_epoch(&self) -> u64 {
        self.state
            .read()
            .expect("backend state lock poisoned")
            .dictation_style_epoch
    }

    fn style_target(state: &MutableState) -> Option<DictationStyleTarget> {
        let context = state.dictation_context.as_ref();
        let selection = state
            .dictation_style_selection
            .clone()
            .or_else(|| context.map(|c| c.style_choices.selection.clone()))
            .unwrap_or_default();
        Some(DictationStyleTarget {
            session_id: state.dictation.session_id?,
            skip_auto_style: selection != DictationStyleSelection::Automatic,
            selection,
            style_pack_id: context.map(|c| c.polish.style_pack_id.clone()),
            style_pack_name: context.map(|c| c.polish.style_pack_name.clone()),
            polish_style_pack_id: context.map(|c| c.style_choices.polish.id.clone()),
            available_styles: context
                .map(|c| c.style_choices.available.clone())
                .unwrap_or_default(),
            mutable: state.running
                && context.is_some()
                && matches!(
                    state.dictation.phase,
                    DictationPhase::Starting | DictationPhase::Recording
                ),
        })
    }

    pub fn update_dictation_style(
        &self,
        session_id: SessionId,
        selection: DictationStyleSelection,
    ) -> Result<DictationStyleTarget, BackendError> {
        self.change_dictation_style(session_id, Some(selection), None)
            .map(|(target, _)| target)
    }

    pub fn toggle_dictation_style_for_session(
        &self,
        session_id: SessionId,
    ) -> Result<DictationStyleTarget, BackendError> {
        self.toggle_dictation_style_with_epoch(session_id)
            .map(|(target, _)| target)
    }

    /// A true hotkey must use this receipt, never mutate then read a newer epoch.
    pub fn toggle_dictation_style_with_epoch(
        &self,
        session_id: SessionId,
    ) -> Result<(DictationStyleTarget, u64), BackendError> {
        self.change_dictation_style(session_id, None, None)
    }

    /// The picker may stay visible while a hotkey or a preferences update
    /// supersedes its recording policy. Check the epoch inside the mutation.
    pub fn select_picker_style(
        &self,
        session_id: SessionId,
        epoch: u64,
        style_pack_id: String,
    ) -> Result<DictationStyleTarget, BackendError> {
        self.change_dictation_style(
            session_id,
            Some(DictationStyleSelection::StylePack { style_pack_id }),
            Some(epoch),
        )
        .map(|(target, _)| target)
    }

    fn change_dictation_style(
        &self,
        session_id: SessionId,
        selection: Option<DictationStyleSelection>,
        picker_epoch: Option<u64>,
    ) -> Result<(DictationStyleTarget, u64), BackendError> {
        let mut state = self.state.write().expect("backend state lock poisoned");
        ensure_running(&state)?;
        if state.dictation.session_id != Some(session_id)
            || !matches!(
                state.dictation.phase,
                DictationPhase::Starting | DictationPhase::Recording
            )
        {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "style picker belongs to a recording that has ended",
            ));
        }
        if picker_epoch.is_some_and(|epoch| {
            !state.dictation_style_picker_enabled
                || !state.dictation.skip_auto_style
                || state.dictation_style_epoch != epoch
        }) {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "style menu is stale",
            ));
        }
        let previous = state
            .dictation_style_selection
            .clone()
            .or_else(|| {
                state
                    .dictation_context
                    .as_ref()
                    .map(|c| c.style_choices.selection.clone())
            })
            .unwrap_or_default();
        let selection = selection.unwrap_or_else(|| {
            if previous == DictationStyleSelection::Automatic {
                DictationStyleSelection::SkipAuto
            } else {
                DictationStyleSelection::Automatic
            }
        });
        if let Some(context) = state.dictation_context.as_ref() {
            let updated = Arc::new(context.with_style_selection(selection.clone())?);
            state.dictation.style_pack_id = Some(updated.polish.style_pack_id.clone());
            state.dictation.style_pack_name = Some(updated.polish.style_pack_name.clone());
            state.dictation_context = Some(updated);
        } else if matches!(&selection, DictationStyleSelection::StylePack { .. }) {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "recording style list is not ready",
            ));
        }
        if previous != selection {
            state.advance_dictation_style_epoch();
        }
        state.dictation.skip_auto_style = selection != DictationStyleSelection::Automatic;
        state.dictation_style_selection = Some(selection);
        state.dictation_style_needs_update = true;
        let result = Self::style_target(&state).expect("checked active session");
        self.events.publish(
            Some(session_id),
            BackendEventKind::DictationStateChanged(state.dictation.clone()),
        );
        Ok((result, state.dictation_style_epoch))
    }

    /// Explicitly retarget this recording and remember the choice. Ordinary settings
    /// edits still leave an in-flight recording's frozen context untouched.
    pub fn select_dictation_translation_target(
        &self,
        session_id: SessionId,
        target_language: String,
    ) -> Result<DictationTranslationTarget, BackendError> {
        let target =
            crate::language_catalog::native_language_name(&target_language).ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "unsupported translation language",
                )
            })?;
        let _write_guard = self
            .settings_write_gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut state = self.state.write().expect("backend state lock poisoned");
        ensure_running(&state)?;
        if state.dictation.session_id != Some(session_id)
            || state.dictation.phase != DictationPhase::Recording
        {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "translation picker belongs to a recording that has ended",
            ));
        }
        let context = state.dictation_context.as_ref().ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                "recording context is not ready",
            )
        })?;
        if !context.polish.translation_active
            || !crate::shared_types::translation_effective(
                true,
                &target,
                &context.polish.working_languages,
            )
        {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "translation is inactive or the target matches the only working language",
            ));
        }
        let mut updated = (**context).clone();
        updated.polish.translation_target_language = target.clone();
        let result = DictationTranslationTarget {
            session_id,
            target_language: target.clone(),
            working_languages: updated.polish.working_languages.clone(),
            mutable: true,
        };
        // Keep finalization outside this critical section. A failed save changes neither
        // the active target nor the remembered choice, and no other preference is overwritten.
        self.preferences.update(|preferences| {
            if !preferences.translation_target_languages.is_empty()
                && !preferences.translation_target_languages.contains(&target)
            {
                preferences
                    .translation_target_languages
                    .push(target.clone());
            }
            preferences.translation_target_language = target;
        })?;
        state.dictation_context = Some(Arc::new(updated));
        // The common stop boundary must also send the changed context to a streaming engine.
        state.dictation_translation_requested = Some(true);
        drop(state);
        self.publish_preferences_changed();
        Ok(result)
    }
}

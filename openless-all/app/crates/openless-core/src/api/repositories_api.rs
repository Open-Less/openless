use super::*;

pub(super) struct HistoryProviderAttribution {
    pub(super) asr_provider: Option<String>,
    pub(super) asr_model: Option<String>,
    pub(super) llm_provider: Option<String>,
    pub(super) llm_model: Option<String>,
    pub(super) asr_ms: Option<u64>,
    pub(super) polish_ms: Option<u64>,
}

pub(super) struct CoreEditObservationSink {
    pub(super) session_id: SessionId,
    pub(super) settings: crate::shared_types::VocabularyLearningSettings,
    pub(super) expected_generation: u64,
    pub(super) generation: Arc<AtomicU64>,
    pub(super) typed_text: String,
    pub(super) pending: Arc<Mutex<Vec<PendingCorrection>>>,
    pub(super) events: Arc<EventBus>,
    pub(super) dictionary: Arc<DictionaryStore>,
}

pub(super) struct CombinedEditObservationSink {
    pub(super) vocabulary: Option<CoreEditObservationSink>,
    pub(super) expression_profile: Option<Arc<crate::expression_observation::ExpressionProfileStore>>,
    pub(super) expression_generation: Option<u64>,
    pub(super) typed_text: String,
    pub(super) session_id: SessionId,
    pub(super) clock: Arc<dyn Clock>,
    pub(super) generation: Arc<AtomicU64>,
    pub(super) expected_generation: u64,
    pub(super) settings_gate: Arc<Mutex<()>>,
    pub(super) duration: std::time::Duration,
}

impl EditObservationSink for CombinedEditObservationSink {
    fn publish_vocabulary_only(&self, edit: crate::host_document::EditPair) -> bool {
        self.vocabulary.as_ref().is_some_and(|sink| sink.publish(edit))
    }

    fn observation_id(&self) -> Option<u64> {
        Some(self.expected_generation)
    }

    fn session_id(&self) -> Option<SessionId> {
        Some(self.session_id)
    }

    fn observation_duration(&self) -> std::time::Duration {
        self.duration
    }

    fn publish(&self, edit: crate::host_document::EditPair) -> bool {
        use chrono::Datelike;
        if self.generation.load(Ordering::Acquire) != self.expected_generation {
            return false;
        }
        let signal = self.expression_profile.as_ref().and_then(|_| {
            crate::expression_observation::signal_from_observed_edit(&self.typed_text, &edit).ok()
        });
        let mut recorded = false;
        if let (Some(profile), Some(profile_generation), Some(signal)) =
            (&self.expression_profile, self.expression_generation, signal)
        {
            if let Ok(_guard) = self.settings_gate.try_lock() {
                if self.generation.load(Ordering::Acquire) == self.expected_generation {
                    match profile.record_if_generation(
                        self.session_id.as_uuid(),
                        self.clock.today_local().num_days_from_ce(),
                        signal,
                        profile_generation,
                    ) {
                        Ok(saved) => recorded = saved,
                        Err(error) => log::warn!("failed to save expression evidence: {error}"),
                    }
                }
            }
        }
        self.vocabulary
            .as_ref()
            .is_some_and(|sink| sink.publish(edit))
            || recorded
    }
}

impl EditObservationSink for CoreEditObservationSink {
    fn observation_id(&self) -> Option<u64> {
        Some(self.expected_generation)
    }

    fn session_id(&self) -> Option<SessionId> {
        Some(self.session_id)
    }

    fn observation_duration(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.settings.observation_seconds as u64)
    }

    fn publish(&self, edit: crate::host_document::EditPair) -> bool {
        // Dropping the native watcher is asynchronous on macOS: a queued AX
        // callback may still arrive after the next session starts. The Core
        // generation is therefore the authoritative stale-report barrier.
        if self.generation.load(Ordering::Acquire) != self.expected_generation {
            return false;
        }
        if !crate::correction_observation::permits_live_vocabulary_suggestion(
            &self.typed_text,
            &edit,
        ) {
            return false;
        }
        let rules = crate::host_document::learned_rules_with_max_chars(
            &edit,
            self.settings.max_phrase_chars as usize,
        );
        let mut published = false;
        let Ok(known) = self.dictionary.list() else { return false; };
        for rule in rules {
            if known.iter().any(|entry| entry.phrase == rule.replacement) {
                continue;
            }
            // Validate the recovered word, not a lone changed character (or
            // an empty spelling insertion). Reject words absent from this insertion.
            if !self.typed_text.contains(&rule.pattern) {
                log::debug!("observed vocabulary candidate outside inserted text");
                continue;
            }
            match queue_pending_correction_state(
                &self.pending,
                &self.events,
                rule.pattern,
                rule.replacement,
                Some((&self.generation, self.expected_generation)),
                self.settings.suggestion_seconds,
            ) {
                Ok(_) => published = true,
                Err(error) => log::warn!("failed to queue observed correction: {error}"),
            }
        }
        if !published {
            log::debug!("observed edit produced no eligible vocabulary candidate");
        }
        published
    }
}

pub(super) fn queue_pending_correction_state(
    pending: &Arc<Mutex<Vec<PendingCorrection>>>,
    events: &Arc<EventBus>,
    pattern: String,
    replacement: String,
    generation: Option<(&AtomicU64, u64)>,
    suggestion_seconds: u32,
) -> Result<Option<PendingCorrection>, BackendError> {
    if [pattern.as_str(), replacement.as_str()].iter().any(|value| {
        value.trim().is_empty()
            || value.chars().count() > 64
            || value.chars().any(char::is_control)
            || crate::expression_observation::contains_sensitive_text(value)
    }) {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "correction requires bounded, non-sensitive words",
        ));
    }
    let (suggestion, snapshot) = {
        let mut pending = pending.lock().expect("pending correction lock poisoned");
        if generation.is_some_and(|(current, expected)| current.load(Ordering::Acquire) != expected)
        {
            return Ok(None);
        }
        let now = chrono::Utc::now().timestamp_millis();
        pending.retain(|item| item.expires_at_ms > now);
        if pending
            .iter()
            .any(|item| item.pattern == pattern && item.replacement == replacement)
        {
            return Ok(None);
        }
        if pending.len() >= MAX_PENDING_CORRECTIONS {
            pending.remove(0);
        }
        let suggestion = PendingCorrection {
            id: uuid::Uuid::new_v4().to_string(),
            observation_id: generation.map(|(_, expected)| expected),
            expires_at_ms: now + i64::from(suggestion_seconds.clamp(5, 60)) * 1000,
            pattern,
            replacement,
        };
        pending.push(suggestion.clone());
        (suggestion, pending.clone())
    };
    events.publish(
        None,
        BackendEventKind::VocabularySuggestionsChanged(snapshot),
    );
    Ok(Some(suggestion))
}

pub(super) fn settings_transaction_error(
    mut primary: BackendError,
    compensation_errors: Vec<BackendError>,
) -> BackendError {
    if compensation_errors.is_empty() {
        return primary;
    }
    primary.details = Some(serde_json::json!({
        "primaryError": primary.clone(),
        "compensationErrors": compensation_errors,
    }));
    primary
}

impl HistoryProviderAttribution {
    pub(super) fn from_context(
        context: &DictationContext,
        llm_used: bool,
        asr_ms: Option<u64>,
        polish_ms: Option<u64>,
        asr_call_label: Option<&crate::auxiliary::AsrCallLabel>,
        llm_call_label: Option<&crate::polish::LlmCallLabel>,
    ) -> Self {
        match context.pipeline_mode {
            crate::shared_types::PipelineMode::Traditional
            | crate::shared_types::PipelineMode::Deepseek => Self {
                asr_provider: Some(
                    asr_call_label
                        .map(|label| label.provider.clone())
                        .unwrap_or_else(|| context.asr.provider_id.clone()),
                ),
                asr_model: asr_call_label
                    .and_then(|label| label.model.clone())
                    .or_else(|| context.asr.model.clone()),
                llm_provider: llm_used.then(|| {
                    llm_call_label
                        .map(|label| label.provider.clone())
                        .unwrap_or_else(|| context.llm.provider_id.clone())
                }),
                llm_model: llm_used
                    .then(|| {
                        llm_call_label
                            .map(|label| label.model.clone())
                            .or_else(|| context.llm.model.clone())
                    })
                    .flatten(),
                asr_ms,
                polish_ms,
            },
            crate::shared_types::PipelineMode::Multimodal => Self {
                asr_provider: None,
                asr_model: None,
                llm_provider: Some(context.omni.provider_id.clone()),
                llm_model: context.omni.model.clone(),
                asr_ms: None,
                polish_ms,
            },
        }
    }
}

impl OpenLessBackend {
    pub fn get_preferences(&self) -> UserPreferences {
        self.preferences.get()
    }

    pub fn list_translation_targets(&self) -> (Vec<String>, String) {
        let preferences = self.preferences.get();
        let targets = crate::settings::effective_translation_targets(&preferences);
        let selected = crate::settings::canonical_translation_target(
            &preferences.translation_target_language,
        );
        (targets, selected)
    }

    pub fn set_translation_targets(
        &self,
        targets: Vec<String>,
    ) -> Result<crate::SettingsUpdateOutcome, BackendError> {
        let mut normalized = Vec::with_capacity(targets.len());
        let existing = self.list_translation_targets().0;
        for raw in targets {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "translation target language must not be blank",
                ));
            }
            let target = match crate::settings::validate_new_translation_target(trimmed) {
                Ok(canonical) => canonical,
                Err(_) if existing.iter().any(|item| item == trimmed) => trimmed.to_owned(),
                Err(error) => return Err(error),
            };
            if !normalized.contains(&target) {
                normalized.push(target);
            }
        }
        self.mutate_translation_targets(move |preferences| {
            preferences.translation_target_languages = normalized;
            if !preferences
                .translation_target_languages
                .contains(&preferences.translation_target_language)
            {
                preferences.translation_target_language = preferences
                    .translation_target_languages
                    .first()
                    .cloned()
                    .unwrap_or_default();
            }
            Ok(())
        })
    }

    pub fn add_translation_target(
        &self,
        target: String,
    ) -> Result<crate::SettingsUpdateOutcome, BackendError> {
        let canonical = crate::settings::validate_new_translation_target(&target)?;
        self.mutate_translation_targets(move |preferences| {
            let mut list = crate::settings::effective_translation_targets(preferences);
            if !list.contains(&canonical) {
                list.push(canonical.clone());
            }
            if preferences.translation_target_language.trim().is_empty() {
                preferences.translation_target_language = canonical;
            }
            preferences.translation_target_languages = list;
            Ok(())
        })
    }

    pub fn delete_translation_target(
        &self,
        target: String,
    ) -> Result<crate::SettingsUpdateOutcome, BackendError> {
        let canonical = crate::settings::canonical_translation_target(&target);
        self.mutate_translation_targets(move |preferences| {
            let mut list = crate::settings::effective_translation_targets(preferences);
            if !canonical.is_empty() {
                list.retain(|item| item != &canonical);
            }
            preferences.translation_target_languages = list;
            if !canonical.is_empty()
                && crate::settings::canonical_translation_target(
                    &preferences.translation_target_language,
                ) == canonical
            {
                preferences.translation_target_language = preferences
                    .translation_target_languages
                    .first()
                    .cloned()
                    .unwrap_or_default();
            }
            Ok(())
        })
    }

    pub fn reorder_translation_targets(
        &self,
        targets: Vec<String>,
    ) -> Result<crate::SettingsUpdateOutcome, BackendError> {
        self.mutate_translation_targets(move |preferences| {
            let current = crate::settings::effective_translation_targets(preferences);
            let ordered = crate::settings::ordered_translation_targets(targets);
            if ordered.len() != current.len()
                || ordered.iter().any(|item| !current.contains(item))
            {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "reordered translation targets must match configured languages",
                ));
            }
            preferences.translation_target_languages = ordered;
            Ok(())
        })
    }

    pub fn select_translation_target(
        &self,
        target: Option<String>,
    ) -> Result<crate::SettingsUpdateOutcome, BackendError> {
        self.mutate_translation_targets(move |preferences| {
            let mut list = crate::settings::effective_translation_targets(preferences);
            match target {
                Some(raw) if !raw.trim().is_empty() => {
                    let canonical = crate::settings::canonical_translation_target(&raw);
                    if !list.contains(&canonical) {
                        let validated = crate::settings::validate_new_translation_target(&raw)?;
                        list.push(validated.clone());
                        preferences.translation_target_language = validated;
                    } else {
                        preferences.translation_target_language = canonical;
                    }
                    preferences.translation_target_languages = list;
                }
                _ => {
                    preferences.translation_target_language.clear();
                    preferences.translation_target_languages = list;
                }
            }
            Ok(())
        })
    }

    fn mutate_translation_targets(
        &self,
        mutate: impl FnOnce(&mut UserPreferences) -> Result<(), BackendError>,
    ) -> Result<crate::SettingsUpdateOutcome, BackendError> {
        let _write_guard = self
            .settings_write_gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut next = self.preferences.get();
        mutate(&mut next)?;
        self.preferences.update(|current| {
            current.translation_target_languages = next.translation_target_languages.clone();
            current.translation_target_language = next.translation_target_language.clone();
        })?;
        self.publish_preferences_changed();
        Ok(crate::SettingsUpdateOutcome {
            preferences: self.preferences.get(),
            reconciled_hotkey_count: 0,
            effects: crate::SettingsEffectPlan::default(),
        })
    }

    /// Pair a settings document with the CAS revision under the same writer
    /// gate used by update_settings. Hosts must not stamp an old draft with a
    /// later revision obtained from an unrelated backend snapshot.
    pub fn settings_snapshot(&self) -> (UserPreferences, u64) {
        let _guard = self.settings_write_gate.lock().expect("settings writer gate poisoned");
        (self.preferences.get(), self.preferences_revision.load(Ordering::Acquire))
    }

    /// Consumes the "first launch of this major version" splash PV marker:
    /// returns false when the config's `splash_seen_version` matches the
    /// given current major (no replay); on mismatch it writes back the major
    /// and returns true, and the frontend plays the bundled splash animation
    /// (2.x upgrades and restarts within the same generation never replay).
    /// Returns true even when the disk write fails — better to replay once
    /// than silently swallow the first-launch experience; the marker retries
    /// on next launch. A successful write goes through
    /// publish_preferences_changed to bump the revision so in-flight settings
    /// pages with optimistic submits re-reconcile instead of wiping the
    /// marker with a stale document.
    pub fn take_splash_playback(&self, current_major: &str) -> bool {
        match self.preferences.update(|preferences| {
            if preferences.splash_seen_version == current_major {
                false
            } else {
                preferences.splash_seen_version = current_major.to_string();
                true
            }
        }) {
            Ok(should_play) => {
                if should_play {
                    self.publish_preferences_changed();
                }
                should_play
            }
            Err(error) => {
                log::warn!("[splash] failed to persist splash marker: {error}");
                true
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn set_preferences(
        &self,
        mut preferences: UserPreferences,
    ) -> Result<(), BackendError> {
        sync_style_pack_preferences(&mut preferences, &self.style_packs.list()?);
        self.preferences.set(preferences)?;
        self.hotkey
            .lock()
            .expect("hotkey interpreter lock poisoned")
            .reset();
        self.publish_preferences_changed();
        Ok(())
    }

    /// Persist a host-facing settings document after applying the shared
    /// shortcut compatibility and collision rules.
    #[cfg(test)]
    pub(crate) fn set_preferences_validated(
        &self,
        mut preferences: UserPreferences,
    ) -> Result<(), BackendError> {
        crate::sync_dictation_hotkey_legacy_fields(&mut preferences);
        crate::reject_hotkey_collisions_with_rules(
            &preferences,
            self.platform_profile().shortcut_rules.as_ref(),
        )
        .map_err(|message| BackendError::new(crate::BackendErrorCode::InvalidArgument, message))?;
        self.set_preferences(preferences)
    }

    #[cfg(test)]
    pub(crate) fn set_preferences_preserving_style(
        &self,
        preferences: UserPreferences,
    ) -> Result<(), BackendError> {
        self.preferences
            .set_preserving_current_style_preferences(preferences)?;
        self.hotkey
            .lock()
            .expect("hotkey interpreter lock poisoned")
            .reset();
        self.publish_preferences_changed();
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn set_preferences_preserving_style_validated(
        &self,
        mut preferences: UserPreferences,
    ) -> Result<(), BackendError> {
        crate::sync_dictation_hotkey_legacy_fields(&mut preferences);
        crate::reject_hotkey_collisions_with_rules(
            &preferences,
            self.platform_profile().shortcut_rules.as_ref(),
        )
        .map_err(|message| BackendError::new(crate::BackendErrorCode::InvalidArgument, message))?;
        self.set_preferences_preserving_style(preferences)
    }

    pub fn update_settings<R: crate::SettingsRuntime + ?Sized>(
        &self,
        mut preferences: UserPreferences,
        options: crate::SettingsUpdateOptions,
        runtime: &R,
    ) -> Result<crate::SettingsUpdateOutcome, BackendError> {
        self.ensure_runtime_ready()?;
        let _write_guard = self
            .settings_write_gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(expected) = options.expected_preferences_revision {
            let actual = self.preferences_revision.load(Ordering::Acquire);
            if actual != expected {
                return Err(BackendError {
                    code: BackendErrorCode::Busy,
                    message: "settings changed since the submitted document was read".into(),
                    retryable: true,
                    details: Some(serde_json::json!({
                        "expectedPreferencesRevision": expected,
                        "actualPreferencesRevision": actual,
                    })),
                });
            }
        }
        preferences.vocabulary_learning_settings =
            preferences.vocabulary_learning_settings.normalized();
        let mut previous = self.preferences.get();
        crate::preferences::validate_whole_document_host_extensions(
            &previous,
            &preferences,
            self.preferences.platform_profile(),
        )?;
        preferences.capsule_display_mode_v2 =
            if preferences.capsule_display_mode != previous.capsule_display_mode {
                Some(preferences.capsule_display_mode)
            } else {
                preferences
                    .capsule_display_mode_v2
                    .or(previous.capsule_display_mode_v2)
            };
        crate::sync_dictation_hotkey_legacy_fields(&mut previous);
        crate::sync_dictation_hotkey_legacy_fields(&mut preferences);
        // The splash marker may only advance via take_splash_playback: when a
        // whole-document submit (old frontend, or a request that hasn't read
        // the marker back) omits the field, serde's default would write the
        // empty string and replay the splash PV on next launch. Always keep
        // the on-disk current value here.
        preferences.splash_seen_version = previous.splash_seen_version.clone();
        if options.preserve_current_style {
            preferences.preserve_style_preferences_from(&previous);
        }
        sync_style_pack_preferences(&mut preferences, &self.style_packs.list()?);

        let rules = self.platform_profile().shortcut_rules.as_ref();
        let reconciled_hotkey_count = match crate::reject_hotkey_collisions_with_rules(&preferences, rules) {
            Ok(()) => 0,
            Err(message)
                if options.collision_policy == crate::SettingsCollisionPolicy::Reconcile =>
            {
                let adjusted = crate::reconcile_hotkey_collisions_with_rules(
                    &mut preferences,
                    &previous,
                    rules,
                );
                crate::reject_hotkey_collisions_with_rules(&preferences, rules).map_err(|leftover| {
                    BackendError::new(
                        BackendErrorCode::InvalidArgument,
                        format!(
                            "{message}; reconciled {adjusted} shortcuts but validation still failed: {leftover}"
                        ),
                    )
                })?;
                adjusted
            }
            Err(message) => {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    message,
                ));
            }
        };

        let voice_activation_config = crate::voice_activation::VoiceActivationConfig {
            enabled: preferences.voice_activation_enabled,
            wake_enabled: preferences.voice_activation_wake_enabled,
            finish_enabled: preferences.voice_activation_finish_enabled,
            wake_phrase: preferences.voice_activation_wake_phrase.clone(),
            finish_phrase: preferences.voice_activation_finish_phrase.clone(),
            timeout_enabled: preferences.voice_activation_timeout_enabled,
            timeout_seconds: preferences.voice_activation_timeout_seconds,
            microphone_device_name: (!preferences.microphone_device_name.trim().is_empty())
                .then(|| preferences.microphone_device_name.clone()),
            activation_generation: 0,
        };
        voice_activation_config.normalized().map_err(|error| {
            BackendError::new(
                BackendErrorCode::InvalidArgument,
                format!("invalid voice activation settings: {error}"),
            )
        })?;

        let effects = crate::SettingsEffectPlan::between_with_profile(
            &previous,
            &preferences,
            self.platform_profile(),
        );
        let mut receipt = match runtime.prepare(&effects) {
            Ok(receipt) => receipt,
            Err(failure) => {
                let compensation = runtime.restore(&effects, &failure.receipt).err();
                return Err(settings_transaction_error(
                    failure.error,
                    compensation.into_iter().collect(),
                ));
            }
        };

        if let Err(failure) = runtime.commit(&effects, &mut receipt) {
            for effect in failure.receipt.applied {
                if !receipt.applied.contains(&effect) {
                    receipt.applied.push(effect);
                }
            }
            let compensation_errors = runtime
                .restore(&effects, &receipt)
                .err()
                .into_iter()
                .collect();
            return Err(settings_transaction_error(
                failure.error,
                compensation_errors,
            ));
        }

        let preferences = self.preferences.set_and_get(preferences).map_err(|error| {
            let compensation = runtime.restore(&effects, &receipt).err();
            settings_transaction_error(error, compensation.into_iter().collect())
        })?;

        if effects.hotkeys.is_some() {
            self.hotkey
                .lock()
                .expect("hotkey interpreter lock poisoned")
                .reset();
        }

        if previous.expression_learning_enabled && !preferences.expression_learning_enabled {
            if let Ok(profile) = self.expression_profile.lock() {
                if let Some(profile) = profile.as_ref() {
                    if let Err(error) = profile.invalidate_observers() {
                        log::warn!("failed to invalidate expression observers: {error}");
                    }
                }
            }
            self.disarm_edit_observation();
        }
        if (previous.vocabulary_learning_enabled && !preferences.vocabulary_learning_enabled)
            || previous.vocabulary_learning_settings != preferences.vocabulary_learning_settings
        {
            self.disarm_edit_observation();
            self.dismiss_pending_corrections();
        }
        if previous.testing_features_enabled && !preferences.testing_features_enabled {
            // Capture the old owners while settings admission is still locked.
            // A later opt-in must not let cleanup cancel a replacement task.
            let cancellation = self
                .less_computer_active_session()
                .map(|session_id| self.less_computer_cancellation(session_id));
            self.deps.services.less_computer.dismiss();
            let cancel_test = self.deps.services.coding_agent.cancel_test();
            self.deps.task_spawner.spawn(Box::pin(async move {
                let _ = cancel_test.await;
                if let Some(cancellation) = cancellation {
                    let _ = cancellation.await;
                }
            }));
        }
        self.publish_preferences_changed();
        Ok(crate::SettingsUpdateOutcome {
            preferences,
            reconciled_hotkey_count,
            effects,
        })
    }

    pub(super) fn publish_preferences_changed(&self) {
        {
            // All preferences entry points converge here before publishing.
            // Observe picker off/on under the same fence as style mutations,
            // even when the Host misses both intermediate settings events.
            let mut state = self.state.write().expect("backend state lock poisoned");
            let enabled = self.preferences.get().skip_auto_style_picker_enabled;
            if enabled != state.dictation_style_picker_enabled {
                state.advance_dictation_style_epoch();
                state.dictation_style_picker_enabled = enabled;
            }
        }
        let revision = self.preferences_revision.fetch_add(1, Ordering::AcqRel) + 1;
        self.events.publish(
            None,
            BackendEventKind::PreferencesChanged(PreferencesChange { revision }),
        );
    }

    pub async fn refresh_app_style_catalog(&self) -> Result<AppStyleRouting, BackendError> {
        self.app_styles.catalog.refresh().await?;
        self.app_styles.snapshot()
    }

    pub fn app_style_routing(&self) -> Result<AppStyleRouting, BackendError> {
        self.app_styles.snapshot()
    }

    pub fn set_app_style_assignment(
        &self,
        assignment: AppStyleAssignment,
    ) -> Result<AppStyleRouting, BackendError> {
        if let Some(id) = assignment.style_pack_id() {
            if !self.style_packs.get(id)?.enabled {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "style pack is disabled",
                ));
            }
        }
        self.app_styles.set(assignment)?;
        self.app_styles.snapshot()
    }

    pub fn clear_input_app_history(&self) -> Result<AppStyleRouting, BackendError> {
        self.app_styles.clear_seen()?;
        self.app_styles.snapshot()
    }

    pub fn list_style_packs(&self, active_id: &str) -> Result<Vec<StylePack>, BackendError> {
        self.style_packs.list_with_active(active_id)
    }

    /// Return settings-page prompt diagnostics assembled by Core. The DTO is
    /// owned and safe for any host to render; hosts must not duplicate prompt
    /// composition or hotword filtering.
    pub fn preview_style_pack_runtime(
        &self,
        style_pack: &StylePack,
    ) -> crate::style_packs::StylePackRuntimeDiagnostics {
        let preferences = self.get_preferences();
        let hotwords = self.enabled_vocabulary_phrases();
        crate::style_packs::build_style_pack_runtime_diagnostics(style_pack, &preferences, hotwords)
    }

    /// Persist the microphone selected by a host-owned menu or device picker.
    ///
    /// This focused use-case keeps callers away from whole-document writes and
    /// shares the settings write gate with validated settings transactions.
    pub fn select_microphone_device(&self, device_name: String) -> Result<(), BackendError> {
        let _write_guard = self
            .settings_write_gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut preferences = self.preferences.get();
        preferences.microphone_device_name = device_name;
        self.preferences.set(preferences)?;
        self.publish_preferences_changed();
        Ok(())
    }

    /// Select the previous enabled style pack in the stable store order.
    ///
    /// Returns `None` when cycling is not meaningful (zero or one enabled pack).
    /// Window feedback and tray refresh remain host responsibilities.
    pub fn activate_previous_style_pack(&self) -> Result<Option<StylePack>, BackendError> {
        let _write_guard = self
            .settings_write_gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut preferences = self.preferences.get();
        let packs = self
            .style_packs
            .list_with_active(&preferences.active_style_pack_id)?;
        let enabled = packs
            .into_iter()
            .filter(|pack| pack.enabled)
            .collect::<Vec<_>>();
        if enabled.len() <= 1 {
            return Ok(None);
        }
        let current_index = enabled
            .iter()
            .position(|pack| pack.id == preferences.active_style_pack_id)
            .unwrap_or(0);
        let next_index = if current_index == 0 {
            enabled.len() - 1
        } else {
            current_index - 1
        };
        let mut selected = enabled[next_index].clone();
        preferences.active_style_pack_id = selected.id.clone();
        sync_style_pack_preferences(&mut preferences, &enabled);
        self.preferences.set(preferences)?;
        self.publish_preferences_changed();
        selected.active = true;
        Ok(Some(selected))
    }

    pub fn get_style_pack(&self, id: &str) -> Result<StylePack, BackendError> {
        self.style_packs.get(id)
    }

    pub fn get_active_style_pack(&self, active_id: &str) -> Result<StylePack, BackendError> {
        self.style_packs.get_or_default_active(active_id)
    }

    pub fn activate_style_pack(&self, id: &str) -> Result<StylePack, BackendError> {
        let mut pack = self.style_packs.get(id)?;
        if !pack.enabled {
            pack = self.style_packs.set_enabled(id, true)?;
        }
        let mut preferences = self.preferences.get();
        preferences.active_style_pack_id = id.to_string();
        sync_style_pack_preferences(&mut preferences, &self.style_packs.list()?);
        self.preferences.set(preferences)?;
        self.publish_preferences_changed();
        self.publish_style_packs_changed();
        pack.active = true;
        Ok(pack)
    }

    pub fn create_style_pack(&self, pack: StylePack) -> Result<StylePack, BackendError> {
        let pack = self.style_packs.create(pack)?;
        self.sync_preferences_after_style_pack_change()?;
        self.publish_style_packs_changed();
        Ok(pack)
    }

    pub fn update_style_pack(&self, pack: StylePack) -> Result<StylePack, BackendError> {
        let pack = self.style_packs.update(pack)?;
        self.sync_preferences_after_style_pack_change()?;
        self.publish_style_packs_changed();
        Ok(pack)
    }

    pub fn set_style_pack_icon(
        &self,
        id: &str,
        png: Option<&[u8]>,
    ) -> Result<StylePack, BackendError> {
        let pack = self.style_packs.update_icon(id, png)?;
        self.publish_style_packs_changed();
        Ok(pack)
    }

    pub fn read_style_pack_icon(&self, id: &str) -> Result<Option<String>, BackendError> {
        self.style_packs.icon_data_url(id)
    }

    pub fn set_style_pack_enabled(
        &self,
        id: &str,
        enabled: bool,
    ) -> Result<StylePack, BackendError> {
        let pack = self.style_packs.set_enabled(id, enabled)?;
        self.sync_preferences_after_style_pack_change()?;
        self.publish_style_packs_changed();
        Ok(pack)
    }


    pub fn reset_builtin_style_pack(&self, id: &str) -> Result<StylePack, BackendError> {
        let pack = self.style_packs.reset_builtin(id)?;
        self.sync_preferences_after_style_pack_change()?;
        self.publish_style_packs_changed();
        Ok(pack)
    }

    pub fn remove_style_pack(
        &self,
        id: &str,
    ) -> Result<crate::StylePackRemovalOutcome, BackendError> {
        let _write_guard = self
            .settings_write_gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let previous = self.preferences.get();
        self.style_packs.remove_imported(id)?;
        let mut preferences = previous.clone();
        preferences
            .style_pack_hotkeys
            .retain(|entry| entry.pack_id != id);
        if preferences.active_style_pack_id == id {
            preferences.active_style_pack_id = crate::style_packs::default_active_style_pack_id();
        }
        sync_style_pack_preferences(&mut preferences, &self.style_packs.list()?);
        let effects = crate::SettingsEffectPlan::between_with_profile(
            &previous,
            &preferences,
            self.platform_profile(),
        );
        self.preferences.set(preferences)?;
        self.publish_preferences_changed();
        self.sync_preferences_after_style_pack_change()?;
        self.publish_style_packs_changed();
        Ok(crate::StylePackRemovalOutcome { effects })
    }

    pub fn import_style_pack_bytes(&self, bytes: &[u8]) -> Result<StylePack, BackendError> {
        let pack = self.style_packs.import_from_zip_bytes(bytes)?;
        self.sync_preferences_after_style_pack_change()?;
        self.publish_style_packs_changed();
        Ok(pack)
    }

    pub fn import_style_pack_path(
        &self,
        path: &std::path::Path,
    ) -> Result<StylePack, BackendError> {
        let pack = self.style_packs.import_from_zip(path)?;
        self.sync_preferences_after_style_pack_change()?;
        self.publish_style_packs_changed();
        Ok(pack)
    }

    pub fn export_style_pack_bytes(&self, id: &str) -> Result<Vec<u8>, BackendError> {
        self.style_packs.export_zip_bytes(id)
    }

    pub fn export_style_pack_path(
        &self,
        id: &str,
        path: &std::path::Path,
    ) -> Result<(), BackendError> {
        self.style_packs.export_to_zip(id, path)
    }

    pub(super) fn sync_preferences_after_style_pack_change(&self) -> Result<(), BackendError> {
        let mut preferences = self.preferences.get();
        if sync_style_pack_preferences(&mut preferences, &self.style_packs.list()?) {
            self.preferences.set(preferences)?;
            self.publish_preferences_changed();
        }
        Ok(())
    }

    pub(super) fn publish_style_packs_changed(&self) {
        let revision = self.style_pack_revision.fetch_add(1, Ordering::AcqRel) + 1;
        self.events.publish(
            None,
            BackendEventKind::StylePacksChanged(StylePackChange { revision }),
        );
    }

    pub fn list_history(&self) -> Result<Vec<DictationSession>, BackendError> {
        self.history.list()
    }

    pub fn history_entry(&self, id: &str) -> Result<Option<DictationSession>, BackendError> {
        self.history.read_entry(id)
    }

    pub fn list_history_page(
        &self,
        before_id: Option<&str>,
        limit: usize,
    ) -> Result<crate::history::HistoryPage, BackendError> {
        self.history.list_page(before_id, limit)
    }

    pub fn enable_main_dictation_trace(&self) {
        self.main_dictation_trace.enable();
    }

    pub fn main_dictation_trace_enabled(&self) -> bool {
        self.main_dictation_trace.enabled()
    }

    pub fn trace_main_dictation_app_route(&self, event: &crate::BackendEvent, emitted: bool) {
        self.main_dictation_trace.app_route(event, emitted);
    }

    pub fn trace_main_dictation_webview(
        &self,
        session: SessionId,
        sequence: u64,
        surface: crate::main_dictation_trace::CaptionTraceSurface,
        stage: crate::main_dictation_trace::CaptionTraceStage,
    ) {
        self.main_dictation_trace
            .webview(session, sequence, surface, stage);
    }

    pub(super) fn trace_main_dictation_history(&self, session: SessionId, checkpoint: &'static str) {
        let Some(previous) = self.main_dictation_trace.previous(session) else {
            return;
        };
        let Ok(records) = self.list_history() else {
            self.main_dictation_trace.record(
                session,
                format_args!("stage=history checkpoint={checkpoint} status=unavailable"),
            );
            return;
        };
        let status = |id: SessionId| {
            let id = id.to_string();
            let Some(row) = records.iter().find(|row| row.id == id) else {
                return "absent";
            };
            match (
                !row.raw_transcript.trim().is_empty(),
                !row.final_text.trim().is_empty(),
            ) {
                (true, true) => "raw_and_final",
                (true, false) => "raw_only",
                (false, true) => "final_only",
                (false, false) => "empty",
            }
        };
        self.main_dictation_trace.record(
            session,
            format_args!(
                "stage=history checkpoint={checkpoint} current={} previous={}",
                status(session),
                previous.map_or("none", status),
            ),
        );
    }

    pub fn recent_history_within_minutes(
        &self,
        minutes: u32,
    ) -> Result<Vec<DictationSession>, BackendError> {
        self.history.recent_within_minutes(minutes)
    }

    pub fn list_activity(&self) -> Result<Vec<ActivityDay>, BackendError> {
        self.activity.snapshot()
    }

    pub fn list_activity_apps(&self, year: u32) -> Result<Vec<(String, u32)>, BackendError> {
        self.activity.app_counts(&format!("{year:04}-"))
    }

    pub fn record_activity(
        &self,
        date: &str,
        chars: u64,
        duration_ms: u64,
    ) -> Result<(), BackendError> {
        self.activity.bump(date, chars, duration_ms)?;
        self.publish_history_changed();
        Ok(())
    }

    pub fn append_history(
        &self,
        session: DictationSession,
        retention_days: u32,
        max_entries: Option<u32>,
    ) -> Result<(), BackendError> {
        self.history
            .append_with_retention(session, retention_days, max_entries)?;
        self.publish_history_changed();
        Ok(())
    }

    pub fn upsert_history(
        &self,
        session: DictationSession,
        retention_days: u32,
        max_entries: Option<u32>,
    ) -> Result<(), BackendError> {
        self.history
            .upsert_with_retention(session, retention_days, max_entries)?;
        self.publish_history_changed();
        Ok(())
    }

    pub fn delete_history(&self, id: &str) -> Result<(), BackendError> {
        self.history.delete(id)?;
        self.publish_history_changed();
        Ok(())
    }

    pub fn delete_history_reference_image(
        &self,
        id: &str,
        sequence: u32,
    ) -> Result<Option<DictationSession>, BackendError> {
        let updated = self.history.delete_reference_image(id, sequence)?;
        if updated.is_some() {
            self.publish_history_changed();
        }
        Ok(updated)
    }

    pub fn data_dir(&self) -> &std::path::Path {
        &self.config.data_dir
    }

    pub fn update_history_entry(&self, session: DictationSession) -> Result<bool, BackendError> {
        let updated = self.history.update_entry(session)?;
        if updated {
            self.publish_history_changed();
        }
        Ok(updated)
    }

    pub fn apply_history_repolish(
        &self,
        session_id: &str,
        text: String,
        style_pack_id: Option<String>,
    ) -> Result<DictationSession, BackendError> {
        if text.trim().is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "repolish text is empty",
            ));
        }
        let mut entry = self
            .list_history()?
            .into_iter()
            .find(|entry| entry.id == session_id)
            .ok_or_else(|| {
                BackendError::new(BackendErrorCode::InvalidArgument, "history entry not found")
            })?;
        if entry.source != HistorySource::QuickNote {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "only quick-note history can apply repolish results",
            ));
        }
        entry.final_text = text;
        entry.error_code = None;
        if style_pack_id.is_some() {
            entry.style_pack_id = style_pack_id;
        }
        if !self.update_history_entry(entry.clone())? {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "history entry not found",
            ));
        }
        Ok(entry)
    }

    pub fn apply_history_retranscription(
        &self,
        session_id: &str,
        text: String,
        source_text: Option<String>,
        channel: crate::auxiliary::RetranscriptionChannel,
        provider_label: &crate::auxiliary::AsrCallLabel,
        elapsed_ms: u64,
    ) -> Result<DictationSession, BackendError> {
        // The host supplies only bytes and the measured provider result. All
        // record attribution/mutation stays here so Tauri and future hosts
        // cannot retain different meanings for a successful retranscription.
        if text.trim().is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "retranscription text is empty",
            ));
        }
        let mut entry = self
            .list_history()?
            .into_iter()
            .find(|entry| entry.id == session_id)
            .ok_or_else(|| {
                BackendError::new(BackendErrorCode::InvalidArgument, "history entry not found")
            })?;
        if !entry.can_apply_retranscription() {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "history entry is not a failed transcription",
            ));
        }
        entry.raw_transcript = source_text.clone().unwrap_or_else(|| text.clone());
        entry.final_text = text;
        entry.polish_source = source_text;
        entry.error_code = None;
        match channel {
            crate::auxiliary::RetranscriptionChannel::Omni => {
                entry.asr_provider = None;
                entry.asr_model = None;
                entry.asr_ms = None;
                entry.llm_provider = Some(provider_label.provider.clone());
                entry.llm_model = provider_label.model.clone();
                entry.polish_ms = Some(elapsed_ms);
            }
            crate::auxiliary::RetranscriptionChannel::Asr => {
                entry.asr_provider = Some(provider_label.provider.clone());
                entry.asr_model = provider_label.model.clone();
                entry.asr_ms = Some(elapsed_ms);
                entry.llm_provider = None;
                entry.llm_model = None;
                entry.polish_ms = None;
            }
        }
        if !self.update_history_entry(entry.clone())? {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "history entry not found",
            ));
        }
        Ok(entry)
    }

    pub fn clear_history(&self) -> Result<(), BackendError> {
        self.clear_history_with_removed_ids().map(|_| ())
    }

    pub fn clear_history_with_removed_ids(&self) -> Result<Vec<String>, BackendError> {
        let ids = self.history.clear_with_removed_ids()?;
        self.publish_history_changed();
        Ok(ids)
    }

    pub(super) fn publish_history_changed(&self) {
        let revision = self.history_revision.fetch_add(1, Ordering::AcqRel) + 1;
        self.events.publish(
            None,
            BackendEventKind::HistoryChanged(HistoryChange { revision }),
        );
    }

    pub fn list_vocabulary(&self) -> Result<Vec<DictionaryEntry>, BackendError> {
        self.vocabulary.list()
    }

    /// Return effective vocabulary phrases in persisted order. Hosts reuse this
    /// owned projection instead of duplicating the filtering rule.
    pub fn enabled_vocabulary_phrases(&self) -> Vec<String> {
        self.vocabulary.effective_phrases().unwrap_or_default()
    }

    /// Return the active group's phrases or the enabled default vocabulary in ASR priority order.
    pub fn asr_vocabulary_phrases(&self) -> Vec<String> {
        match self.vocabulary.selected_group() {
            Ok(Some(group)) => return crate::vocabulary::group_phrases(group),
            Ok(None) => {}
            Err(_) => return Vec::new(),
        }
        let entries = self
            .list_vocabulary()
            .unwrap_or_default()
            .into_iter()
            .filter(|entry| entry.enabled)
            .collect();
        crate::vocabulary::prioritize_vocabulary_for_asr(entries)
    }

    /// Return the instance-local correction suggestions awaiting a user
    /// decision. The returned value is owned and safe to render on any host.
    pub fn pending_corrections(&self) -> Vec<PendingCorrection> {
        let mut pending = self
            .pending_corrections
            .lock()
            .expect("pending correction lock poisoned");
        pending.retain(|item| item.expires_at_ms > chrono::Utc::now().timestamp_millis());
        pending.clone()
    }

    pub fn expression_profile_directions(
        &self,
    ) -> Result<Vec<crate::expression_observation::StableExpressionDirection>, BackendError> {
        let profile = self
            .expression_profile
            .lock()
            .map_err(|_| {
                BackendError::new(
                    BackendErrorCode::Internal,
                    "expression profile lock unavailable",
                )
            })?
            .clone();
        profile
            .ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::Persistence,
                    "expression profile is unavailable",
                )
            })?
            .stable_directions()
    }

    pub fn clear_expression_profile(&self) -> Result<(), BackendError> {
        self.ensure_runtime_ready()?;
        let _guard = self.settings_write_gate.lock().map_err(|_| {
            BackendError::new(BackendErrorCode::Internal, "settings lock unavailable")
        })?;
        self.disarm_edit_observation();
        let mut profile = self.expression_profile.lock().map_err(|_| {
            BackendError::new(
                BackendErrorCode::Internal,
                "expression profile lock unavailable",
            )
        })?;
        if let Some(existing) = profile.as_ref() {
            if existing.clear().is_ok() {
                return Ok(());
            }
        }
        let store =
            crate::expression_observation::ExpressionProfileStore::reset_at_data_dir(
                &self.config.data_dir,
            )?;
        *profile = Some(Arc::new(store));
        Ok(())
    }

    /// Queue one observed manual correction. Duplicate pairs are ignored and
    /// the oldest item is dropped when the bounded card capacity is reached.
    #[cfg(test)]
    pub(crate) fn queue_pending_correction(
        &self,
        pattern: String,
        replacement: String,
    ) -> Result<Option<PendingCorrection>, BackendError> {
        queue_pending_correction_state(
            &self.pending_corrections,
            &self.events,
            pattern,
            replacement,
            None,
            self.get_preferences()
                .vocabulary_learning_settings
                .suggestion_seconds,
        )
    }

    pub(super) fn disarm_edit_observation(&self) {
        self.edit_observation_generation
            .fetch_add(1, Ordering::AcqRel);
        self.deps.services.edit_observation.disarm();
    }

    pub(super) fn arm_edit_observation(
        &self,
        session_id: SessionId,
        enabled: bool,
        insert_outcome: Option<InsertOutcome>,
        typed_text: &str,
    ) {
        // Privacy changes are not a frozen dictation option. Serialize this
        // native registration with settings updates so a mid-session opt-out
        // cannot be undone by an older dictation completing afterwards.
        let _settings_guard = self
            .settings_write_gate
            .lock()
            .expect("settings write gate poisoned");
        // Native settings can hold this gate while A completes, is cancelled,
        // and B starts. Recheck ownership after the wait, before disarming or
        // reading any document for an obsolete completion.
        {
            let state = self.state.read().expect("backend state lock poisoned");
            if state
                .dictation
                .session_id
                .is_some_and(|id| id != session_id)
                || state
                    .session(session_id)
                    .is_none_or(|snapshot| snapshot.phase != DictationPhase::Completed)
            {
                return;
            }
        }
        self.disarm_edit_observation();
        let preferences = self.get_preferences();
        if !enabled
            || (!preferences.vocabulary_learning_enabled
                && !preferences.expression_learning_enabled)
            || !matches!(insert_outcome, Some(InsertOutcome::Inserted))
            || typed_text.trim().is_empty()
        {
            return;
        }
        let expected_generation = self.edit_observation_generation.load(Ordering::Acquire);
        let settings = preferences.vocabulary_learning_settings.normalized();
        let vocabulary = preferences
            .vocabulary_learning_enabled
            .then(|| CoreEditObservationSink {
                session_id,
                settings,
                expected_generation,
                generation: Arc::clone(&self.edit_observation_generation),
                typed_text: typed_text.to_string(),
                pending: Arc::clone(&self.pending_corrections),
                events: Arc::clone(&self.events),
                dictionary: Arc::clone(&self.vocabulary),
            });
        let expression_profile = if preferences.expression_learning_enabled {
            self.expression_profile
                .lock()
                .ok()
                .and_then(|profile| profile.clone())
        } else {
            None
        };
        if vocabulary.is_none() && expression_profile.is_none() {
            return;
        }
        let sink = Arc::new(CombinedEditObservationSink {
            vocabulary,
            expression_generation: expression_profile
                .as_ref()
                .map(|profile| profile.generation()),
            expression_profile,
            typed_text: typed_text.to_string(),
            session_id,
            clock: Arc::clone(&self.clock),
            generation: Arc::clone(&self.edit_observation_generation),
            expected_generation,
            settings_gate: Arc::clone(&self.settings_write_gate),
            duration: std::time::Duration::from_secs(settings.observation_seconds as u64),
        });
        if let Err(error) = self
            .deps
            .services
            .edit_observation
            .arm(typed_text.to_string(), sink)
        {
            log::warn!("failed to arm edit observation: {error}");
        }
        if self.edit_observation_generation.load(Ordering::Acquire) != expected_generation {
            // A new start may disarm during the synchronous Host call. Another
            // completion cannot arm while this settings guard is held, so only
            // the obsolete registration is removed; preserve B's generation.
            self.deps.services.edit_observation.disarm();
        }
    }

    /// Accept one suggestion and atomically remove it only after the shared
    /// vocabulary mutation succeeds. Repeated or stale ids are idempotent.
    pub fn accept_pending_correction(
        &self,
        id: &str,
    ) -> Result<Option<PendingCorrection>, BackendError> {
        let _settings = self.settings_write_gate.lock().map_err(|_| BackendError::new(
            BackendErrorCode::Internal, "learningStoreFailed"))?;
        let (suggestion, added, snapshot) = {
            let mut pending = self
                .pending_corrections
                .lock()
                .expect("pending correction lock poisoned");
            let Some(index) = pending.iter().position(|item| item.id == id) else {
                return Ok(None);
            };
            let suggestion = pending[index].clone();
            if suggestion.observation_id.is_some_and(|generation|
                generation != self.edit_observation_generation.load(Ordering::Acquire)
                    || !self.get_preferences().vocabulary_learning_enabled) {
                return Err(BackendError::new(BackendErrorCode::InvalidArgument, "learningSourceExpired"));
            }
            if suggestion.expires_at_ms <= chrono::Utc::now().timestamp_millis() {
                pending.remove(index);
                self.events.publish(
                    None,
                    BackendEventKind::VocabularySuggestionsChanged(pending.clone()),
                );
                return Ok(None);
            }
            let added = self.vocabulary.add_if_absent(
                suggestion.replacement.clone(),
                Some(LEARNED_VOCAB_NOTE.to_string()),
            )?;
            pending.remove(index);
            (suggestion, added.is_some(), pending.clone())
        };
        if added {
            self.publish_vocabulary_changed();
        }
        self.events.publish(
            None,
            BackendEventKind::VocabularySuggestionsChanged(snapshot),
        );
        Ok(Some(suggestion))
    }

    /// Reject one suggestion without creating a hidden deny-list.
    pub fn reject_pending_correction(&self, id: &str) -> bool {
        let snapshot = {
            let mut pending = self
                .pending_corrections
                .lock()
                .expect("pending correction lock poisoned");
            let Some(index) = pending.iter().position(|item| item.id == id) else {
                return false;
            };
            pending.remove(index);
            pending.clone()
        };
        self.events.publish(
            None,
            BackendEventKind::VocabularySuggestionsChanged(snapshot),
        );
        true
    }

    /// Dismiss the complete card. Empty dismissals are idempotent and do not
    /// publish redundant events.
    pub fn dismiss_pending_corrections(&self) {
        let changed = {
            let mut pending = self
                .pending_corrections
                .lock()
                .expect("pending correction lock poisoned");
            if pending.is_empty() {
                false
            } else {
                pending.clear();
                true
            }
        };
        if changed {
            self.events.publish(
                None,
                BackendEventKind::VocabularySuggestionsChanged(Vec::new()),
            );
        }
    }

    /// Explicit user-confirmed vocabulary collection from an in-app editor.
    /// This path intentionally does not require permission to read other apps.
    pub fn add_learned_vocabulary(
        &self,
        phrase: String,
    ) -> Result<Option<DictionaryEntry>, BackendError> {
        let phrase = phrase.trim();
        if phrase.is_empty() || phrase.chars().count() > 64 || phrase.chars().any(char::is_control)
        {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "enter a word or phrase of 1–64 characters",
            ));
        }
        self.add_vocabulary_if_absent(phrase.to_owned(), Some(LEARNED_VOCAB_NOTE.to_owned()))
    }

    pub fn add_vocabulary(
        &self,
        phrase: String,
        note: Option<String>,
    ) -> Result<DictionaryEntry, BackendError> {
        let entry = self.vocabulary.add(phrase, note)?;
        self.publish_vocabulary_changed();
        Ok(entry)
    }

    pub(crate) fn add_vocabulary_if_absent(
        &self,
        phrase: String,
        note: Option<String>,
    ) -> Result<Option<DictionaryEntry>, BackendError> {
        let entry = self.vocabulary.add_if_absent(phrase, note)?;
        if entry.is_some() {
            self.publish_vocabulary_changed();
        }
        Ok(entry)
    }

    pub fn record_vocabulary_hits(&self, text: &str) -> Result<u64, BackendError> {
        let hits = self.vocabulary.record_hits(text)?;
        if hits > 0 {
            self.publish_vocabulary_changed();
        }
        Ok(hits)
    }

    pub fn remove_vocabulary(&self, id: &str) -> Result<(), BackendError> {
        self.vocabulary.remove(id)?;
        self.publish_vocabulary_changed();
        Ok(())
    }

    pub fn set_vocabulary_enabled(&self, id: &str, enabled: bool) -> Result<(), BackendError> {
        self.vocabulary.set_enabled(id, enabled)?;
        self.publish_vocabulary_changed();
        Ok(())
    }

    pub fn update_vocabulary_phrase(&self, id: &str, phrase: String) -> Result<(), BackendError> {
        self.vocabulary.update_phrase(id, phrase)?;
        self.publish_vocabulary_changed();
        Ok(())
    }

    pub fn list_correction_rules(&self) -> Result<Vec<CorrectionRule>, BackendError> {
        self.correction_rules.list()
    }

    pub fn add_correction_rule(
        &self,
        pattern: String,
        replacement: String,
    ) -> Result<CorrectionRule, BackendError> {
        let rule = self.correction_rules.add(pattern, replacement)?;
        self.publish_vocabulary_changed();
        Ok(rule)
    }

    pub fn save_correction_rule(
        &self,
        id: Option<&str>,
        pattern: String,
        replacement: String,
        enabled: Option<bool>,
    ) -> Result<CorrectionRule, BackendError> {
        let rule = self
            .correction_rules
            .save(id, pattern, replacement, enabled)?;
        self.publish_vocabulary_changed();
        Ok(rule)
    }

    pub fn remove_correction_rule(&self, id: &str) -> Result<(), BackendError> {
        self.correction_rules.remove(id)?;
        self.publish_vocabulary_changed();
        Ok(())
    }

    pub fn set_correction_rule_enabled(&self, id: &str, enabled: bool) -> Result<(), BackendError> {
        self.correction_rules.set_enabled(id, enabled)?;
        self.publish_vocabulary_changed();
        Ok(())
    }

    pub fn list_vocabulary_presets(&self) -> Result<VocabPresetStore, BackendError> {
        crate::vocabulary::list_vocab_presets(&self.config.data_dir)
    }

    pub fn save_vocabulary_presets(&self, store: &VocabPresetStore) -> Result<(), BackendError> {
        crate::vocabulary::save_vocab_presets(&self.config.data_dir, store)?;
        self.publish_vocabulary_changed();
        Ok(())
    }

    pub fn vocabulary_groups(
        &self,
    ) -> Result<(Option<String>, Vec<crate::VocabPreset>), BackendError> {
        let current = crate::vocabulary::active_vocab_group_id(&self.config.data_dir)?;
        let groups = self.list_vocabulary_presets()?.custom;
        Ok((
            current.filter(|id| groups.iter().any(|group| group.id == *id)),
            groups,
        ))
    }

    pub fn set_active_vocabulary_group(&self, id: Option<&str>) -> Result<(), BackendError> {
        crate::vocabulary::set_active_vocab_group(&self.config.data_dir, id)?;
        self.publish_vocabulary_changed();
        Ok(())
    }

    pub fn write_vocabulary_group(
        &self,
        expected: Option<crate::VocabPreset>,
        draft: crate::VocabPreset,
    ) -> Result<crate::VocabPreset, BackendError> {
        let group = crate::vocabulary::write_vocab_group(&self.config.data_dir, expected, draft)?;
        self.publish_vocabulary_changed();
        Ok(group)
    }

    pub fn delete_vocabulary_group(
        &self,
        expected: &crate::VocabPreset,
    ) -> Result<(), BackendError> {
        crate::vocabulary::delete_vocab_group(&self.config.data_dir, expected)?;
        self.publish_vocabulary_changed();
        Ok(())
    }

    pub fn append_vocabulary_phrases(
        &self,
        group_id: Option<&str>,
        phrases: Vec<String>,
    ) -> Result<usize, BackendError> {
        let added = match group_id {
            Some(id) => {
                crate::vocabulary::append_vocab_group_phrases(&self.config.data_dir, id, phrases)?
            }
            None => self.vocabulary.append_phrases(phrases)?,
        };
        if added > 0 {
            self.publish_vocabulary_changed();
        }
        Ok(added)
    }

    pub(super) fn publish_vocabulary_changed(&self) {
        let revision = self.vocabulary_revision.fetch_add(1, Ordering::AcqRel) + 1;
        self.events.publish(
            None,
            BackendEventKind::VocabularyChanged(VocabularyChange { revision }),
        );
    }
}

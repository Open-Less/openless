//! Validated settings transactions and translation targets.

use super::*;

pub(in crate::api) fn settings_transaction_error(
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

impl OpenLessBackend {
    pub fn list_translation_targets(&self) -> (Vec<String>, String) {
        let preferences = self.preferences.get();
        let targets = crate::settings::effective_translation_targets(&preferences);
        let selected =
            crate::settings::canonical_translation_target(&preferences.translation_target_language);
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
            if ordered.len() != current.len() || ordered.iter().any(|item| !current.contains(item))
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

    pub fn get_preferences(&self) -> UserPreferences {
        self.preferences.get()
    }

    /// Pair a settings document with the CAS revision under the same writer
    /// gate used by update_settings. Hosts must not stamp an old draft with a
    /// later revision obtained from an unrelated backend snapshot.
    pub fn settings_snapshot(&self) -> (UserPreferences, u64) {
        let _guard = self
            .settings_write_gate
            .lock()
            .expect("settings writer gate poisoned");
        (
            self.preferences.get(),
            self.preferences_revision.load(Ordering::Acquire),
        )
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
            .reconfigured();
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
        crate::reject_hotkey_collisions(&preferences, self.platform_profile()).map_err(
            |message| BackendError::new(crate::BackendErrorCode::InvalidArgument, message),
        )?;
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
            .reconfigured();
        self.publish_preferences_changed();
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn set_preferences_preserving_style_validated(
        &self,
        mut preferences: UserPreferences,
    ) -> Result<(), BackendError> {
        crate::sync_dictation_hotkey_legacy_fields(&mut preferences);
        crate::reject_hotkey_collisions(&preferences, self.platform_profile()).map_err(
            |message| BackendError::new(crate::BackendErrorCode::InvalidArgument, message),
        )?;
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
        preferences.auto_enter_after_insert_delay_ms = preferences
            .auto_enter_after_insert_delay_ms
            .min(crate::shared_types::AUTO_ENTER_AFTER_INSERT_MAX_DELAY_MS);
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

        let profile = self.platform_profile();
        let reconciled_hotkey_count = match crate::reject_hotkey_collisions(&preferences, profile) {
            Ok(()) => 0,
            Err(message)
                if options.collision_policy == crate::SettingsCollisionPolicy::Reconcile =>
            {
                let adjusted =
                    crate::reconcile_hotkey_collisions(&mut preferences, &previous, profile);
                crate::reject_hotkey_collisions(&preferences, profile).map_err(|leftover| {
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

        let voice_activation_config =
            crate::voice_activation::VoiceActivationConfig::from_preferences(&preferences, 0);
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
                    *failure.error,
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
                *failure.error,
                compensation_errors,
            ));
        }

        let preferences = self.preferences.set_and_get(preferences).map_err(|error| {
            let compensation = runtime.restore(&effects, &receipt).err();
            settings_transaction_error(error, compensation.into_iter().collect())
        })?;

        if effects.hotkeys.is_some()
            || previous.voice_activation_enabled != preferences.voice_activation_enabled
            || previous.voice_activation_hotkey_linked != preferences.voice_activation_hotkey_linked
        {
            self.hotkey
                .lock()
                .expect("hotkey interpreter lock poisoned")
                .reconfigured();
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

    pub(in crate::api) fn publish_preferences_changed(&self) {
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
}

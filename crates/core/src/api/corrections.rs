//! Correction suggestions, observation and accepted rule changes.

use super::*;

struct CoreEditObservationSink {
    session_id: SessionId,
    settings: crate::shared_types::VocabularyLearningSettings,
    expected_generation: u64,
    generation: Arc<AtomicU64>,
    typed_text: String,
    pending: Arc<Mutex<Vec<PendingCorrection>>>,
    events: Arc<EventBus>,
    dictionary: Arc<DictionaryStore>,
}

struct CombinedEditObservationSink {
    vocabulary: Option<CoreEditObservationSink>,
    expression_profile: Option<Arc<crate::expression_observation::ExpressionProfileStore>>,
    expression_generation: Option<u64>,
    typed_text: String,
    session_id: SessionId,
    clock: Arc<dyn Clock>,
    generation: Arc<AtomicU64>,
    expected_generation: u64,
    settings_gate: Arc<Mutex<()>>,
    duration: std::time::Duration,
}

impl EditObservationSink for CombinedEditObservationSink {
    fn publish_vocabulary_only(&self, edit: crate::host_document::EditPair) -> bool {
        self.vocabulary
            .as_ref()
            .is_some_and(|sink| sink.publish(edit))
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
                        crate::timestamps::learning_day(self.clock.today_local()),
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
        let Ok(known) = self.dictionary.list() else {
            return false;
        };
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

pub(in crate::api) fn queue_pending_correction_state(
    pending: &Arc<Mutex<Vec<PendingCorrection>>>,
    events: &Arc<EventBus>,
    pattern: String,
    replacement: String,
    generation: Option<(&AtomicU64, u64)>,
    suggestion_seconds: u32,
) -> Result<Option<PendingCorrection>, BackendError> {
    if [pattern.as_str(), replacement.as_str()]
        .iter()
        .any(|value| {
            value.trim().is_empty()
                || value.chars().count() > 64
                || value.chars().any(char::is_control)
                || crate::expression_observation::contains_sensitive_text(value)
        })
    {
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
        let now = jiff::Timestamp::now().as_millisecond();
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

impl OpenLessBackend {
    /// Return the instance-local correction suggestions awaiting a user
    /// decision. The returned value is owned and safe to render on any host.
    pub fn pending_corrections(&self) -> Vec<PendingCorrection> {
        let mut pending = self
            .pending_corrections
            .lock()
            .expect("pending correction lock poisoned");
        pending.retain(|item| item.expires_at_ms > jiff::Timestamp::now().as_millisecond());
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
        let store = crate::expression_observation::ExpressionProfileStore::reset_at_data_dir(
            &self.config.data_dir,
        )?;
        *profile = Some(Arc::new(store));
        Ok(())
    }

    /// Queue one observed manual correction. Duplicate pairs are ignored and
    /// the oldest item is dropped when the bounded card capacity is reached.
    pub fn queue_pending_correction(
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

    pub(in crate::api) fn disarm_edit_observation(&self) {
        self.edit_observation_generation
            .fetch_add(1, Ordering::AcqRel);
        self.deps.services.edit_observation.disarm();
    }

    pub(in crate::api) fn arm_edit_observation(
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
        let _settings = self
            .settings_write_gate
            .lock()
            .map_err(|_| BackendError::new(BackendErrorCode::Internal, "learningStoreFailed"))?;
        let (suggestion, added, snapshot) = {
            let mut pending = self
                .pending_corrections
                .lock()
                .expect("pending correction lock poisoned");
            let Some(index) = pending.iter().position(|item| item.id == id) else {
                return Ok(None);
            };
            let suggestion = pending[index].clone();
            if suggestion.observation_id.is_some_and(|generation| {
                generation != self.edit_observation_generation.load(Ordering::Acquire)
                    || !self.get_preferences().vocabulary_learning_enabled
            }) {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "learningSourceExpired",
                ));
            }
            if suggestion.expires_at_ms <= jiff::Timestamp::now().as_millisecond() {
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

    pub fn add_correction_rule_with_mode(
        &self,
        pattern: String,
        replacement: String,
        is_regex: bool,
    ) -> Result<CorrectionRule, BackendError> {
        let rule = self
            .correction_rules
            .add_with_mode(pattern, replacement, is_regex)?;
        self.publish_vocabulary_changed();
        Ok(rule)
    }

    pub fn remove_correction_rules(
        &self,
        ids: &std::collections::HashSet<String>,
    ) -> Result<(), BackendError> {
        if !ids.is_empty() {
            self.correction_rules
                .remove_many(ids.iter().map(String::as_str))?;
            self.publish_vocabulary_changed();
        }
        Ok(())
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

    pub fn edit_correction_rule(
        &self,
        id: Option<&str>,
        pattern: String,
        replacement: String,
        is_regex: bool,
    ) -> Result<CorrectionRule, BackendError> {
        if pattern.trim() == replacement.trim() {
            return Err(BackendError::new(BackendErrorCode::InvalidArgument, "unchanged correction"));
        }
        self.save_correction_rule_with_mode(id, pattern, replacement, None, Some(is_regex))
    }

    pub fn save_correction_rule_with_mode(
        &self,
        id: Option<&str>,
        pattern: String,
        replacement: String,
        enabled: Option<bool>,
        is_regex: Option<bool>,
    ) -> Result<CorrectionRule, BackendError> {
        let rule =
            self.correction_rules
                .save_with_mode(id, pattern, replacement, enabled, is_regex)?;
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
}

#[cfg(test)]
mod range_identity;

#[cfg(test)]
mod tests;

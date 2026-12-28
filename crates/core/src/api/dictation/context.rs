//! Freeze the submitted session and manage provider prewarming.

use super::*;

// Match the desktop document read budget. A browser control label only enriches
// the scene prompt; the frozen target and app policy must still resolve normally.
const INPUT_LOCATION_BUDGET: std::time::Duration = std::time::Duration::from_millis(250);

impl OpenLessBackend {
    pub(in crate::api) async fn capture_dictation_context(
        &self,
        options: &DictationStartOptions,
        purpose: DictationContextPurpose,
    ) -> Result<DictationContext, BackendError> {
        self.capture_dictation_context_with_host(
            options,
            purpose,
            self.deps.services.host_context.as_ref(),
            self.deps.text_inserter.as_ref(),
            None,
        )
        .await
    }

    pub(in crate::api) async fn capture_dictation_context_with_host(
        &self,
        options: &DictationStartOptions,
        purpose: DictationContextPurpose,
        host_context: &dyn HostContextAdapter,
        inserter: &dyn crate::TextInserter,
        reservation_insertion_preferences: Option<&UserPreferences>,
    ) -> Result<DictationContext, BackendError> {
        let revision = self.dictation_provider_revision();
        // Freeze data consent before any capture/configuration await. The
        // permission belongs to this request, not to mutable style preferences.
        let (preferences, document_permission) = self.preferences.capture_document_permission();
        let foreground_output = purpose == DictationContextPurpose::Dictation
            && options.insert_text
            && options.output_target == DictationOutputTarget::ForegroundApp;
        let input_app = if foreground_output {
            host_context.input_app()
        } else {
            None
        };
        let explicit_style = options
            .style_pack_id
            .as_deref()
            .filter(|id| !id.trim().is_empty());
        // Capture target metadata and optional AX context in parallel so slow UI
        // accessibility trees do not serialize ahead of microphone promotion.
        let allow_document_context = document_permission
            .as_ref()
            .is_some_and(|permit| permit.is_valid());
        let background = if foreground_output
            && allow_document_context
            && reservation_insertion_preferences
                .is_some_and(|prefs| prefs.insert_at_current_cursor && prefs.cursor_context_enabled)
        {
            let deadline = tokio::time::Instant::now() + INPUT_LOCATION_BUDGET;
            host_context
                .background_input_context(deadline.into_std())
                .map(|capture| {
                    let slot = Arc::new(std::sync::OnceLock::new());
                    let result = Arc::downgrade(&slot);
                    let permit = document_permission.clone();
                    self.deps.task_spawner.spawn(Box::pin(async move {
                        let capture = crate::host_document::permission::dispatch(permit, capture);
                        if let Ok(Ok(value)) = tokio::time::timeout_at(deadline, capture).await {
                            if tokio::time::Instant::now() < deadline {
                                if let Some(slot) = result.upgrade() {
                                    let _ = slot.set(value);
                                }
                            }
                        }
                    }));
                    slot
                })
        } else {
            None
        };
        let need_host_capture = options.front_app.is_none()
            || (preferences.cursor_context_enabled && options.cursor_context.is_none());
        let (input_location, document_context, host_capture) = tokio::join!(
            async {
                if background.is_none() && foreground_output && preferences.cursor_context_enabled {
                    tokio::time::timeout(
                        INPUT_LOCATION_BUDGET,
                        host_context.capture_input_location(),
                    )
                    .await
                    .ok()
                    .flatten()
                } else {
                    None
                }
            },
            async {
                if background.is_none() && foreground_output && allow_document_context {
                    host_context.capture_document_context().await
                } else {
                    None
                }
            },
            async {
                if need_host_capture {
                    Some(host_context.capture(allow_document_context).await)
                } else {
                    None
                }
            },
        );
        let (mut assigned_ids, input_scene_prefix) = input_app
            .as_ref()
            .map(|app| self.app_styles.selection(app, input_location.as_deref()))
            .unwrap_or_else(|| {
                (
                    Vec::new(),
                    crate::app_style_routing::input_scene_prefix(
                        None,
                        None,
                        None,
                        None,
                        input_location.as_deref(),
                    ),
                )
            });
        // Caller-supplied app context preserves the existing manual-style fallback.
        // The actual target still supplies scene metadata independently of style routing.
        if explicit_style.is_some() || options.front_app.is_some() {
            assigned_ids.clear();
        }
        let active_id = explicit_style.unwrap_or(&preferences.active_style_pack_id);
        let (style_pack, polish_style, available_styles) =
            self.style_packs.capture_dictation_styles(
                assigned_ids.iter().map(String::as_str),
                active_id,
                &preferences.active_style_pack_id,
            )?;
        let mut captured_options = options.clone();
        if !allow_document_context {
            // This switch controls document text, including text supplied by
            // callers. Front-application metadata is still needed for history,
            // application-aware polish, and macOS Auto newline selection.
            captured_options.cursor_context = None;
        }
        if let Some(capture_result) = host_capture {
            match capture_result {
                Ok(capture) => {
                    captured_options.front_app = captured_options.front_app.or(capture.front_app);
                    if preferences.cursor_context_enabled {
                        captured_options.cursor_context =
                            captured_options.cursor_context.or(capture.cursor_context);
                    }
                }
                Err(error) => log::warn!("host context capture failed: {error}"),
            }
        }
        let options = &captured_options;
        let insertion_preferences = reservation_insertion_preferences.unwrap_or(&preferences);
        let insertion_policy =
            inserter.resolve_session_policy(insertion_preferences, options.front_app.as_deref());
        let hotwords = self.vocabulary.effective_phrases()?;
        let pipeline_mode = crate::shared_types::effective_pipeline_mode(
            preferences.multimodal_pipeline_enabled,
            preferences.pipeline_mode,
        );
        let traditional = pipeline_mode != crate::shared_types::PipelineMode::Multimodal;
        let warmed = (purpose == DictationContextPurpose::Dictation)
            .then(|| self.warmed_dictation_providers(revision))
            .flatten();
        let providers = match warmed {
            Some(providers) => providers,
            None => {
                self.resolve_dictation_providers(&preferences, purpose, pipeline_mode)
                    .await?
            }
        };
        let deferred_llm_error = providers.llm_error;
        let history_window = providers
            .llm
            .history_window(preferences.polish_context_window_minutes);
        // A previous keyboard result may still be committing to SQLite.
        // The traditional engine refreshes prior turns in delivery order, so
        // microphone admission need not block on the history transaction.
        let defer_history = purpose == DictationContextPurpose::Dictation
            && traditional
            && self.pending_persistence_count.load(Ordering::Acquire) != 0;
        let recent_history = if defer_history
            || options.output_target == DictationOutputTarget::AskComposer
            || history_window == 0
        {
            Vec::new()
        } else {
            self.history
                .recent_within_minutes(history_window)
                .unwrap_or_else(|error| {
                    log::warn!(
                        "failed to capture polish history context; using a single turn: {error}"
                    );
                    Vec::new()
                })
        };
        let mut context = DictationContext::capture_with_policy(
            &preferences,
            &style_pack,
            DictationProviderInvocations::new(providers.asr, providers.llm, providers.omni),
            hotwords,
            recent_history,
            options,
            crate::dictation_context::DictationCapturePolicy {
                profile: self.platform_profile(),
                insertion: insertion_policy,
                insertion_preferences,
            },
        );
        if purpose != DictationContextPurpose::Dictation {
            context.recording.feedback.cue = crate::StartCue::Off;
        }
        context.style_choices.automatic = style_pack;
        context.style_choices.polish = polish_style;
        context.style_choices.available = available_styles;
        if options.skip_auto_style {
            context = context.with_style_selection(DictationStyleSelection::SkipAuto)?;
        }
        context.polish.document_context = document_context;
        context.document_permission = document_permission;
        context.background_input = background;
        if foreground_output {
            context.polish.input_scene_prefix = Some(input_scene_prefix);
        }
        context.input_app = input_app;
        context.pipeline_mode = pipeline_mode;
        if purpose == DictationContextPurpose::Dictation
            && crate::channel_failover::eligible(&context)
            && (!preferences.asr_failover_channels.is_empty()
                || !preferences.llm_failover_channels.is_empty())
        {
            context.failover = crate::channel_failover::Plan::freeze(
                &self.deps.credential_store,
                &preferences,
                &context,
                revision,
                Arc::clone(&self.preferences_revision),
                Arc::clone(&self.provider_credentials_revision),
            )
            .await;
        }
        if purpose == DictationContextPurpose::Dictation
            && options.output_target != DictationOutputTarget::AskComposer
            && preferences.expression_learning_enabled
        {
            if let Ok(_guard) = self.settings_write_gate.try_lock() {
                if self.get_preferences().expression_learning_enabled {
                    if let Some(profile) = self
                        .expression_profile
                        .lock()
                        .ok()
                        .and_then(|profile| profile.clone())
                    {
                        match profile.stable_directions() {
                            Ok(directions) => {
                                if let Some(instructions) =
                                    crate::expression_observation::prompt_instructions(&directions)
                                {
                                    context = context.with_expression_instructions(instructions);
                                }
                            }
                            Err(error) => log::warn!("expression profile unavailable: {error}"),
                        }
                    }
                }
            }
        }
        // Issue #1032: when the LLM channel is not configured, mark the
        // session as eligible for the Raw fallback instead of dispatching a
        // polish request that cannot succeed. The context keeps its original
        // style until the destination is known, so a later Cloud Note or
        // translation choice can still take the polish path. A configured
        // channel whose call fails still takes the polish fallback path below.
        if purpose == DictationContextPurpose::Dictation
            && traditional
            && deferred_llm_error.is_none()
            && context.uses_llm_polisher()
            && !crate::provider_resolution::llm_ready(
                self.deps.credential_store.as_ref(),
                &context.llm,
                &preferences,
            )
            .await
        {
            context = context.with_unconfigured_llm_raw();
        }
        // Pure local: recognition runs on this device and the polish channel
        // is turned off too — output the raw transcript instead of refusing to
        // start. The error is kept below for a later translation request.
        if purpose == DictationContextPurpose::Dictation
            && traditional
            && deferred_llm_error.is_some()
            && context.uses_llm_polisher()
            && crate::dictation_context::is_local_asr_provider(&context.asr.provider_type)
        {
            context = context.with_unconfigured_llm_raw();
        }
        if let Some(error) = deferred_llm_error {
            if purpose != DictationContextPurpose::Dictation || context.uses_llm_polisher() {
                return Err(error);
            }
            context.deferred_llm_error = Some(error);
        }
        context.correction_rules = self
            .correction_rules
            .list()?
            .into_iter()
            .filter(|rule| rule.enabled)
            .collect();
        if let Some(recorder) = &self.deps.services.usage_recorder {
            context.attach_usage_recorder(Arc::clone(recorder));
        }
        // Freeze the session only after all readiness and host capture awaits.
        // Retain the invalid token so a later grant cannot revive old data.
        context.discard_invalid_document_context();
        Ok(context)
    }

    pub(in crate::api) fn dictation_provider_revision(&self) -> (u64, u64) {
        (
            self.preferences_revision.load(Ordering::Acquire),
            self.provider_credentials_revision.load(Ordering::Acquire),
        )
    }

    fn warmed_dictation_providers(
        &self,
        revision: (u64, u64),
    ) -> Option<ResolvedDictationProviders> {
        let warm = self.dictation_provider_warmth.lock().unwrap();
        let warm = warm.as_ref()?;
        (warm.revision == revision
            && self.dictation_provider_revision() == revision
            && warm.until > std::time::Instant::now())
        .then(|| warm.providers.clone())
        .flatten()
    }

    pub async fn warm_dictation_provider(self: &Arc<Self>) {
        let revision = self.dictation_provider_revision();
        let until = std::time::Instant::now() + DICTATION_PROVIDER_WARMTH;
        let token = {
            let mut warm = self.dictation_provider_warmth.lock().unwrap();
            if let Some(existing) = warm
                .as_mut()
                .filter(|warm| warm.revision == revision && warm.until > std::time::Instant::now())
            {
                existing.until = until;
                self.expire_dictation_warmth(until);
                return;
            }
            let token = Arc::new(());
            *warm = Some(DictationProviderWarmth {
                token: token.clone(),
                revision,
                until,
                providers: None,
            });
            token
        };
        self.expire_dictation_warmth(until);
        let preferences = self.get_preferences();
        let mode = crate::shared_types::effective_pipeline_mode(
            preferences.multimodal_pipeline_enabled,
            preferences.pipeline_mode,
        );
        let result = tokio::time::timeout(
            DICTATION_PROVIDER_WARMTH,
            self.resolve_dictation_providers(
                &preferences,
                DictationContextPurpose::Dictation,
                mode,
            ),
        )
        .await;
        let mut slot = self.dictation_provider_warmth.lock().unwrap();
        if slot
            .as_ref()
            .is_some_and(|warm| Arc::ptr_eq(&warm.token, &token))
        {
            match (result, self.dictation_provider_revision() == revision) {
                (Ok(Ok(providers)), true) => slot.as_mut().unwrap().providers = Some(providers),
                _ => {
                    slot.take();
                }
            }
        }
    }

    pub fn retain_dictation_warmth(self: &Arc<Self>) {
        let Some(until) = self
            .dictation_provider_warmth
            .lock()
            .unwrap()
            .as_mut()
            .and_then(|warm| {
                let now = std::time::Instant::now();
                if warm.until <= now || warm.revision != self.dictation_provider_revision() {
                    return None;
                }
                warm.until = now + DICTATION_PROVIDER_WARMTH;
                Some(warm.until)
            })
        else {
            return;
        };
        self.expire_dictation_warmth(until);
    }

    fn expire_dictation_warmth(self: &Arc<Self>, until: std::time::Instant) {
        let backend = Arc::downgrade(self);
        self.deps.task_spawner.spawn(Box::pin(async move {
            tokio::time::sleep_until(until.into()).await;
            if let Some(backend) = backend.upgrade() {
                let mut warm = backend.dictation_provider_warmth.lock().unwrap();
                if warm
                    .as_ref()
                    .is_some_and(|warm| warm.until <= std::time::Instant::now())
                {
                    warm.take();
                }
            }
        }));
    }
}

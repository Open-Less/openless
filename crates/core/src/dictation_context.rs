//! Immutable configuration captured for one dictation session.
//!
//! Hosts and provider adapters receive this snapshot instead of re-reading
//! mutable preferences while recording, transcribing, polishing or inserting.

use std::sync::Arc;

use crate::audio::AudioProcessingConfig;
use crate::shared_types::{
    ChineseScriptPreference, OutputLanguagePreference, PipelineMode, UserPreferences,
};
use crate::style_packs::{translation_effective, StylePack};
use crate::types::{DictationSession, PolishMode};
use crate::{InsertionSessionPolicy, PlatformProfile};

pub const ASR_PROMPT_CHAR_BUDGET: usize = 240;

pub(crate) struct DictationCapturePolicy<'a> {
    pub profile: &'a PlatformProfile,
    pub insertion: InsertionSessionPolicy,
    pub insertion_preferences: &'a UserPreferences,
}

impl<'a> DictationCapturePolicy<'a> {
    pub(crate) fn without_inserter(
        profile: &'a PlatformProfile,
        preferences: &'a UserPreferences,
    ) -> Self {
        Self {
            profile,
            insertion: InsertionSessionPolicy::default(),
            insertion_preferences: preferences,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DictationAudioSource {
    #[default]
    Microphone,
    External,
}

/// Output intent for the current capture.
///
/// Android starts a capture before the user has decided whether it is an
/// ordinary dictation or a quick note. The terminal gesture resolves the
/// `Undecided` value without losing the already captured audio.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DictationOutputTarget {
    #[default]
    ForegroundApp,
    /// Polished text delivered to a webhook without local history or audio retention.
    CloudNote,
    QuickNote,
    Undecided,
    /// Finish the current recording as a question without dictation insertion or polish.
    Qa,
    /// Keep a polished draft for explicit Voice Edit confirmation, without insertion or history.
    VoiceEdit,
    AskComposer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictationStartOptions {
    pub translation_requested: bool,
    pub skip_auto_style: bool,
    pub audio_source: DictationAudioSource,
    pub insert_text: bool,
    pub output_target: DictationOutputTarget,
    pub style_pack_id: Option<String>,
    pub front_app: Option<String>,
    pub cursor_context: Option<String>,
}

impl Default for DictationStartOptions {
    fn default() -> Self {
        Self {
            translation_requested: false,
            skip_auto_style: false,
            audio_source: DictationAudioSource::Microphone,
            insert_text: true,
            output_target: DictationOutputTarget::ForegroundApp,
            style_pack_id: None,
            front_app: None,
            cursor_context: None,
        }
    }
}

/// On release, gestures may select raw output or translation from the settings frozen at capture time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DictationStopOptions {
    pub translation_requested: Option<bool>,
    pub raw_requested: Option<bool>,
    /// `Some(true)` finishes the active capture as a quick note;
    /// `Some(false)` explicitly finishes it as ordinary dictation.
    /// `None` preserves the current target, resolving Android's undecided
    /// capture to ordinary dictation.
    pub quick_note: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderInvocation {
    /// Stable channel identifier used to read channel-scoped credentials.
    /// This is deliberately distinct from `provider_type`: users may configure
    /// multiple channels backed by the same provider protocol.
    pub provider_id: String,
    /// Protocol/implementation routing key such as `volcengine`, `deepseek`,
    /// or `openai-compatible`.
    pub provider_type: String,
    pub model: Option<String>,
    pub language: Option<String>,
    pub prompt: Option<String>,
    /// Upper bound on prior dictation history shared with this channel. None inherits the global setting.
    pub context_limit_minutes: Option<u32>,
    /// Optional native runtime selector frozen with the session (for example
    /// Foundry `auto`/`gpu`/`cpu`). Cloud providers normally leave it empty.
    pub runtime: Option<String>,
    /// Native model retention policy captured at session start.
    pub keep_loaded_secs: Option<u32>,
}

pub(crate) struct DictationProviderInvocations {
    pub asr: ProviderInvocation,
    pub llm: ProviderInvocation,
    pub omni: ProviderInvocation,
}

impl DictationProviderInvocations {
    pub(crate) fn new(
        asr: ProviderInvocation,
        llm: ProviderInvocation,
        omni: ProviderInvocation,
    ) -> Self {
        Self { asr, llm, omni }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictationPolishContext {
    pub mode: PolishMode,
    pub style_pack_id: String,
    pub style_pack_name: String,
    pub style_system_prompt: String,
    /// Frozen target metadata, composed only at request time; never part of Raw identity.
    pub input_scene_prefix: Option<String>,
    pub hotwords: Vec<String>,
    pub working_languages: Vec<String>,
    pub translation_target_language: String,
    pub translation_active: bool,
    pub edit_plan_input: bool,
    /// Self-contained auxiliary system prompt (bypass speech/selection kernels).
    pub direct_system_prompt: bool,
    /// Selected text uses its own prompt envelope, separate from voice transcripts.
    pub selection_input: bool,
    /// True only on turns where copied/screenshot materials are attached to the request.
    pub has_materials: bool,
    pub chinese_script_preference: ChineseScriptPreference,
    pub output_language_preference: OutputLanguagePreference,
    pub llm_thinking_enabled: bool,
    pub context_window_minutes: u32,
    /// Transcripts with at most this many non-whitespace characters skip
    /// polish (0 = off). See `DictationContext::skips_polish_for_short_text`.
    pub polish_skip_max_chars: u32,
    /// User-defined post-ASR policy, captured when the session starts.
    pub polish_strategy: crate::polish_strategy::PolishStrategyConfig,
    /// Request-only overrides selected by the strategy for this transcript.
    pub polish_request_overrides: Option<crate::polish_strategy::PolishRequestOverrides>,
    pub front_app: Option<String>,
    pub cursor_context: Option<String>,
    /// Newest-first turns captured when the session starts.
    pub prior_turns: Vec<PolishHistoryTurn>,
    /// Structured request-only text; never persisted or used as the transcript.
    pub document_context: Option<crate::host_document::CursorContext>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolishHistoryTurn {
    pub raw_text: String,
    pub polished_text: String,
}

pub use crate::settings::DictationInsertionContext;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingPlan {
    pub microphone_device_name: Option<String>,
    pub smart_microphone: crate::audio::SmartMicConfig,
    /// An empty device name selects the default monitor. `off` disables reference capture.
    pub aec_reference_device_name: String,
    /// The physical hotkey generation that owns a provisional capture, when
    /// this context is promoted from the native staging path.
    pub capture_generation: Option<u64>,
    pub feedback: crate::CaptureFeedback,
    pub low_latency: bool,
    /// Buffer the whole recording and start ASR only after the recorder stops.
    pub transcribe_after_stop: bool,
    /// Whether the Host may create an audio archive at all. QA/Selection Voice
    /// keep PCM in memory; successful-recording retention is a separate policy.
    pub archive_enabled: bool,
    pub archive_successful_recording: bool,
    /// Quick notes and undecided captures always require processed PCM.
    pub archive_processed: bool,
    /// Save audio before processing for comparison.
    pub archive_raw: bool,
    /// A quick-note or undecided Android capture must not silently continue
    /// without a disk archive when its path cannot be created.
    pub archive_required: bool,
    pub retention_days: u32,
    pub max_entries: Option<u32>,
    pub silence_after_ms: Option<u64>,
    pub audio_processing: AudioProcessingConfig,
}

#[derive(Clone)]
pub(crate) struct UsageRecorderHandle(Arc<crate::usage_ledger::UsageRecorder>);

impl UsageRecorderHandle {
    pub(crate) fn new(recorder: Arc<crate::usage_ledger::UsageRecorder>) -> Self {
        Self(recorder)
    }

    pub(crate) fn recorder(&self) -> &Arc<crate::usage_ledger::UsageRecorder> {
        &self.0
    }
}

impl std::fmt::Debug for UsageRecorderHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UsageRecorderHandle([local])")
    }
}

impl PartialEq for UsageRecorderHandle {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for UsageRecorderHandle {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictationContext {
    /// Frozen opt-in consumed only by desktop clipboard adapters.
    pub dictation_references_enabled: bool,
    /// Owned start-time alternatives. Later preference, routing and pack edits
    /// cannot change either side of the toggle or a submitted parallel segment.
    pub(crate) style_choices: DictationStyleChoices,
    pub(crate) background_input: Option<Arc<std::sync::OnceLock<crate::BackgroundInputContext>>>,
    pub(crate) document_permission: Option<crate::host_document::permission::DocumentPermit>,
    pub(crate) usage_recorder: Option<UsageRecorderHandle>,
    pub(crate) input_app: Option<crate::app_style_routing::InputApp>,
    pub(crate) front_app: crate::shared_types::FrontApp,
    /// Annotated built-in Raw prompt, captured before any later prompt changes.
    pub(crate) raw_passthrough_prompt: Option<String>,
    /// Frozen guidance applied only to the final ordinary dictation mode.
    pub(crate) expression_instructions: Option<String>,
    pub audio_source: DictationAudioSource,
    pub output_target: DictationOutputTarget,
    pub(crate) normal_archive_successful_recording: bool,
    pub recording: RecordingPlan,
    pub pipeline_mode: PipelineMode,
    pub correction_rules: Vec<crate::types::CorrectionRule>,
    /// Runtime-only commands, captured only for voice-started dictation.
    pub voice_activation: Option<crate::voice_activation::VoiceActivationTextPolicy>,
    pub asr: ProviderInvocation,
    /// Local model a failed cloud ASR call is retried with, frozen at session
    /// start (see local_asr_fallback()); None when the fallback doesn't apply.
    pub asr_fallback: Option<ProviderInvocation>,
    pub(crate) failover: crate::channel_failover::Plan,
    pub llm: ProviderInvocation,
    /// Raw may start without an LLM. If translation is requested at stop,
    /// preserve the start-time resolution failure instead of using a disabled
    /// channel or silently selecting a newly configured provider.
    pub deferred_llm_error: Option<crate::errors::BackendError>,
    /// Preserve the selected polish style while plain dictation temporarily
    /// uses Raw because its LLM channel is not configured. The capture can be
    /// retargeted to a destination that still requires polish before stopping.
    pub(crate) unconfigured_llm_raw: Option<(PolishMode, String)>,
    pub omni: ProviderInvocation,
    pub polish: DictationPolishContext,
    pub insertion: DictationInsertionContext,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum DictationStyleSelection {
    #[default]
    Automatic,
    SkipAuto,
    StylePack {
        #[serde(rename = "stylePackId")]
        style_pack_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DictationStyleChoices {
    pub automatic: StylePack,
    pub polish: StylePack,
    pub available: Vec<StylePack>,
    pub automatic_prior_turns: Vec<PolishHistoryTurn>,
    pub selection: DictationStyleSelection,
}

impl Default for DictationContext {
    fn default() -> Self {
        let preferences = UserPreferences::default();
        let style_pack = crate::style_packs::builtin_style_pack_for_mode(preferences.default_mode);
        Self::capture(
            &preferences,
            &style_pack,
            DictationProviderInvocations::new(
                ProviderInvocation::for_provider(preferences.active_asr_provider.clone()),
                ProviderInvocation::for_provider(preferences.active_llm_provider.clone()),
                ProviderInvocation::for_provider(preferences.active_omni_provider.clone()),
            ),
            Vec::new(),
            Vec::new(),
            &DictationStartOptions::default(),
            &PlatformProfile::portable(),
        )
    }
}

impl DictationContext {
    pub(crate) fn attach_usage_recorder(
        &mut self,
        recorder: Arc<crate::usage_ledger::UsageRecorder>,
    ) {
        self.usage_recorder = Some(UsageRecorderHandle::new(recorder));
    }

    pub(crate) fn usage_recorder(&self) -> Option<Arc<crate::usage_ledger::UsageRecorder>> {
        self.usage_recorder
            .as_ref()
            .map(|handle| Arc::clone(handle.recorder()))
    }

    pub(crate) fn captured_front_app(&self) -> crate::shared_types::FrontApp {
        if let Some(app) = &self.input_app {
            return crate::shared_types::FrontApp {
                name: Some(app.name.clone()),
                bundle_id: app.macos_bundle_id().map(str::to_owned),
            };
        }
        self.front_app.clone()
    }

    pub(crate) fn capture(
        preferences: &UserPreferences,
        style_pack: &StylePack,
        providers: DictationProviderInvocations,
        hotwords: Vec<String>,
        recent_history: Vec<DictationSession>,
        options: &DictationStartOptions,
        profile: &PlatformProfile,
    ) -> Self {
        Self::capture_with_policy(
            preferences,
            style_pack,
            providers,
            hotwords,
            recent_history,
            options,
            DictationCapturePolicy::without_inserter(profile, preferences),
        )
    }

    pub(crate) fn capture_with_policy(
        preferences: &UserPreferences,
        style_pack: &StylePack,
        providers: DictationProviderInvocations,
        hotwords: Vec<String>,
        recent_history: Vec<DictationSession>,
        options: &DictationStartOptions,
        policy: DictationCapturePolicy<'_>,
    ) -> Self {
        let DictationCapturePolicy {
            profile,
            insertion,
            insertion_preferences,
        } = policy;
        let DictationProviderInvocations {
            mut asr,
            mut llm,
            omni,
        } = providers;
        let hotwords = normalize_hotwords(hotwords);
        let translation_target_language =
            preferences.translation_target_language.trim().to_string();
        let translation_active = translation_effective(
            options.translation_requested,
            &translation_target_language,
            &preferences.working_languages,
        );
        apply_local_asr_preferences(preferences, &mut asr);
        asr.prompt = build_asr_prompt(&hotwords);
        if llm.model.is_none() {
            llm.model = style_pack
                .recommended_model
                .clone()
                .and_then(non_blank_owned);
        }
        let context_window_minutes = llm.history_window(preferences.polish_context_window_minutes);
        let prior_turns = if context_window_minutes > 0 {
            eligible_polish_context_turns(recent_history, &style_pack.id, translation_active)
        } else {
            Vec::new()
        };
        let asr_fallback = local_asr_fallback(preferences, &asr, profile.supports_sherpa_fallback);
        // Before separate archive options existed, the master switch saved processed audio.
        let debug_both_off =
            !preferences.debug_archive_processed && !preferences.debug_archive_raw;
        let debug_keep_processed =
            preferences.record_audio_for_debug && (preferences.debug_archive_processed || debug_both_off);
        let debug_keep_raw = preferences.record_audio_for_debug && preferences.debug_archive_raw;
        let automatic_prior_turns = prior_turns.clone();
        Self {
            style_choices: DictationStyleChoices {
                automatic: style_pack.clone(),
                polish: style_pack.clone(),
                available: vec![style_pack.clone()],
                automatic_prior_turns,
                selection: DictationStyleSelection::Automatic,
            },
            input_app: None,
            front_app: crate::shared_types::split_front_app_opt_with_profile(
                options.front_app.as_deref(),
                profile,
            ),
            audio_source: options.audio_source,
            output_target: options.output_target,
            dictation_references_enabled: preferences.dictation_references_enabled,
            normal_archive_successful_recording: preferences.record_audio_for_debug,
            recording: RecordingPlan {
                microphone_device_name: non_blank(&preferences.microphone_device_name),
                smart_microphone: crate::audio::SmartMicConfig {
                    enabled: preferences.smart_microphone_enabled,
                    excluded_devices: preferences.smart_microphone_excluded_devices.clone(),
                },
                aec_reference_device_name: preferences.aec_reference_device_name.clone(),
                capture_generation: None,
                low_latency: preferences.low_latency_dictation_enabled,
                feedback: if options.audio_source == DictationAudioSource::Microphone {
                    crate::CaptureFeedback::microphone(
                        preferences.audio_cue_on_record,
                        preferences.mute_during_recording,
                    )
                } else {
                    crate::CaptureFeedback::default()
                },
                // TextStream is explicitly a live ASR module; do not let an old
                // batch-mode preference silently buffer its entire recording.
                transcribe_after_stop: preferences.stable_transcription_enabled
                    && asr.provider_type != "experimental-textstream",
                archive_enabled: options.output_target != DictationOutputTarget::AskComposer,
                archive_successful_recording: matches!(
                    options.output_target,
                    DictationOutputTarget::QuickNote | DictationOutputTarget::Undecided
                ) || debug_keep_processed
                    || debug_keep_raw,
                // Functional scratch audio must match the canonical PCM sent to ASR.
                // Explicit raw-debug retention keeps its independently chosen source.
                archive_processed: matches!(
                    options.output_target,
                    DictationOutputTarget::QuickNote | DictationOutputTarget::Undecided
                ) || debug_keep_processed
                    || !debug_keep_raw,
                archive_raw: debug_keep_raw,
                archive_required: matches!(
                    options.output_target,
                    DictationOutputTarget::QuickNote | DictationOutputTarget::Undecided
                ),
                retention_days: preferences.history_retention_days,
                // Recordings and transcript history have independent caps in
                // the UI; only the age limit is shared with history.
                max_entries: preferences.audio_recording_max_entries,
                silence_after_ms: (preferences.silence_auto_stop_enabled
                    && preferences.hotkey.mode == crate::shared_types::HotkeyMode::Toggle)
                    .then(|| (preferences.silence_auto_stop_seconds * 1_000.0).round() as u64),
                audio_processing: AudioProcessingConfig {
                    enhancement_enabled: preferences.audio_enhancement_enabled,
                    echo_cancellation_enabled: preferences.echo_cancellation_enabled,
                    dsp: preferences.audio_dsp,
                },
            },
            pipeline_mode: crate::shared_types::effective_pipeline_mode(
                preferences.multimodal_pipeline_enabled,
                preferences.pipeline_mode,
            ),
            correction_rules: Vec::new(),
            voice_activation: None,
            asr,
            asr_fallback,
            failover: Default::default(),
            llm,
            deferred_llm_error: None,
            unconfigured_llm_raw: None,
            raw_passthrough_prompt: None,
            expression_instructions: None,
            background_input: None,
            document_permission: None,
            usage_recorder: None,
            omni,
            polish: DictationPolishContext {
                document_context: None,
                input_scene_prefix: None,
                mode: style_pack.base_mode,
                style_pack_id: style_pack.id.clone(),
                style_pack_name: style_pack.name.clone(),
                style_system_prompt: crate::style_packs::dictation_style_prompt(style_pack),
                hotwords,
                working_languages: preferences.working_languages.clone(),
                translation_target_language,
                translation_active,
                edit_plan_input: false,
                direct_system_prompt: false,
                selection_input: false,
                has_materials: false,
                chinese_script_preference: preferences.chinese_script_preference,
                output_language_preference: preferences.output_language_preference,
                llm_thinking_enabled: preferences.llm_thinking_enabled,
                context_window_minutes,
                polish_skip_max_chars: preferences.polish_skip_max_chars,
                polish_strategy: crate::polish_strategy::PolishStrategyConfig {
                    enabled: preferences.polish_strategy_enabled,
                    script: preferences.polish_strategy_script.clone(),
                },
                polish_request_overrides: None,
                front_app: options.front_app.clone().and_then(non_blank_owned),
                cursor_context: options.cursor_context.clone().and_then(non_blank_owned),
                prior_turns,
            },
            insertion: DictationInsertionContext::from_preferences(
                preferences,
                insertion_preferences,
                options,
                insertion,
            ),
        }
    }

    pub fn with_capture_generation(&self, generation: Option<u64>) -> Self {
        let mut next = self.clone();
        next.recording.capture_generation = generation;
        next
    }

    pub(crate) fn with_style_selection(
        &self,
        selection: DictationStyleSelection,
    ) -> Result<Self, crate::BackendError> {
        let pack = match &selection {
            DictationStyleSelection::Automatic => &self.style_choices.automatic,
            DictationStyleSelection::SkipAuto => &self.style_choices.polish,
            DictationStyleSelection::StylePack { style_pack_id } => self.style_choices.available
                .iter().find(|pack| pack.id == *style_pack_id && pack.enabled)
                .ok_or_else(|| crate::BackendError::new(crate::BackendErrorCode::InvalidArgument,
                    "style is not available in this recording"))?,
        };
        let mut updated = self.clone();
        updated.style_choices.selection = selection;
        updated.polish.mode = pack.base_mode;
        updated.polish.style_pack_id = pack.id.clone();
        updated.polish.style_pack_name = pack.name.clone();
        updated.polish.style_system_prompt = crate::style_packs::dictation_style_prompt(pack);
        // History turns belong to the original style. Never feed them into
        // a newly selected style or re-read mutable history mid-recording.
        updated.polish.prior_turns = if pack.id == self.style_choices.automatic.id {
            self.style_choices.automatic_prior_turns.clone()
        } else { Vec::new() };
        if updated.unconfigured_llm_raw.is_some() {
            updated.unconfigured_llm_raw = Some((updated.polish.mode, updated.polish.style_system_prompt.clone()));
        }
        updated.restore_or_apply_unconfigured_llm_raw();
        Ok(updated)
    }

    pub fn with_output_target(&self, target: DictationOutputTarget) -> Self {
        let mut next = self.clone();
        next.output_target = target;
        let normal_archive_processed = self.normal_archive_successful_recording
            && (self.recording.archive_processed || !self.recording.archive_raw);
        let normal_archive_raw =
            self.normal_archive_successful_recording && self.recording.archive_raw;
        match target {
            DictationOutputTarget::CloudNote => {
                next.insertion.enabled = false;
                next.insertion.streaming = false;
                next.recording.archive_successful_recording = false;
                next.recording.archive_processed = false;
                next.recording.archive_raw = false;
                next.recording.archive_required = false;
            }
            DictationOutputTarget::Qa => {
                next.polish.translation_active = false;
                next.insertion.enabled = false;
                next.insertion.streaming = false;
                next.recording.archive_successful_recording =
                    self.normal_archive_successful_recording;
                next.recording.archive_processed = normal_archive_processed;
                next.recording.archive_raw = normal_archive_raw;
                next.recording.archive_required = false;
            }
            DictationOutputTarget::VoiceEdit => {
                next.insertion.enabled = false;
                next.insertion.streaming = false;
                next.recording.archive_successful_recording =
                    self.normal_archive_successful_recording;
                next.recording.archive_processed = normal_archive_processed;
                next.recording.archive_raw = normal_archive_raw;
                next.recording.archive_required = false;
            }
            DictationOutputTarget::AskComposer => {
                next.insertion.enabled = false;
                next.insertion.streaming = false;
                next.recording.archive_enabled = false;
                next.recording.archive_successful_recording = false;
                next.recording.archive_processed = false;
                next.recording.archive_raw = false;
                next.recording.archive_required = false;
            }
            DictationOutputTarget::QuickNote => {
                next.insertion.enabled = false;
                next.insertion.streaming = false;
                next.recording.archive_successful_recording = true;
                next.recording.archive_processed = true;
                next.recording.archive_required = true;
            }
            DictationOutputTarget::ForegroundApp => {
                if self.output_target == DictationOutputTarget::Undecided {
                    next.insertion.enabled = true;
                    next.insertion.streaming = false;
                }
                next.recording.archive_successful_recording =
                    next.normal_archive_successful_recording();
                next.recording.archive_processed = normal_archive_processed;
                next.recording.archive_raw = normal_archive_raw;
                next.recording.archive_required = false;
            }
            DictationOutputTarget::Undecided => {
                next.insertion.enabled = true;
                next.insertion.streaming = false;
                next.recording.archive_successful_recording = true;
                next.recording.archive_processed = true;
                next.recording.archive_required = true;
            }
        }
        next.restore_or_apply_unconfigured_llm_raw();
        next
    }

    fn normal_archive_successful_recording(&self) -> bool {
        self.normal_archive_successful_recording
    }

    pub(crate) fn with_expression_instructions(mut self, instructions: String) -> Self {
        self.expression_instructions = Some(instructions);
        self.restore_or_apply_unconfigured_llm_raw();
        self
    }

    pub fn apply_session_translation_target(
        &mut self,
        target: String,
        translation_requested: bool,
    ) {
        let was_active = self.polish.translation_active;
        self.polish.translation_target_language = target;
        self.polish.translation_active = translation_effective(
            translation_requested,
            &self.polish.translation_target_language,
            &self.polish.working_languages,
        );
        if self.polish.translation_active != was_active {
            // Re-sync expression instructions and unconfigured-LLM downgrade state,
            // and drop prior turns captured under the opposite translation mode.
            self.polish.prior_turns.clear();
            self.style_choices.automatic_prior_turns.clear();
        }
        self.restore_or_apply_unconfigured_llm_raw();
    }

    fn restore_or_apply_unconfigured_llm_raw(&mut self) {
        let unconfigured_raw = self.unconfigured_llm_raw.is_some()
            && self.is_plain_dictation_output() && !self.polish.translation_active;
        if let Some((mode, prompt)) = self.unconfigured_llm_raw.clone() {
            if unconfigured_raw {
                self.polish.mode = PolishMode::Raw;
                self.polish.style_system_prompt =
                    crate::style_packs::default_style_system_prompt_for_mode(PolishMode::Raw);
            } else {
                self.polish.mode = mode;
                self.polish.style_system_prompt = prompt;
            }
        }
        if let Some(instructions) = &self.expression_instructions {
            if self.polish.translation_active {
                if let Some(base) = self.polish.style_system_prompt.strip_suffix(instructions) {
                    self.polish.style_system_prompt = base.to_owned();
                }
            } else if !unconfigured_raw
                // Guidance may refine an existing polish task, never create one for canonical Raw.
                && self.uses_llm_polisher()
                && !self.polish.style_system_prompt.ends_with(instructions)
            {
                self.polish.style_system_prompt.push_str(instructions);
            }
        }
    }

    pub fn effective_polish_prompts(&self, raw_text: &str) -> (String, String) {
        let prompt = self.compile_polish(raw_text, true);
        (prompt.system, prompt.user)
    }

    pub(crate) fn compile_polish(
        &self,
        raw_text: &str,
        include_history: bool,
    ) -> crate::CompiledPrompt {
        let cursor_context = self.request_cursor_context();
        let input_kind = if self.polish.edit_plan_input {
            crate::prompt_compose::PromptInputKind::EditPlan
        } else if self.polish.direct_system_prompt {
            crate::prompt_compose::PromptInputKind::DirectSystem
        } else if self.polish.selection_input {
            crate::prompt_compose::PromptInputKind::SelectedText
        } else {
            crate::prompt_compose::PromptInputKind::SpeechTranscript
        };
        let foreground_scene = self.output_target == DictationOutputTarget::ForegroundApp
            && !self.polish.selection_input;
        let scene = foreground_scene.then(|| self.input_scene()).flatten();
        let input_scene = scene.as_deref();
        let front_app = if foreground_scene && input_scene.is_none() {
            self.polish.front_app.as_deref()
        } else {
            None
        };
        // The compiler never emits history alongside a document, a selection
        // or an EditPlan. Avoid serializing the same cursor a second time and
        // cloning every historical transcript for two small fallback hints.
        let parsed_cursor = (input_kind
            == crate::prompt_compose::PromptInputKind::SpeechTranscript)
            .then(|| {
                cursor_context
                    .as_deref()
                    .and_then(crate::prompts::parse_cursor_context)
            })
            .flatten();
        let window = self.polish.context_window_minutes;
        let recent_polished = if include_history
            && input_kind == crate::prompt_compose::PromptInputKind::SpeechTranscript
            && window > 0
            && self.llm.history_window(window) >= window
            && parsed_cursor.is_none()
        {
            self.polish
                .prior_turns
                .iter()
                .map(|turn| turn.polished_text.trim())
                .filter(|turn| !turn.is_empty())
                .take(crate::prompt_compose::MAX_RECENT_TURNS)
                .map(|turn| {
                    crate::prompt_compose::clip_tail_chars(
                        turn,
                        crate::prompt_compose::MAX_RECENT_CHARS,
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        let translation_target = self
            .polish
            .translation_active
            .then_some(self.polish.translation_target_language.as_str());
        crate::prompt_compose::compile_with_cursor(
            &crate::prompt_compose::PromptCompileRequest {
                input_kind,
                input_text: raw_text,
                style_system_prompt: &self.polish.style_system_prompt,
                hotwords: &self.polish.hotwords,
                working_languages: &self.polish.working_languages,
                chinese_script_preference: self.polish.chinese_script_preference,
                output_language_preference: self.polish.output_language_preference,
                front_app,
                input_scene,
                cursor_context: cursor_context.as_deref(),
                recent_polished_turns: &recent_polished,
                expression_instructions: None,
                has_materials: self.polish.has_materials,
                translation_target_language: translation_target,
            },
            parsed_cursor,
        )
    }

    pub(crate) fn effective_omni_prompts(&self, has_materials: bool) -> (String, String) {
        let cursor_context = self.request_cursor_context();
        let foreground_scene = self.output_target == DictationOutputTarget::ForegroundApp
            && !self.polish.selection_input;
        let scene = foreground_scene.then(|| self.input_scene()).flatten();
        let input_scene = scene.as_deref();
        let front_app = if foreground_scene && input_scene.is_none() {
            self.polish.front_app.as_deref()
        } else {
            None
        };
        let translation_target = self
            .polish
            .translation_active
            .then_some(self.polish.translation_target_language.as_str());
        let compiled = crate::prompt_compose::compile_dictation_prompt(
            &crate::prompt_compose::PromptCompileRequest {
                input_kind: crate::prompt_compose::PromptInputKind::AudioStream,
                input_text: "",
                style_system_prompt: &self.polish.style_system_prompt,
                hotwords: &self.polish.hotwords,
                working_languages: &self.polish.working_languages,
                chinese_script_preference: self.polish.chinese_script_preference,
                output_language_preference: self.polish.output_language_preference,
                front_app,
                input_scene,
                cursor_context: cursor_context.as_deref(),
                recent_polished_turns: &[],
                expression_instructions: None,
                has_materials: self.polish.has_materials || has_materials,
                translation_target_language: translation_target,
            },
        );
        (compiled.system, compiled.user)
    }

    fn input_scene(&self) -> Option<std::borrow::Cow<'_, str>> {
        let prefix = self.polish.input_scene_prefix.as_deref()?;
        if self
            .document_permission
            .as_ref()
            .is_some_and(|permit| permit.is_valid())
        {
            if let Some((_, Some(location))) =
                self.background_input.as_ref().and_then(|slot| slot.get())
            {
                let suffix = crate::app_style_routing::input_scene_prefix(
                    None,
                    None,
                    None,
                    None,
                    Some(location),
                );
                if !suffix.is_empty() {
                    return Some(
                        format!(
                            "{prefix}{}{suffix}",
                            if prefix.is_empty() { "" } else { "｜" }
                        )
                        .into(),
                    );
                }
            }
        }
        Some(prefix.into())
    }

    pub(crate) fn request_cursor_context(&self) -> Option<String> {
        if self.document_permission.as_ref().is_some_and(|permit| !permit.is_valid()) {
            return None;
        }
        self.polish.document_context.as_ref()
            .or_else(|| self.background_input.as_ref()?.get()?.0.as_ref())
            .filter(|context| !context.is_empty())
            .map(crate::host_document::CursorContext::request_input)
            .or_else(|| self.polish.cursor_context.clone())
    }

    /// True when the live cursor has non-empty trailing text (`after`), meaning
    /// the user is inserting in the middle/start of existing text rather than
    /// appending sequentially after the last dictation turn.
    pub(crate) fn has_trailing_cursor_text(&self) -> bool {
        let Some(wire) = self.request_cursor_context() else {
            return false;
        };
        if let Some(ctx) = crate::host_document::CursorContext::from_request_input(&wire) {
            return !ctx.after.trim().is_empty();
        }
        wire.split_once(crate::prompts::CURSOR_MARKER)
            .is_some_and(|(_, after)| !after.trim().is_empty())
    }

    /// Omit stale pre-edit `prior_turns` during mid-document insertions when
    /// live `<cursor_context>` already provides `before`/`after`, or when the
    /// configured context window is disabled (`0`).
    pub(crate) fn active_prior_turns(&self) -> &[PolishHistoryTurn] {
        // On failover, the previous channel's turn list is not a valid time-bounded
        // snapshot for a stricter receiver. Never send it to a narrower channel.
        let window = self.polish.context_window_minutes;
        if window == 0
            || self.llm.history_window(window) < window
            || self.has_trailing_cursor_text()
        {
            &[]
        } else {
            &self.polish.prior_turns
        }
    }

    pub(crate) fn discard_invalid_document_context(&mut self) {
        if self.document_permission.as_ref().is_some_and(|permit| !permit.is_valid()) {
            self.background_input = None;
            self.polish.document_context = None;
            self.polish.cursor_context = None;
        }
    }

    pub(crate) fn document_request_permit(
        &self,
    ) -> Option<crate::host_document::permission::DocumentPermit> {
        // The optional snapshot can become ready between permit acquisition
        // and prompt construction. Guard the request from the outset.
        let has_data = self.background_input.is_some()
            || self
                .polish
                .document_context
                .as_ref()
                .is_some_and(|context| !context.is_empty())
            || self
                .polish
                .cursor_context
                .as_ref()
                .is_some_and(|text| !text.trim().is_empty());
        self.document_permission
            .as_ref()
            .filter(|permit| has_data && permit.is_valid())
            .cloned()
    }

    /// Build the exact static system prompt captured for this session.
    pub fn effective_polish_system_prompt(&self) -> String {
        self.effective_polish_prompts("").0
    }

    /// Match the legacy dictation rule: the untouched built-in Raw style is a
    /// true passthrough and must not require an LLM channel or open an LLM request.
    /// A custom Raw prompt and every translation request still use the
    /// polisher.
    pub fn uses_llm_polisher(&self) -> bool {
        self.output_target != DictationOutputTarget::Qa
            && (self.polish.translation_active
                || crate::style_packs::requires_llm(
                    self.polish.mode,
                    &self.polish.style_system_prompt,
                    self.raw_passthrough_prompt.as_deref(),
                ))
    }

    /// Plain dictation whose polished text is simply inserted or saved. Voice Edit
    /// needs the LLM's draft, Cloud Note delivers polished output, and Q&A never
    /// polishes; those keep their existing LLM semantics (issue #1032).
    pub(crate) fn is_plain_dictation_output(&self) -> bool {
        matches!(
            self.output_target,
            DictationOutputTarget::ForegroundApp
                | DictationOutputTarget::QuickNote
                | DictationOutputTarget::Undecided
        ) && !self.polish.edit_plan_input
            && !self.polish.selection_input
    }

    /// Issue #1032: a short transcript (at most `polish_skip_max_chars`
    /// non-whitespace characters) is inserted as raw ASR text without an LLM
    /// call. Translation is never skipped because its output language differs
    /// from the transcript. A threshold of 0 disables the rule.
    pub fn skips_polish_for_short_text(&self, transcript: &str) -> bool {
        if self.polish.polish_skip_max_chars == 0
            || self.polish.translation_active
            || !self.is_plain_dictation_output()
        {
            return false;
        }
        let chars = transcript.chars().filter(|c| !c.is_whitespace()).count();
        chars <= self.polish.polish_skip_max_chars as usize
    }

    pub(crate) fn with_translation_requested(&self, requested: bool) -> Self {
        let mut updated = self.clone();
        updated.polish.translation_active = translation_effective(
            requested,
            &updated.polish.translation_target_language,
            &updated.polish.working_languages,
        );
        updated.restore_or_apply_unconfigured_llm_raw();
        updated
    }

    /// Mark this session as using Raw only because its LLM channel is not
    /// configured. Keep the original style so a later destination change can
    /// restore the polish path.
    pub(crate) fn with_unconfigured_llm_raw(&self) -> Self {
        let mut updated = self.clone();
        if updated.unconfigured_llm_raw.is_none() {
            updated.unconfigured_llm_raw = Some((
                updated.polish.mode,
                updated.polish.style_system_prompt.clone(),
            ));
        }
        updated.restore_or_apply_unconfigured_llm_raw();
        updated
    }

    /// Use the exact built-in raw prompt so the polisher can bypass the model.
    pub(crate) fn with_raw_requested(&self, requested: bool) -> Self {
        if !requested {
            return self.clone();
        }
        let mut updated = self.clone();
        updated.polish.mode = PolishMode::Raw;
        updated.polish.style_system_prompt =
            crate::style_packs::default_style_system_prompt_for_mode(PolishMode::Raw);
        updated
    }
}

impl ProviderInvocation {
    pub(crate) fn history_window(&self, global: u32) -> u32 {
        self.context_limit_minutes
            .map_or(global, |minutes| minutes.min(global))
    }

    pub fn new(provider_id: impl Into<String>, provider_type: impl Into<String>) -> Self {
        Self {
            provider_id: provider_id.into(),
            provider_type: provider_type.into(),
            context_limit_minutes: None,
            model: None,
            language: None,
            prompt: None,
            runtime: None,
            keep_loaded_secs: None,
        }
    }

    pub fn for_provider(provider_id: impl Into<String>) -> Self {
        let provider_id = provider_id.into();
        Self::new(provider_id.clone(), provider_id)
    }
}

pub fn build_asr_prompt(phrases: &[String]) -> Option<String> {
    let included = asr_prompt_phrases(phrases);
    (!included.is_empty()).then(|| format!("{}.", included.join(", ")))
}

pub(crate) fn asr_prompt_phrases(phrases: &[String]) -> Vec<&str> {
    let mut included = Vec::new();
    let mut used_chars = 0_usize;
    for phrase in phrases {
        let phrase = phrase.trim();
        if phrase.is_empty() {
            continue;
        }
        let added = phrase.chars().count() + usize::from(!included.is_empty()) * 2;
        if used_chars + added + 1 > ASR_PROMPT_CHAR_BUDGET {
            continue;
        }
        included.push(phrase);
        used_chars += added;
    }
    included
}

/// Keep only recent successful turns from the same style pack. The input and
/// output are newest-first so providers can reverse them when building chat
/// messages.
pub fn eligible_polish_context_turns(
    sessions: Vec<DictationSession>,
    active_style_pack_id: &str,
    current_translation_active: bool,
) -> Vec<PolishHistoryTurn> {
    const MAX_POLISH_CONTEXT_TURNS: usize = 2;

    sessions
        .into_iter()
        .filter(|session| session.error_code.is_none() && !session.final_text.trim().is_empty())
        .filter(|session| session.style_pack_id.as_deref() == Some(active_style_pack_id))
        .filter_map(|session| {
            let polished_text = if session.translation_active && !current_translation_active {
                session
                    .polish_source
                    .filter(|source| !source.trim().is_empty())?
            } else {
                session.final_text
            };
            Some(PolishHistoryTurn {
                raw_text: session.raw_transcript,
                polished_text,
            })
        })
        .take(MAX_POLISH_CONTEXT_TURNS)
        .collect()
}

pub(crate) use openless_domain::channel::is_on_device_asr as is_local_asr_provider;

/// The sherpa-onnx model a failed cloud ASR call falls back to: only when the
/// user enabled it, this host supports Sherpa, the session uses one of the
/// shared cloud providers (a local provider has nothing to fall back to) and a
/// model is selected. Built from the same preferences a manual switch to the
/// local model would use; whether the model is actually installed is left to
/// the native engine, which refuses to start without it.
pub(crate) fn local_asr_fallback(
    preferences: &UserPreferences,
    asr: &ProviderInvocation,
    supports_sherpa_fallback: bool,
) -> Option<ProviderInvocation> {
    if preferences.pipeline_mode == PipelineMode::Deepseek
        || !preferences.local_asr_fallback_enabled
        || !supports_sherpa_fallback
        || !openless_domain::channel::SHARED_CLOUD_ASR_PROVIDER_TYPES
            .contains(&asr.provider_type.as_str())
    {
        return None;
    }
    let provider = crate::local_asr_catalog::LocalAsrRuntime::SherpaOnnx.provider_id();
    let mut invocation = ProviderInvocation::new(provider, provider);
    invocation.model = Some(non_blank(&preferences.sherpa_onnx_model)?);
    invocation.language = non_blank(&preferences.sherpa_onnx_language_hint);
    invocation.keep_loaded_secs = Some(preferences.sherpa_onnx_keep_loaded_secs);
    invocation.prompt = asr.prompt.clone();
    Some(invocation)
}

/// Fills in what the user picked for a local engine (model, language, runtime
/// source, keep-loaded time) wherever the invocation leaves it unset. A no-op
/// for cloud providers, whose model comes from the channel itself.
pub(crate) fn apply_local_asr_preferences(
    preferences: &UserPreferences,
    asr: &mut ProviderInvocation,
) {
    let (fallback_asr_model, fallback_asr_language) =
        selected_asr_details(preferences, &asr.provider_type);
    if asr.model.is_none() {
        asr.model = fallback_asr_model;
    }
    if asr.language.is_none() {
        asr.language = fallback_asr_language;
    }
    if matches!(
        asr.provider_type.as_str(),
        "foundry-local" | "foundry-whisper" | "foundry-local-whisper"
    ) {
        if asr.runtime.is_none() {
            asr.runtime = non_blank(&preferences.foundry_local_runtime_source);
        }
        if asr.keep_loaded_secs.is_none() {
            asr.keep_loaded_secs = Some(preferences.foundry_local_asr_keep_loaded_secs);
        }
    } else if matches!(
        asr.provider_type.as_str(),
        "sherpa-onnx" | "sherpa-onnx-local"
    ) {
        if asr.keep_loaded_secs.is_none() {
            asr.keep_loaded_secs = Some(preferences.sherpa_onnx_keep_loaded_secs);
        }
    } else if matches!(
        asr.provider_type.as_str(),
        "local-qwen3" | "local-qwen3-mlx" | "local-qwen3-c" | "local-whisper" | "apple-whisper"
    ) && asr.keep_loaded_secs.is_none()
    {
        asr.keep_loaded_secs = Some(preferences.local_asr_keep_loaded_secs);
    }
}

fn selected_asr_details(
    preferences: &UserPreferences,
    provider: &str,
) -> (Option<String>, Option<String>) {
    match provider {
        "local-qwen3" | "local-qwen3-mlx" | "local-qwen3-c" => {
            (non_blank(&preferences.local_asr_active_model), None)
        }
        "local-whisper" | "apple-whisper" => {
            (non_blank(&preferences.local_whisper_active_model), None)
        }
        "foundry-local" | "foundry-whisper" | "foundry-local-whisper" => (
            non_blank(&preferences.foundry_local_asr_model),
            non_blank(&preferences.foundry_local_asr_language_hint),
        ),
        "sherpa-onnx" | "sherpa-onnx-local" => (
            non_blank(&preferences.sherpa_onnx_model),
            non_blank(&preferences.sherpa_onnx_language_hint),
        ),
        _ => (None, None),
    }
}

fn normalize_hotwords(hotwords: Vec<String>) -> Vec<String> {
    let mut normalized = Vec::new();
    for hotword in hotwords {
        let hotword = hotword.trim();
        if !hotword.is_empty() && !normalized.iter().any(|current| current == hotword) {
            normalized.push(hotword.to_string());
        }
    }
    normalized
}

fn non_blank(value: &str) -> Option<String> {
    non_blank_owned(value.to_string())
}

fn non_blank_owned(value: String) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host_profiles::HostProfiles;
    use crate::style_packs::builtin_style_pack_for_mode;

    fn fallback_preferences() -> UserPreferences {
        UserPreferences {
            local_asr_fallback_enabled: true,
            sherpa_onnx_model: "sense-voice-small-zh".into(),
            sherpa_onnx_language_hint: "zh".into(),
            sherpa_onnx_keep_loaded_secs: 300,
            ..UserPreferences::default()
        }
    }

    fn cloud_asr() -> ProviderInvocation {
        let cloud = openless_domain::channel::SHARED_CLOUD_ASR_PROVIDER_TYPES[0];
        let mut asr = ProviderInvocation::new("my-cloud-channel", cloud);
        asr.prompt = Some("OpenLess.".into());
        asr
    }

    #[test]
    fn frozen_scene_does_not_change_raw_identity_or_internal_note_prompts() {
        let mut context = DictationContext::default();
        context.polish.mode = PolishMode::Raw;
        context.polish.style_system_prompt = crate::style_packs::default_style_system_prompt_for_mode(PolishMode::Raw);
        let canonical = context.polish.style_system_prompt.clone();
        context.polish.input_scene_prefix = Some("应用：Frozen target".into());
        assert!(!context.uses_llm_polisher());
        assert_eq!(context.polish.style_system_prompt, canonical);
        let (fg_sys, fg_user) = context.effective_polish_prompts("hello");
        assert!(!fg_sys.contains("Frozen target"), "volatile scene must stay out of static system prompt");
        assert!(fg_user.contains("<scene>应用：Frozen target</scene>"));
        for target in [DictationOutputTarget::QuickNote, DictationOutputTarget::CloudNote, DictationOutputTarget::VoiceEdit] {
            let internal = context.with_output_target(target);
            let (int_sys, int_user) = internal.effective_polish_prompts("hello");
            assert_eq!(int_sys, fg_sys);
            assert!(!int_user.contains("Frozen target"));
            assert_eq!(internal.polish.style_system_prompt, canonical);
        }
    }

    #[test]
    fn local_fallback_uses_the_selected_sherpa_model_and_its_settings() {
        let fallback = local_asr_fallback(&fallback_preferences(), &cloud_asr(), true).unwrap();
        assert_eq!(fallback.provider_type, "sherpa-onnx-local");
        assert_eq!(fallback.provider_id, "sherpa-onnx-local");
        assert_eq!(fallback.model.as_deref(), Some("sense-voice-small-zh"));
        assert_eq!(fallback.language.as_deref(), Some("zh"));
        assert_eq!(fallback.keep_loaded_secs, Some(300));
        // Hotwords carry over from the session's ASR prompt.
        assert_eq!(fallback.prompt.as_deref(), Some("OpenLess."));
    }

    #[test]
    fn mobile_cloud_standby_depends_on_sherpa_availability() {
        let standalone = crate::PlatformCapabilities {
            platform: "android".into(),
            supports_in_app_dictation: true,
            ..Default::default()
        };
        let prefs = fallback_preferences();
        for (profile, advertised_local, sherpa) in [
            (
                HostProfiles::android(true).with_capabilities(standalone.clone()),
                false,
                true,
            ),
            (
                HostProfiles::android(false).with_capabilities(standalone),
                false,
                false,
            ),
            (HostProfiles::ios(), true, false),
        ] {
            assert_eq!(profile.capabilities.supports_local_asr, advertised_local);
            let context = DictationContext::capture_with_policy(
                &prefs,
                &builtin_style_pack_for_mode(PolishMode::Raw),
                DictationProviderInvocations::new(
                    cloud_asr(),
                    ProviderInvocation::for_provider("ark"),
                    ProviderInvocation::for_provider("custom"),
                ),
                Vec::new(),
                Vec::new(),
                &DictationStartOptions::default(),
                DictationCapturePolicy::without_inserter(&profile, &prefs),
            );
            assert_eq!(
                context.asr_fallback.as_ref().map(|asr| asr.provider_type.as_str()),
                sherpa.then_some("sherpa-onnx-local"),
            );
        }
    }

    #[test]
    fn local_fallback_needs_the_switch_local_asr_a_cloud_provider_and_a_model() {
        let preferences = fallback_preferences();
        let mut off = preferences.clone();
        off.local_asr_fallback_enabled = false;
        assert_eq!(local_asr_fallback(&off, &cloud_asr(), true), None);
        // Platforms without local ASR.
        assert_eq!(local_asr_fallback(&preferences, &cloud_asr(), false), None);
        // A local (or unknown) provider has nothing to fall back to.
        let local = ProviderInvocation::for_provider("sherpa-onnx-local");
        assert_eq!(local_asr_fallback(&preferences, &local, true), None);
        let unknown = ProviderInvocation::for_provider("experimental-textstream");
        assert_eq!(local_asr_fallback(&preferences, &unknown, true), None);
        let mut suite = preferences.clone();
        suite.pipeline_mode = PipelineMode::Deepseek;
        assert_eq!(local_asr_fallback(&suite, &cloud_asr(), true), None);
        let mut no_model = preferences.clone();
        no_model.sherpa_onnx_model = "  ".into();
        assert_eq!(local_asr_fallback(&no_model, &cloud_asr(), true), None);
    }

    #[test]
    fn selection_polish_uses_the_selected_text_envelope() {
        let mut context = DictationContext::default();
        context.polish.selection_input = true;
        let (_, user) = context.effective_polish_prompts("selected body");
        assert_eq!(user, crate::prompts::selection_user_prompt("selected body"));
        assert!(!user.contains("raw_transcript"));
    }

    #[test]
    fn textstream_stays_live_without_changing_the_users_batch_preference() {
        let preferences = UserPreferences {
            stable_transcription_enabled: true,
            ..UserPreferences::default()
        };
        let pack = builtin_style_pack_for_mode(PolishMode::Structured);
        for (provider, buffered) in [
            ("experimental-textstream", false),
            ("sherpa-onnx-local", true),
            ("apple-speech", true),
            ("foundry-local-whisper", true),
            ("experimental-sensevoice", true),
            ("volcengine", true),
        ] {
            let context = DictationContext::capture(
                &preferences,
                &pack,
                DictationProviderInvocations::new(
                    ProviderInvocation::for_provider(provider),
                    ProviderInvocation::for_provider("openai"),
                    ProviderInvocation::for_provider("omni"),
                ),
                Vec::new(),
                Vec::new(),
                &DictationStartOptions::default(),
                &crate::PlatformProfile::portable(),
            );
            assert_eq!(context.recording.transcribe_after_stop, buffered);
        }
        assert!(preferences.stable_transcription_enabled);
    }

    #[test]
    fn legacy_macos_live_input_does_not_enable_composition_in_either_pipeline() {
        for pipeline_mode in [PipelineMode::Traditional, PipelineMode::Multimodal] {
            let preferences = UserPreferences {
                macos_composition_input: true,
                windows_composition_input: false,
                multimodal_pipeline_enabled: true,
                pipeline_mode,
                ..UserPreferences::default()
            };
            let context = DictationContext::capture(
                &preferences,
                &builtin_style_pack_for_mode(PolishMode::Structured),
                DictationProviderInvocations::new(
                    ProviderInvocation::for_provider("asr"),
                    ProviderInvocation::for_provider("llm"),
                    ProviderInvocation::for_provider("omni"),
                ),
                Vec::new(),
                Vec::new(),
                &DictationStartOptions::default(),
                &crate::PlatformProfile::portable(),
            );
            assert_eq!(context.pipeline_mode, pipeline_mode);
            assert!(!context.insertion.composition_input);
        }
    }

    #[test]
    fn context_is_an_owned_snapshot_of_session_preferences() {
        let mut preferences = UserPreferences {
            microphone_device_name: "USB microphone".to_string(),
            active_asr_provider: "local-qwen3".to_string(),
            active_llm_provider: "openai".to_string(),
            local_asr_active_model: "qwen3-asr-1.7b".to_string(),
            stable_transcription_enabled: true,
            audio_enhancement_enabled: true,
            audio_dsp: crate::AudioDspConfig {
                noise_reduction: crate::NoiseReduction::Purevox,
                noise_strength: 33,
                ..Default::default()
            },
            history_max_entries: Some(100),
            audio_recording_max_entries: Some(7),
            working_languages: vec!["简体中文".to_string(), "English".to_string()],
            translation_target_language: "English".to_string(),
            ..UserPreferences::default()
        };
        let pack = builtin_style_pack_for_mode(PolishMode::Structured);
        let context = DictationContext::capture(
            &preferences,
            &pack,
            DictationProviderInvocations::new(
                ProviderInvocation::for_provider(preferences.active_asr_provider.clone()),
                ProviderInvocation::for_provider(preferences.active_llm_provider.clone()),
                ProviderInvocation::for_provider("omni"),
            ),
            vec!["OpenLess".to_string()],
            Vec::new(),
            &DictationStartOptions {
                translation_requested: true,
                style_pack_id: None,
                ..DictationStartOptions::default()
            },
            &crate::PlatformProfile::portable(),
        );

        preferences.microphone_device_name = "changed".to_string();
        preferences.active_asr_provider = "changed".to_string();
        preferences.stable_transcription_enabled = false;
        preferences.audio_dsp.noise_strength = 99;
        assert_eq!(
            context.recording.microphone_device_name.as_deref(),
            Some("USB microphone")
        );
        assert_eq!(context.asr.provider_id, "local-qwen3");
        assert!(context.recording.transcribe_after_stop);
        assert!(context.recording.audio_processing.enhancement_enabled);
        assert_eq!(
            context.recording.audio_processing.dsp.noise_reduction,
            crate::NoiseReduction::Purevox
        );
        assert_eq!(context.recording.audio_processing.dsp.noise_strength, 33);
        assert_eq!(context.asr.model.as_deref(), Some("qwen3-asr-1.7b"));
        // Audio archives have their own user-visible limit. History retention
        // may be much larger and must not silently override the recording cap.
        assert_eq!(context.recording.max_entries, Some(7));
        assert_eq!(
            context.insertion.windows_sendinput_newline_mode,
            preferences.windows_sendinput_newline_mode
        );
        assert_eq!(
            context.insertion.android_insert_strategy,
            preferences.android_insert_strategy
        );
        assert!(context.polish.translation_active);
        let prompt = context.effective_polish_system_prompt();
        assert!(prompt.contains("# 任务（先按风格整理，再翻译）"));
        assert!(prompt.contains("English"));
        assert!(prompt.contains(crate::prompt_compose::POLISH_TRANSLATE_TGT_MARKER));
    }

    #[test]
    fn asr_prompt_skips_entries_that_do_not_fit_without_dropping_later_ones() {
        let over_budget = "x".repeat(ASR_PROMPT_CHAR_BUDGET);
        let prompt = build_asr_prompt(&[over_budget, "OpenLess".to_string()]).unwrap();
        assert_eq!(prompt, "OpenLess.");
        assert!(prompt.chars().count() <= ASR_PROMPT_CHAR_BUDGET);
    }

    #[test]
    fn debug_archive_switches_decide_what_the_host_writes() {
        fn plan(processed: bool, raw: bool) -> (bool, bool, bool) {
            let preferences = UserPreferences {
                record_audio_for_debug: true,
                debug_archive_processed: processed,
                debug_archive_raw: raw,
                ..UserPreferences::default()
            };
            let pack = builtin_style_pack_for_mode(preferences.default_mode);
            let context = DictationContext::capture(
                &preferences,
                &pack,
                DictationProviderInvocations::new(
                    ProviderInvocation::for_provider(preferences.active_asr_provider.clone()),
                    ProviderInvocation::for_provider(preferences.active_llm_provider.clone()),
                    ProviderInvocation::for_provider("omni"),
                ),
                Vec::new(),
                Vec::new(),
                &DictationStartOptions::default(),
                &crate::PlatformProfile::portable(),
            );
            (
                context.recording.archive_successful_recording,
                context.recording.archive_processed,
                context.recording.archive_raw,
            )
        }

        assert_eq!(plan(false, false), (true, true, false));
        assert_eq!(plan(true, false), (true, true, false));
        assert_eq!(plan(false, true), (true, false, true));
        assert_eq!(plan(true, true), (true, true, true));

        // Quick notes need processed PCM for playback and local fallback.
        let preferences = UserPreferences {
            record_audio_for_debug: false,
            debug_archive_processed: false,
            debug_archive_raw: false,
            ..UserPreferences::default()
        };
        let pack = builtin_style_pack_for_mode(preferences.default_mode);
        let context = DictationContext::capture(
            &preferences,
            &pack,
            DictationProviderInvocations::new(
                ProviderInvocation::for_provider(preferences.active_asr_provider.clone()),
                ProviderInvocation::for_provider(preferences.active_llm_provider.clone()),
                ProviderInvocation::for_provider("omni"),
            ),
            Vec::new(),
            Vec::new(),
            &DictationStartOptions {
                insert_text: false,
                output_target: DictationOutputTarget::QuickNote,
                ..DictationStartOptions::default()
            },
            &crate::PlatformProfile::portable(),
        );
        assert!(context.recording.archive_processed);
        assert!(!context.recording.archive_raw);
    }

    #[test]
    fn quick_note_target_forces_permanent_archive_and_skips_insertion() {
        let preferences = UserPreferences::default();
        let pack = builtin_style_pack_for_mode(preferences.default_mode);
        let context = DictationContext::capture(
            &preferences,
            &pack,
            DictationProviderInvocations::new(
                ProviderInvocation::for_provider(preferences.active_asr_provider.clone()),
                ProviderInvocation::for_provider(preferences.active_llm_provider.clone()),
                ProviderInvocation::for_provider("omni"),
            ),
            Vec::new(),
            Vec::new(),
            &DictationStartOptions {
                insert_text: false,
                output_target: DictationOutputTarget::QuickNote,
                ..DictationStartOptions::default()
            },
            &crate::PlatformProfile::portable(),
        );

        assert_eq!(context.output_target, DictationOutputTarget::QuickNote);
        assert!(context.recording.archive_required);
        assert!(context.recording.archive_successful_recording);
        assert!(!context.insertion.enabled);
        assert!(!context.insertion.streaming);
    }

    #[test]
    fn undecided_capture_can_resolve_to_quick_note_at_stop() {
        let preferences = UserPreferences::default();
        let pack = builtin_style_pack_for_mode(preferences.default_mode);
        let context = DictationContext::capture(
            &preferences,
            &pack,
            DictationProviderInvocations::new(
                ProviderInvocation::for_provider(preferences.active_asr_provider.clone()),
                ProviderInvocation::for_provider(preferences.active_llm_provider.clone()),
                ProviderInvocation::for_provider("omni"),
            ),
            Vec::new(),
            Vec::new(),
            &DictationStartOptions {
                output_target: DictationOutputTarget::Undecided,
                ..DictationStartOptions::default()
            },
            &crate::PlatformProfile::portable(),
        );
        let quick_note = context.with_output_target(DictationOutputTarget::QuickNote);
        let ordinary = context.with_output_target(DictationOutputTarget::ForegroundApp);

        assert!(context.recording.archive_required);
        assert!(!context.insertion.streaming);
        assert!(!quick_note.insertion.enabled);
        assert!(quick_note.recording.archive_successful_recording);
        assert!(ordinary.insertion.enabled);
        assert_eq!(ordinary.output_target, DictationOutputTarget::ForegroundApp);
    }

    #[test]
    fn missing_llm_raw_fallback_restores_polish_for_retargeted_cloud_note() {
        let context = DictationContext::default();
        let original_mode = context.polish.mode;
        let original_prompt = context.polish.style_system_prompt.clone();

        let raw = context.with_unconfigured_llm_raw();
        assert_eq!(raw.polish.mode, PolishMode::Raw);
        assert!(!raw.uses_llm_polisher());

        let cloud_note = raw.with_output_target(DictationOutputTarget::CloudNote);
        assert_eq!(cloud_note.polish.mode, original_mode);
        assert_eq!(cloud_note.polish.style_system_prompt, original_prompt);
        assert!(cloud_note.uses_llm_polisher());

        let ordinary = cloud_note.with_output_target(DictationOutputTarget::ForegroundApp);
        assert_eq!(ordinary.polish.mode, PolishMode::Raw);
        assert!(!ordinary.uses_llm_polisher());
    }

    #[test]
    fn missing_llm_raw_fallback_restores_polish_for_translation() {
        let mut context = DictationContext::default();
        context.polish.translation_target_language = "English".to_string();
        context.polish.working_languages = vec!["中文".to_string(), "English".to_string()];
        let original_mode = context.polish.mode;
        let raw = context.with_unconfigured_llm_raw();

        let translated = raw.with_translation_requested(true);
        assert!(translated.polish.translation_active);
        assert_eq!(translated.polish.mode, original_mode);
        assert!(translated.uses_llm_polisher());

        let ordinary = translated.with_translation_requested(false);
        assert!(!ordinary.polish.translation_active);
        assert_eq!(ordinary.polish.mode, PolishMode::Raw);
        assert!(!ordinary.uses_llm_polisher());
    }

    #[test]
    fn native_and_experimental_asr_providers_are_local() {
        for provider in [
            "apple-speech",
            "experimental-sensevoice",
            "experimental-embedding-gemma",
            "experimental-textstream",
        ] {
            assert!(is_local_asr_provider(provider), "{provider}");
        }
        assert!(!is_local_asr_provider("volcengine"));
    }

    #[test]
    fn short_text_polish_skip_respects_threshold_and_translation() {
        let mut context = DictationContext::default();

        // 0 disables the rule entirely.
        context.polish.polish_skip_max_chars = 0;
        assert!(!context.skips_polish_for_short_text("确定"));

        context.polish.polish_skip_max_chars = 4;
        // Whitespace is not counted: "a b c d" is 4 characters.
        assert!(context.skips_polish_for_short_text("a b c d"));
        // Exactly at the limit skips; one over does not.
        assert!(context.skips_polish_for_short_text("确定重试"));
        assert!(!context.skips_polish_for_short_text("确定重试好"));

        // Translation output differs from the transcript, so it is never skipped.
        context.polish.translation_active = true;
        assert!(!context.skips_polish_for_short_text("确定"));

        // Voice Edit and Cloud Note depend on the LLM output; only plain dictation skips.
        context.polish.translation_active = false;
        context.output_target = DictationOutputTarget::VoiceEdit;
        assert!(!context.skips_polish_for_short_text("确定"));
        context.output_target = DictationOutputTarget::CloudNote;
        assert!(!context.skips_polish_for_short_text("确定"));
        context.output_target = DictationOutputTarget::ForegroundApp;
        assert!(context.skips_polish_for_short_text("确定"));
    }

    #[test]
    fn context_window_zero_suppresses_prior_turns_without_clearing_live_window() {
        let mut prefs = UserPreferences {
            polish_context_window_minutes: 0,
            ..UserPreferences::default()
        };
        let pack = builtin_style_pack_for_mode(PolishMode::Structured);
        let session = DictationSession {
            id: "s1".into(),
            created_at: "2026-12-25T00:00:00Z".into(),
            source: crate::types::HistorySource::Voice,
            raw_transcript: "prev raw".into(),
            asr_transcript: None,
            final_text: "prev polished".into(),
            mode: PolishMode::Structured,
            style_pack_id: Some(pack.id.clone()),
            translation_active: false,
            polish_source: None,
            app_bundle_id: None,
            app_name: None,
            provider_failure: None,
            insert_status: crate::types::HistoryInsertStatus::Inserted,
            error_code: None,
            duration_ms: Some(1_000),
            dictionary_entry_count: None,
            has_audio_recording: None,
            asr_provider: None,
            asr_model: None,
            llm_provider: None,
            llm_model: None,
            pipeline_mode: None,
            asr_ms: None,
            polish_ms: None,
            references: Vec::new(),
        };
        let disabled = DictationContext::capture(
            &prefs,
            &pack,
            DictationProviderInvocations::new(
                ProviderInvocation::for_provider("asr"),
                ProviderInvocation::for_provider("llm"),
                ProviderInvocation::for_provider("omni"),
            ),
            Vec::new(),
            vec![session.clone()],
            &DictationStartOptions::default(),
            &PlatformProfile::portable(),
        );
        assert!(disabled.polish.prior_turns.is_empty());

        prefs.polish_context_window_minutes = 5;
        let mut enabled = DictationContext::capture(
            &prefs,
            &pack,
            DictationProviderInvocations::new(
                ProviderInvocation::for_provider("asr"),
                ProviderInvocation::for_provider("llm"),
                ProviderInvocation::for_provider("omni"),
            ),
            Vec::new(),
            vec![session],
            &DictationStartOptions::default(),
            &PlatformProfile::portable(),
        );
        assert_eq!(enabled.active_prior_turns().len(), 1);
        // The backup inherits the captured list, not its timestamps. A
        // stricter cap must discard this list even when both allow history.
        enabled.llm.context_limit_minutes = Some(2);
        assert!(enabled.active_prior_turns().is_empty());
        assert!(!enabled
            .effective_polish_prompts("current")
            .1
            .contains("<recent>"));
        enabled.llm.context_limit_minutes = Some(5);
        assert_eq!(enabled.active_prior_turns().len(), 1);
        enabled.polish.context_window_minutes = 0;
        assert!(enabled.active_prior_turns().is_empty());
        assert!(!enabled
            .effective_polish_prompts("current")
            .1
            .contains("<recent>"));
    }
}

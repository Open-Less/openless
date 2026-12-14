package com.openless.app.mainui.compose.secondary.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.invisibleToUser
import androidx.compose.ui.semantics.password
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import androidx.compose.animation.core.tween
import com.openless.app.mainui.compose.designsystem.OpenLessComponentState
import com.openless.app.mainui.compose.designsystem.OpenLessGlassSurface
import com.openless.app.mainui.compose.designsystem.OpenLessSearchField
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
import com.openless.app.mainui.compose.designsystem.OpenLessTheme

@Composable
fun SettingsSecondaryScreen(
    state: SettingsSecondaryUiState,
    query: String = "",
    onQueryChange: (String) -> Unit = {},
    onIntent: (SettingsSecondaryIntent) -> Unit,
    modifier: Modifier = Modifier,
) {
    val tokens = OpenLessTheme.tokens
    val boundedQuery = settingsSecondaryBoundedQuery(query)
    val normalizedQuery = settingsSecondaryNormalizedQuery(query)
    val voiceMatches = settingsSecondarySectionMatches(
        normalizedQuery,
        listOf(
            "voice",
            "engine",
            "model",
            "check model",
            "checking model",
            "retry model check",
            "model ready",
            "model unavailable",
            "microphone",
            "microphone permission",
            "capture",
            "capture method",
            "hold to speak",
            "tap to toggle",
            "automatic",
            "system",
            "system voice",
            "dictus",
            "dictusengine",
            "whisper",
        ),
    )
    val keyboardMatches = settingsSecondarySectionMatches(
        normalizedQuery,
        listOf("keyboard", "height", "position", "vibration", "volume", "dictus", "reset") +
            settingsSecondaryNormalizedQuery(VOICE_BUTTON_POSITION_LABEL) +
            DictusSnapLevel.entries.map { settingsSecondaryNormalizedQuery(it.label) } +
            DictusVoiceButtonPosition.entries.map { settingsSecondaryNormalizedQuery(it.label) },
    )
    val developerMatches = settingsSecondarySectionMatches(
        normalizedQuery,
        listOf("developer", "pipeline", "traditional", "multimodal", "provider", "add"),
    )
    val visibleProviders = if (normalizedQuery.isBlank()) state.providers else state.providers.filter {
        settingsSecondaryProviderMatches(it.name, normalizedQuery)
    }
    Box(
        modifier = modifier
            .fillMaxSize()
            .background(tokens.colors.canvas)
            .testTag(SettingsSecondarySemantics.ROOT),
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(tokens.spacing.page)
                .onPreviewKeyEvent { state.isOverlayOpen }
                .semantics(mergeDescendants = true) {
                    if (state.isOverlayOpen) invisibleToUser()
                },
        ) {
            BasicText("Settings", style = tokens.typography.largeTitle)
            OpenLessSearchField(
                query = boundedQuery,
                onQueryChange = {
                    if (!state.isOverlayOpen) onQueryChange(it.takeCodePoints(SETTINGS_SECONDARY_MAX_QUERY_CODE_POINTS))
                },
                placeholder = "Search settings",
                contentDescription = "Search settings",
                modifier = Modifier.padding(vertical = tokens.spacing.card),
                enabled = !state.isOverlayOpen,
            )
            Column(
                modifier = Modifier
                    .weight(1f)
                    .verticalScroll(rememberScrollState(), enabled = !state.isOverlayOpen),
                verticalArrangement = Arrangement.spacedBy(tokens.spacing.section),
            ) {
                if (voiceMatches) VoiceSettingsSection(state, onIntent)
                if (keyboardMatches) KeyboardSettingsSection(state, onIntent)
                if (developerMatches || visibleProviders.isNotEmpty()) {
                    DeveloperSettingsSection(state.copy(providers = visibleProviders), onIntent)
                }
            }
            Spacer(Modifier.height(tokens.spacing.dockClearance))
        }
        state.toast?.let { message ->
            SettingsToast(
                message = message,
                canUndo = state.lastDeletedProvider != null,
                onDismiss = { onIntent(SettingsSecondaryIntent.DismissToast) },
                onUndo = { onIntent(SettingsSecondaryIntent.UndoDeleteProvider) },
            )
        }
        when (val overlay = state.overlay) {
            SettingsSecondaryOverlay.None -> Unit
            SettingsSecondaryOverlay.CaptureMethodPortal -> CaptureMethodPortal(state.voice.captureMethod, onIntent)
            is SettingsSecondaryOverlay.ProviderPickerPortal -> ProviderPickerPortal(overlay.draft, onIntent)
            is SettingsSecondaryOverlay.ProviderConfiguration -> ProviderConfigurationSheet(
                draft = overlay.draft,
                validationPending = state.pendingCredentialValidation != null,
                onIntent = onIntent,
            )
        }
    }
}

@Composable
private fun VoiceSettingsSection(
    state: SettingsSecondaryUiState,
    onIntent: (SettingsSecondaryIntent) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    SettingsSecondarySection("Voice", SettingsSecondarySemantics.VOICE_SECTION) {
        BasicText("Voice engine", style = tokens.typography.subhead)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(tokens.spacing.card)) {
            VoiceEngine.entries.forEach { engine ->
                OpenLessSemanticButton(
                    label = engine.label,
                    state = OpenLessComponentState(
                        enabled = !state.isOverlayOpen,
                        selected = state.voice.engine == engine,
                        contentDescription = "Voice engine: ${engine.label}",
                    ),
                    modifier = Modifier.weight(1f).testTag("${SettingsSecondarySemantics.ENGINE}.${engine.stableId}"),
                    onClick = { onIntent(SettingsSecondaryIntent.SelectVoiceEngine(engine)) },
                )
            }
        }
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(tokens.spacing.card),
        ) {
            OpenLessSemanticButton(
                label = when {
                    state.voice.model.checking -> "Checking model…"
                    state.voice.model.retryableFailure -> "Retry model check"
                    state.voice.model.available -> "Model ready"
                    state.voice.model.checked -> "Model unavailable"
                    else -> "Check model"
                },
                state = OpenLessComponentState(
                    enabled = !state.isOverlayOpen,
                    busy = state.voice.model.checking,
                    contentDescription = if (state.voice.model.retryableFailure) "Retry model check" else "Check voice model",
                    stateDescription = state.voice.model.message,
                ),
                modifier = Modifier.testTag(SettingsSecondarySemantics.MODEL_CHECK),
                onClick = { onIntent(SettingsSecondaryIntent.CheckVoiceModel) },
            )
            OpenLessSemanticButton(
                label = "Microphone permission",
                state = OpenLessComponentState(enabled = !state.isOverlayOpen, contentDescription = "Request microphone permission"),
                modifier = Modifier.testTag(SettingsSecondarySemantics.MICROPHONE_PERMISSION),
                onClick = { onIntent(SettingsSecondaryIntent.RequestMicrophonePermission) },
            )
        }
        OpenLessSemanticButton(
            label = "Capture: ${state.voice.captureMethod.label}",
            state = OpenLessComponentState(enabled = !state.isOverlayOpen, contentDescription = "Capture method"),
            modifier = Modifier.fillMaxWidth().testTag(SettingsSecondarySemantics.CAPTURE_METHOD),
            onClick = { onIntent(SettingsSecondaryIntent.OpenCaptureMethodPortal) },
        )
    }
}

@Composable
private fun KeyboardSettingsSection(
    state: SettingsSecondaryUiState,
    onIntent: (SettingsSecondaryIntent) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    SettingsSecondarySection("Keyboard", SettingsSecondarySemantics.KEYBOARD_SECTION) {
        DictusKeyboardPreview(state.keyboard, Modifier.testTag(SettingsSecondarySemantics.DICTUS_PREVIEW))
        SnapControl("Keyboard height", state.keyboard.height, SettingsSecondarySemantics.KEYBOARD_HEIGHT, enabled = !state.isOverlayOpen) {
            onIntent(SettingsSecondaryIntent.SetKeyboardHeight(it))
        }
        VoiceButtonPositionControl(state.keyboard.voiceButtonPosition, enabled = !state.isOverlayOpen) {
            onIntent(SettingsSecondaryIntent.SetVoiceButtonPosition(it))
        }
        SnapControl("Vibration", state.keyboard.vibration, SettingsSecondarySemantics.VIBRATION, enabled = !state.isOverlayOpen) {
            onIntent(SettingsSecondaryIntent.SetVibration(it))
        }
        SnapControl("Volume", state.keyboard.volume, SettingsSecondarySemantics.VOLUME, enabled = !state.isOverlayOpen) {
            onIntent(SettingsSecondaryIntent.SetVolume(it))
        }
        OpenLessSemanticButton(
            label = "Reset keyboard",
            state = OpenLessComponentState(enabled = !state.isOverlayOpen, contentDescription = "Reset keyboard settings"),
            modifier = Modifier.fillMaxWidth().testTag(SettingsSecondarySemantics.KEYBOARD_RESET),
            onClick = { onIntent(SettingsSecondaryIntent.ResetKeyboard) },
        )
    }
}

@Composable
private fun DictusKeyboardPreview(state: KeyboardSettingsState, modifier: Modifier = Modifier) {
    val tokens = OpenLessTheme.tokens
    val height = state.height.previewHeightDp.dp
    OpenLessGlassSurface(
        modifier = modifier.fillMaxWidth().height(height),
        contentDescription = "DictusEngine keyboard preview",
    ) {
        Column(Modifier.fillMaxSize().padding(tokens.spacing.card), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                if (state.voiceButtonPosition == DictusVoiceButtonPosition.LEFT) {
                    DictusMicrophoneIcon()
                    BasicText("DictusEngine", style = tokens.typography.subhead)
                } else {
                    BasicText("DictusEngine", style = tokens.typography.subhead)
                    DictusMicrophoneIcon()
                }
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                repeat(8) { Box(Modifier.weight(1f).height(24.dp).background(tokens.colors.surfaceMuted, tokens.shapes.control)) }
            }
        }
    }
}

private val ColorBlue = androidx.compose.ui.graphics.Color(0xFF3D7EFF)

@Composable
private fun DictusMicrophoneIcon() {
    val tokens = OpenLessTheme.tokens
    Box(
        Modifier.size(30.dp).background(ColorBlue, CircleShape),
        contentAlignment = Alignment.Center,
    ) { BasicText("麦", style = tokens.typography.caption.copy(color = tokens.colors.onAccent)) }
}

@Composable
private fun VoiceButtonPositionControl(
    value: DictusVoiceButtonPosition,
    enabled: Boolean,
    onSelected: (DictusVoiceButtonPosition) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    Column(
        Modifier.fillMaxWidth().testTag(SettingsSecondarySemantics.VOICE_BUTTON_POSITION),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        BasicText(VOICE_BUTTON_POSITION_LABEL, style = tokens.typography.body)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            DictusVoiceButtonPosition.entries.forEach { position ->
                OpenLessSemanticButton(
                    label = position.label,
                    state = OpenLessComponentState(
                        enabled = enabled,
                        selected = value == position,
                        contentDescription = "$VOICE_BUTTON_POSITION_LABEL: ${position.label}",
                    ),
                    modifier = Modifier.weight(1f),
                    onClick = { onSelected(position) },
                )
            }
        }
    }
}

@Composable
private fun <T> SnapControl(
    label: String,
    value: T,
    tag: String,
    enabled: Boolean,
    onSelected: (DictusSnapLevel) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    val selected = when (value) {
        is DictusSnapLevel -> value
        is DictusVoiceButtonPosition -> if (value == DictusVoiceButtonPosition.LEFT) DictusSnapLevel.MEDIUM_LOW else DictusSnapLevel.HIGH
        else -> DictusSnapLevel.MEDIUM_LOW
    }
    Column(Modifier.fillMaxWidth().testTag(tag), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            BasicText(label, style = tokens.typography.body)
            BasicText(selected.label, style = tokens.typography.footnote)
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            DictusSnapLevel.entries.forEach { level ->
                OpenLessSemanticButton(
                    label = level.label,
                    state = OpenLessComponentState(enabled = enabled, selected = selected == level, contentDescription = "$label: ${level.label}"),
                    modifier = Modifier.weight(1f),
                    onClick = { onSelected(level) },
                )
            }
        }
    }
}

@Composable
private fun DeveloperSettingsSection(
    state: SettingsSecondaryUiState,
    onIntent: (SettingsSecondaryIntent) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    SettingsSecondarySection("Developer", SettingsSecondarySemantics.DEVELOPER_SECTION) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(tokens.spacing.card)) {
            PipelineMode.entries.forEach { mode ->
                OpenLessSemanticButton(
                    label = mode.label,
                    state = OpenLessComponentState(enabled = !state.isOverlayOpen, selected = state.pipeline == mode, contentDescription = "Pipeline: ${mode.label}"),
                    modifier = Modifier.weight(1f).testTag("${SettingsSecondarySemantics.PIPELINE}.${mode.stableId}"),
                    onClick = { onIntent(SettingsSecondaryIntent.SelectPipeline(mode)) },
                )
            }
        }
        if (state.pipeline == PipelineMode.MULTIMODAL) {
            BasicText("Multimodal providers", style = tokens.typography.subhead)
        }
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .animateContentSize(animationSpec = tween(OpenLessTheme.tokens.motion.controlMillis))
                .testTag(SettingsSecondarySemantics.PROVIDERS),
            verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
        ) {
            state.providers.forEach { provider ->
                ProviderRow(provider, !state.isOverlayOpen, onIntent)
            }
        }
        OpenLessSemanticButton(
            label = "+ Add provider",
            state = OpenLessComponentState(enabled = !state.isOverlayOpen, contentDescription = "Add provider"),
            modifier = Modifier.fillMaxWidth().testTag(SettingsSecondarySemantics.PROVIDER_CONFIG),
            onClick = { onIntent(SettingsSecondaryIntent.OpenProviderConfiguration(null)) },
        )
    }
}

@Composable
private fun ProviderRow(provider: ProviderUi, enabled: Boolean, onIntent: (SettingsSecondaryIntent) -> Unit) {
    val tokens = OpenLessTheme.tokens
    OpenLessGlassSurface(modifier = Modifier.fillMaxWidth().testTag(SettingsSecondarySemantics.provider(provider.id))) {
        Row(
            Modifier.fillMaxWidth().padding(tokens.spacing.card),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(tokens.spacing.card),
        ) {
            Column(Modifier.weight(1f)) {
                BasicText(provider.name, style = tokens.typography.body)
                BasicText(if (provider.configured) "Configured" else "Not configured", style = tokens.typography.footnote)
            }
            OpenLessSemanticButton(
                label = if (provider.enabled) "On" else "Off",
                state = OpenLessComponentState(enabled = enabled, selected = provider.enabled, contentDescription = "Toggle ${provider.name}"),
                modifier = Modifier.testTag(SettingsSecondarySemantics.providerToggle(provider.id)),
                onClick = { onIntent(SettingsSecondaryIntent.ToggleProvider(provider.id)) },
            )
            OpenLessSemanticButton(
                label = "Configure",
                state = OpenLessComponentState(enabled = enabled, contentDescription = "Configure ${provider.name}"),
                modifier = Modifier.testTag("${SettingsSecondarySemantics.provider(provider.id)}.configure"),
                onClick = { onIntent(SettingsSecondaryIntent.OpenProviderConfiguration(provider.id)) },
            )
            OpenLessSemanticButton(
                label = "Delete",
                state = OpenLessComponentState(enabled = enabled, contentDescription = "Delete ${provider.name}"),
                modifier = Modifier.testTag(SettingsSecondarySemantics.providerDelete(provider.id)),
                onClick = { onIntent(SettingsSecondaryIntent.DeleteProvider(provider.id)) },
            )
        }
    }
}

@Composable
private fun SettingsSecondarySection(title: String, tag: String, content: @Composable () -> Unit) {
    val tokens = OpenLessTheme.tokens
    Column(Modifier.fillMaxWidth().testTag(tag), verticalArrangement = Arrangement.spacedBy(tokens.spacing.card)) {
        BasicText(title, style = tokens.typography.title)
        OpenLessGlassSurface(Modifier.fillMaxWidth()) {
            Column(Modifier.fillMaxWidth().padding(tokens.spacing.card), verticalArrangement = Arrangement.spacedBy(tokens.spacing.card)) {
                content()
            }
        }
    }
}

@Composable
private fun BoxScope.CaptureMethodPortal(current: CaptureMethod, onIntent: (SettingsSecondaryIntent) -> Unit) {
    SettingsPortalSurface(SettingsSecondarySemantics.CAPTURE_METHOD_PORTAL) {
        BasicText("Capture method", style = OpenLessTheme.tokens.typography.title)
        CaptureMethod.entries.forEach { method ->
            OpenLessSemanticButton(
                label = method.label,
                state = OpenLessComponentState(selected = method == current, contentDescription = method.label),
                modifier = Modifier.fillMaxWidth(),
                onClick = { onIntent(SettingsSecondaryIntent.SelectCaptureMethod(method)) },
            )
        }
        CloseOverlayButton(onIntent)
    }
}

@Composable
private fun BoxScope.ProviderPickerPortal(
    draft: ProviderDraft,
    onIntent: (SettingsSecondaryIntent) -> Unit,
) {
    SettingsPortalSurface(SettingsSecondarySemantics.PROVIDER_PICKER) {
        BasicText("Choose provider", style = OpenLessTheme.tokens.typography.title)
        ProviderKind.entries.forEach { kind ->
            OpenLessSemanticButton(
                label = kind.label,
                state = OpenLessComponentState(selected = draft.kind == kind, contentDescription = kind.label),
                modifier = Modifier.fillMaxWidth(),
                onClick = { onIntent(SettingsSecondaryIntent.SelectProviderKind(kind)) },
            )
        }
        OpenLessSemanticButton("Cancel", modifier = Modifier.fillMaxWidth().testTag(SettingsSecondarySemantics.CANCEL_PROVIDER_PICKER), onClick = { onIntent(SettingsSecondaryIntent.CancelProviderPicker) })
    }
}

// Keep text and its opaque edit identity together, only for this composition.
private class ProviderInput(input: String) {
    val text = input.takeCodePoints(ProviderApiKey.MAX_LENGTH)
    val edit = ProviderApiKey.fromInput(text)

    override fun toString(): String = edit.toString()
}

@Composable
private fun BoxScope.ProviderConfigurationSheet(
    draft: ProviderDraft,
    validationPending: Boolean,
    onIntent: (SettingsSecondaryIntent) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    var field by remember(draft.existingProviderId, draft.kind) { mutableStateOf<ProviderInput?>(null) }
    SettingsPortalSurface(SettingsSecondarySemantics.PROVIDER_CONFIG, high = true) {
        BasicText("Configure provider", style = OpenLessTheme.tokens.typography.title)
        BasicText("Provider name", style = tokens.typography.footnote)
        BasicTextField(
            value = draft.name,
            onValueChange = { onIntent(SettingsSecondaryIntent.SetProviderName(it)) },
            singleLine = true,
            modifier = Modifier.fillMaxWidth().semantics { contentDescription = "Provider name" }.testTag(SettingsSecondarySemantics.PROVIDER_NAME).border(1.dp, OpenLessTheme.tokens.colors.outline, OpenLessTheme.tokens.shapes.control).padding(12.dp),
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Text),
        )
        BasicText("API key", style = tokens.typography.footnote)
        BasicTextField(
            value = field?.text.orEmpty(),
            onValueChange = { input ->
                val current = ProviderInput(input)
                field = current
                onIntent(SettingsSecondaryIntent.SetProviderApiKey(current.edit))
            },
            singleLine = true,
            modifier = Modifier.fillMaxWidth().semantics {
                contentDescription = "Provider API key"
                password()
            }.testTag(SettingsSecondarySemantics.PROVIDER_API_KEY).border(1.dp, OpenLessTheme.tokens.colors.outline, OpenLessTheme.tokens.shapes.control).padding(12.dp),
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
            visualTransformation = PasswordVisualTransformation(),
        )
        OpenLessSemanticButton(
            label = "Provider type: ${draft.kind.label}",
            state = OpenLessComponentState(contentDescription = "Choose provider type"),
            modifier = Modifier.fillMaxWidth().testTag(SettingsSecondarySemantics.PROVIDER_PICKER),
            onClick = { onIntent(SettingsSecondaryIntent.OpenProviderPicker) },
        )
        draft.validationMessage?.let { message ->
            BasicText(
                message,
                modifier = Modifier.testTag(SettingsSecondarySemantics.PROVIDER_VALIDATION),
                style = tokens.typography.footnote.copy(color = tokens.colors.error),
                maxLines = 3,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OpenLessSemanticButton("Cancel", modifier = Modifier.weight(1f), onClick = { onIntent(SettingsSecondaryIntent.CloseOverlay) })
            OpenLessSemanticButton(
                label = if (validationPending) "Validating…" else "Validate",
                state = OpenLessComponentState(
                    enabled = !validationPending && draft.hasCurrentEdit(field?.edit),
                    busy = validationPending,
                    contentDescription = "Validate provider credentials",
                ),
                modifier = Modifier.weight(1f).testTag(SettingsSecondarySemantics.PROVIDER_VALIDATE),
                onClick = {
                    if (!validationPending && draft.hasCurrentEdit(field?.edit)) {
                        onIntent(SettingsSecondaryIntent.ValidateProvider)
                    }
                },
            )
        }
    }
}

@Composable
private fun BoxScope.SettingsPortalSurface(tag: String, high: Boolean = false, content: @Composable () -> Unit) {
    val tokens = OpenLessTheme.tokens
    Box(
        Modifier.fillMaxSize().zIndex(if (high) SETTINGS_SECONDARY_PORTAL_Z_INDEX else SETTINGS_SECONDARY_PICKER_Z_INDEX),
        contentAlignment = Alignment.BottomCenter,
    ) {
        Box(
            Modifier
                .fillMaxSize()
                .background(tokens.colors.canvas.copy(alpha = 0.72f))
                .pointerInput(Unit) { detectTapGestures(onTap = {}) }
                .testTag("$tag.mask")
                .semantics(mergeDescendants = true) { contentDescription = "Underlying settings hidden" },
        )
        OpenLessGlassSurface(
            modifier = Modifier
                .fillMaxWidth()
                .imePadding()
                .padding(tokens.spacing.page)
                .testTag(tag)
                .clip(tokens.shapes.sheet)
                .graphicsLayer {
                    transformOrigin = TransformOrigin(0.5f, 0f)
                    if (high) {
                        scaleX = 0.925f
                        scaleY = 0.925f
                    }
                }
                .animateContentSize(animationSpec = tween(tokens.motion.panelMillis)),
            contentDescription = if (high) "Provider configuration sheet" else "Settings portal menu",
        ) {
            // The picker may replace the editor before the IME finishes closing.
            val viewport = Modifier.verticalScroll(rememberScrollState())
            Column(
                Modifier.fillMaxWidth().then(viewport).padding(tokens.spacing.card),
                verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
            ) {
                content()
            }
        }
    }
}

@Composable
private fun BoxScope.SettingsToast(
    message: String,
    canUndo: Boolean,
    onDismiss: () -> Unit,
    onUndo: () -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    Box(
        Modifier.fillMaxWidth().padding(horizontal = tokens.spacing.page).zIndex(70f),
        contentAlignment = Alignment.TopCenter,
    ) {
        OpenLessGlassSurface(
            modifier = Modifier.fillMaxWidth().semantics { contentDescription = "Saved notification" }.testTag(SettingsSecondarySemantics.TOAST),
        ) {
            Column(Modifier.fillMaxWidth().padding(tokens.spacing.card)) {
                BasicText(
                    message,
                    modifier = Modifier.weight(1f, fill = false),
                    style = tokens.typography.footnote,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(tokens.spacing.card)) {
                    if (canUndo) {
                        OpenLessSemanticButton(
                            "Undo",
                            modifier = Modifier.weight(1f).testTag(SettingsSecondarySemantics.UNDO_DELETE),
                            onClick = onUndo,
                        )
                    }
                    OpenLessSemanticButton(
                        "Dismiss",
                        modifier = Modifier.weight(1f).testTag(SettingsSecondarySemantics.DISMISS_TOAST),
                        onClick = onDismiss,
                    )
                }
            }
        }
    }
}

@Composable
private fun CloseOverlayButton(onIntent: (SettingsSecondaryIntent) -> Unit) {
    OpenLessSemanticButton("Cancel", modifier = Modifier.fillMaxWidth().testTag(SettingsSecondarySemantics.CLOSE_OVERLAY), onClick = { onIntent(SettingsSecondaryIntent.CloseOverlay) })
}

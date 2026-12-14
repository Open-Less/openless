package com.openless.app.mainui.compose.secondary.settings

import com.openless.app.mainui.compose.designsystem.OpenLessMochiAdapter
import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.readText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SettingsSecondaryStaticContractTest {
    @Test
    fun staticContractMatchesDesignAcceptance() {
        val contract = SettingsSecondaryStaticContract()
        assertEquals(68f, contract.portalZIndex, 0f)
        assertEquals(66f, contract.pickerZIndex, 0f)
        assertEquals(4, contract.keyboardSnapCount)
        assertEquals(32, contract.sheetCornerRadiusDp)
        assertTrue(contract.sheetMasksUnderlyingPage)
        assertFalse(contract.toastBlocksPointerInput)
        assertTrue(OpenLessMochiAdapter.PINNED_SOURCE_REVISION == "ab16d1a2b8e2c348c0196e7762ce9e39e2694ad3")
    }

    @Test
    fun sourcesShareOneBoundedQueryOneScopeImportAndOneIdentityAdmission() {
        val root = locateSettingsRoot()
        val models = root.resolve("SettingsSecondaryModels.kt").readText()
        val screen = root.resolve("SettingsSecondaryScreen.kt").readText()

        assertTrue(models.contains("val apiKey: ProviderApiKey? = null"))
        assertTrue(models.contains("data class SetProviderApiKey(val value: ProviderApiKey)"))
        assertFalse(models.contains("data class SetProviderApiKey(val value: String)"))
        assertTrue(models.contains("copy(apiKey = intent.value, validationMessage = null)"))
        assertTrue(models.contains("override fun toString(): String = SETTINGS_SECONDARY_REDACTED_CREDENTIAL"))
        assertFalse(models.contains("override fun toString(): String = value"))
        assertTrue(models.contains("internal fun revealForCredentialAdapter(): String"))
        assertTrue(models.contains("internal fun redactFrom(message: String): String"))
        assertTrue(models.contains("result.replace(value, SETTINGS_SECONDARY_REDACTED_CREDENTIAL, ignoreCase = true)"))
        assertTrue(models.contains("credential?.isEchoedIn(withoutSecrets) == true"))
        assertTrue(models.contains("(assignment || hints.any())"))
        assertTrue(models.contains("boundedValidationMessage(outcome.message, pending.credential)"))
        assertTrue(models.contains("credential?.redactFrom(value) ?: value"))
        assertTrue(models.contains("SETTINGS_SECONDARY_REDACTED_CREDENTIAL = \"<redacted-credential>\""))
        assertTrue(models.contains("SETTINGS_SECONDARY_CREDENTIAL_LABEL_PATTERN"))
        assertTrue(models.contains("SETTINGS_SECONDARY_LONG_OPAQUE_TOKEN_PATTERN"))
        assertFalse(models.contains("toast = boundedValidationMessage(outcome.message)"))
        assertTrue(screen.contains("val text = input.takeCodePoints(ProviderApiKey.MAX_LENGTH)"))
        assertTrue(screen.contains("val edit = ProviderApiKey.fromInput(text)"))
        assertTrue(screen.contains("SetProviderApiKey(current.edit)"))
        assertFalse(screen.contains("SetProviderApiKey(boundedInput)"))
        assertTrue(models.contains("internal fun String.takeCodePoints"))
        assertTrue(models.contains("admitProviderId(outcome.providerId"))
        assertTrue(models.contains("data class RestoreProvider("))
        assertTrue(models.contains("Provider identity does not match the provider being edited."))
        assertTrue(models.contains("A provider with this identity already exists."))
        assertTrue(models.contains("require(!saving || pendingCredentialValidation != null)"))
        assertTrue(models.contains("next.copy(saving = next.pendingCredentialValidation != null)"))
        assertTrue(models.contains("voice.copy(model = voice.model.copy(checking = false))"))
        assertTrue(models.contains("internal fun settingsSecondarySectionMatches("))
        assertTrue(screen.contains("import androidx.compose.foundation.layout.BoxScope"))
        assertTrue(screen.contains("import androidx.compose.ui.semantics.password"))
        assertTrue(screen.contains("contentDescription = \"Provider name\""))
        assertTrue(screen.contains("contentDescription = \"Provider API key\""))
        assertTrue(screen.contains("busy = validationPending"))
        assertTrue(screen.contains("val boundedQuery = settingsSecondaryBoundedQuery(query)"))
        assertTrue(screen.contains("query = boundedQuery"))
        assertFalse(screen.contains("val normalizedQuery = query.trim()"))
        assertTrue(screen.contains("settingsSecondarySectionMatches("))
        assertTrue(screen.contains("val visibleProviders = if (normalizedQuery.isBlank())"))
        assertTrue(models.contains("internal fun settingsSecondaryProviderMatches("))
        assertTrue(screen.contains("settingsSecondaryProviderMatches(it.name, normalizedQuery)"))
        assertFalse(screen.contains("settingsSecondaryNormalizedQuery(it.name).contains(normalizedQuery)"))
        assertFalse(screen.contains("normalizedQuery.isBlank() || developerMatches"))
        assertTrue(screen.contains("if (developerMatches || visibleProviders.isNotEmpty())"))
        assertFalse(screen.contains("any { it in normalizedQuery }"))
        assertTrue(screen.contains("tokens.spacing.card"))
        assertFalse(screen.contains("tokens.spacing.control"))
    }

    @Test
    fun restoredSettingsPersistAndRestoreMonotonicRequestIdentity() {
        val models = locateSettingsRoot().resolve("SettingsSecondaryModels.kt").readText()

        assertTrue(models.contains("val nextModelCheckRequestId: Long = 0"))
        assertTrue(models.contains("val nextCredentialValidationRequestId: Long = 0"))
        assertTrue(models.contains("fun restoreSettingsSecondary(persisted: SettingsSecondaryPersistedState)"))
        assertTrue(models.contains("nextModelCheckRequestId = persisted.nextModelCheckRequestId"))
        assertTrue(models.contains("nextCredentialValidationRequestId = persisted.nextCredentialValidationRequestId"))
        assertTrue(models.contains("nextModelCheckRequestId = nextModelCheckRequestId"))
        assertTrue(models.contains("nextCredentialValidationRequestId = nextCredentialValidationRequestId"))
        assertTrue(models.contains("data class CheckVoiceModel("))
        assertTrue(models.contains("val autoSave: AutoSave"))
        assertTrue(models.contains("val autoSave: AutoSave?"))
        assertTrue(models.contains("autoSave = SettingsSecondaryEffect.AutoSave(next.persisted())"))
        assertTrue(models.contains("val credential: ProviderApiKey"))
    }

    @Test
    fun voiceSearchKeywordsCoverVisibleControlsWithoutChangingProviderFiltering() {
        val screen = locateSettingsRoot().resolve("SettingsSecondaryScreen.kt").readText()

        val voiceSource = screen
            .substringAfter("val voiceMatches = settingsSecondarySectionMatches(", "")
            .substringBefore("val keyboardMatches = settingsSecondarySectionMatches(", "")
        val keywords = Regex("\"([^\"]+)\"").findAll(
            voiceSource.substringAfter("listOf(").substringBefore(")"),
        ).map { it.groupValues[1] }.toList()
        listOf(
            "voice",
            "engine",
            "model",
            "system",
            "system voice",
            "dictus",
            "dictusengine",
            "whisper",
            "microphone",
            "capture",
            "check model",
            "microphone permission",
            "hold to speak",
            "tap to toggle",
            "automatic",
        ).forEach { keyword ->
            assertTrue("Voice search must include visible term: $keyword", keywords.contains(keyword))
        }
        assertTrue(settingsSecondarySectionMatches(settingsSecondaryNormalizedQuery("check mod"), keywords))
        assertTrue(settingsSecondarySectionMatches(settingsSecondaryNormalizedQuery("permission"), keywords))
        assertTrue(settingsSecondarySectionMatches(settingsSecondaryNormalizedQuery("hold"), keywords))
        assertTrue(settingsSecondarySectionMatches(settingsSecondaryNormalizedQuery("tap"), keywords))
        assertTrue(settingsSecondarySectionMatches(settingsSecondaryNormalizedQuery("automatic"), keywords))

        val sectionQuery = settingsSecondaryNormalizedQuery("check model")
        assertTrue(settingsSecondarySectionMatches(sectionQuery, keywords))
        assertFalse(settingsSecondaryProviderMatches("Cloud", sectionQuery))
        assertTrue(settingsSecondaryProviderMatches("Check Model Cloud", sectionQuery))
        assertTrue(screen.contains("val visibleProviders = if (normalizedQuery.isBlank())"))
        assertTrue(screen.contains("settingsSecondaryProviderMatches(it.name, normalizedQuery)"))
        assertTrue(screen.contains("if (developerMatches || visibleProviders.isNotEmpty())"))
    }

    @Test
    fun validationGuardsDescriptorsBeforeReplacingValuesAndBothStatesSnapshotProviders() {
        val models = locateSettingsRoot().resolve("SettingsSecondaryModels.kt").readText()
        val validation = models.substringAfter("private fun boundedValidationMessage(")
        assertTrue(validation.substringBefore("val withoutSecrets").contains("for (hint in hints)"))
        assertTrue(validation.contains("!SAFE_LABELED_FEEDBACK.matches(withoutSecrets)"))
        assertTrue(models.contains("val snapshot = ArrayList(source)"))
        assertTrue(models.contains("return java.util.Collections.unmodifiableList(snapshot)"))
        listOf("SettingsSecondaryPersistedState", "SettingsSecondaryUiState").forEach { name ->
            val state = models.substringAfter("class $name", "").substringBefore("\n}")
            assertTrue(state.contains("val providers: List<ProviderUi> = snapshotProviders(providers)"))
            assertTrue(state.contains("providers: List<ProviderUi> = this.providers"))
        }
    }

    @Test
    fun allBackgroundControlsRespectThePortalBoundary() {
        val screen = locateSettingsRoot().resolve("SettingsSecondaryScreen.kt").readText()
        val page = screen.substringBefore("state.toast?.let")
        assertTrue(page.contains("if (state.isOverlayOpen) invisibleToUser()"))
        assertTrue(page.contains(".onPreviewKeyEvent { state.isOverlayOpen }"))
        assertTrue(page.contains(".verticalScroll(rememberScrollState(), enabled = !state.isOverlayOpen)"))
        assertTrue(page.substringAfter("OpenLessSearchField(").contains("enabled = !state.isOverlayOpen"))
        val sections = screen.substringAfter("private fun VoiceSettingsSection(")
            .substringBefore("private fun SettingsSecondarySection(")
        val buttons = sections.split("OpenLessSemanticButton(").drop(1)
        assertTrue(buttons.isNotEmpty())
        buttons.forEach { button ->
            val component = button.substringBefore("onClick =").substringAfter("OpenLessComponentState(", "").trimStart()
            assertTrue(component.startsWith("enabled = !state.isOverlayOpen,") || component.startsWith("enabled = enabled,"))
        }
        assertTrue(sections.contains("ProviderRow(provider, !state.isOverlayOpen, onIntent)"))
        sections.lineSequence().filter { it.trimStart().startsWith("SnapControl(") ||
            it.trimStart().startsWith("VoiceButtonPositionControl(")
        }.forEach { assertTrue(it.contains("enabled = !state.isOverlayOpen")) }
        assertFalse(screen.substringAfter("private fun BoxScope.CaptureMethodPortal").contains("!state.isOverlayOpen"))
    }

    @Test
    fun previewUsesTheSavedLevelWithoutClamping() {
        val screen = locateSettingsRoot().resolve("SettingsSecondaryScreen.kt").readText()
        val preview = screen.substringAfter("private fun DictusKeyboardPreview(").substringBefore("private val ColorBlue")
        assertTrue(preview.contains("val height = state.height.previewHeightDp.dp"))
        assertTrue(preview.contains("modifier.fillMaxWidth().height(height)"))
    }

    @Test
    fun longToastReservesAnIndependentActionRowBeforeMeasuringText() {
        val screen = locateSettingsRoot().resolve("SettingsSecondaryScreen.kt").readText()
        val toast = screen.substringAfter("private fun BoxScope.SettingsToast(").substringBefore("private fun CloseOverlayButton")
        val message = toast.substringAfter("Column(", "").substringBefore("Row(")
        assertTrue(message.contains("BasicText("))
        assertTrue(message.contains("Modifier.weight(1f, fill = false)"))
        assertTrue(message.contains("maxLines = 2"))
        assertTrue(message.contains("overflow = TextOverflow.Ellipsis"))
        val actions = toast.substringAfter("Row(", "")
        assertTrue(actions.contains("Modifier.weight(1f).testTag(SettingsSecondarySemantics.UNDO_DELETE)"))
        assertTrue(actions.contains("Modifier.weight(1f).testTag(SettingsSecondarySemantics.DISMISS_TOAST)"))
        assertTrue(actions.contains("onClick = onUndo"))
        assertTrue(actions.contains("onClick = onDismiss"))
        assertFalse(actions.contains("BasicText("))
    }

    @Test
    fun finalIdentityCheckPrecedesProviderPublication() {
        val models = locateSettingsRoot().resolve("SettingsSecondaryModels.kt").readText()
        val accepted = models.substringAfter("is SettingsSecondaryCredentialOutcome.Accepted ->", "")
        val beforeRow = accepted.substringBefore("val provider = ProviderUi(", "")
        val guard = beforeRow.substringAfter("admitProviderId(stableProviderId(draft))", "")
            .substringAfter("pending.credential.isEchoedIn(id)", "")
        assertTrue(guard.contains("pending.credential.isEchoedIn(draft.name)"))
        assertTrue(guard.contains("return rejectProviderIdentity("))
        val screen = locateSettingsRoot().resolve("SettingsSecondaryScreen.kt").readText()
        assertTrue(screen.substringAfter("state.providers.forEach { provider ->", "").contains("ProviderRow(provider,"))
        assertTrue(screen.contains("testTag(SettingsSecondarySemantics.provider(provider.id))"))
        assertFalse(beforeRow.contains("SettingsSecondaryEffect.AutoSave("))
    }

    @Test
    fun configurationActionsShareTheScrollableImeSafeViewport() {
        val screen = locateSettingsRoot().resolve("SettingsSecondaryScreen.kt").readText()
        val sheet = screen.substringAfter("private fun BoxScope.ProviderConfigurationSheet(", "")
            .substringBefore("private fun BoxScope.SettingsPortalSurface(")
        assertTrue(sheet.contains("SettingsPortalSurface(SettingsSecondarySemantics.PROVIDER_CONFIG, high = true)"))
        val feedback = sheet.substringAfter("SettingsSecondarySemantics.PROVIDER_VALIDATION", "").substringBefore("Row(")
        assertTrue(feedback.contains("maxLines = 3"))
        assertTrue(feedback.contains("overflow = TextOverflow.Ellipsis"))
        val actions = sheet.substringAfter("Row(", "")
        assertTrue(actions.contains("SettingsSecondaryIntent.CloseOverlay"))
        assertTrue(actions.contains("SettingsSecondaryIntent.ValidateProvider"))
        assertTrue(actions.contains("enabled = !validationPending"))
        assertTrue(sheet.contains("mutableStateOf<ProviderInput?>(null)"))
        assertTrue(sheet.contains("value = field?.text.orEmpty()"))
        assertTrue(sheet.contains("field = current"))
        assertTrue(sheet.contains("password()"))
        assertTrue(sheet.contains("visualTransformation = PasswordVisualTransformation()"))
        assertFalse(screen.contains("rememberSaveable"))
        assertFalse(screen.contains("revealForCredentialAdapter"))
        assertTrue(actions.contains("enabled = !validationPending && draft.hasCurrentEdit(field?.edit)"))
        assertTrue(actions.contains("if (!validationPending && draft.hasCurrentEdit(field?.edit))"))
        val portal = screen.substringAfter("private fun BoxScope.SettingsPortalSurface(", "")
            .substringBefore("private fun BoxScope.SettingsToast(")
        assertTrue(portal.contains(".imePadding()"))
        assertFalse(portal.contains("if (high) Modifier.imePadding()"))
        assertTrue(portal.contains("val viewport = Modifier.verticalScroll(rememberScrollState())"))
        assertTrue(portal.substringAfter(".then(viewport)", "").contains("content()"))
    }

    @Test
    fun retryAndCompletedNegativeHaveDifferentModelLabels() {
        val screen = locateSettingsRoot().resolve("SettingsSecondaryScreen.kt").readText()
        val model = screen.substringBefore("SettingsSecondarySemantics.MODEL_CHECK")
        assertTrue(model.contains("state.voice.model.retryableFailure -> \"Retry model check\""))
        assertTrue(model.contains("state.voice.model.checked -> \"Model unavailable\""))
        assertTrue(model.contains("state.voice.model.available -> \"Model ready\""))
        assertTrue(model.contains("busy = state.voice.model.checking"))
    }

    @Test
    fun snapAndPositionLabelsOnlyExtendKeyboardSearch() {
        val screen = locateSettingsRoot().resolve("SettingsSecondaryScreen.kt").readText()
        val keyboard = screen.substringAfter("val keyboardMatches = settingsSecondarySectionMatches(", "")
            .substringBefore("val developerMatches")
        assertTrue(screen.contains("BasicText(VOICE_BUTTON_POSITION_LABEL,"))
        assertTrue(keyboard.contains("settingsSecondaryNormalizedQuery(VOICE_BUTTON_POSITION_LABEL)"))
        assertEquals("Voice button position", VOICE_BUTTON_POSITION_LABEL)
        assertTrue(keyboard.contains("DictusSnapLevel.entries.map { settingsSecondaryNormalizedQuery(it.label) }"))
        assertTrue(keyboard.contains("DictusVoiceButtonPosition.entries.map { settingsSecondaryNormalizedQuery(it.label) }"))
        val positions = DictusVoiceButtonPosition.entries.map { settingsSecondaryNormalizedQuery(it.label) }
        assertEquals(listOf("left", "right"), positions)
        val labels = DictusSnapLevel.entries.map { settingsSecondaryNormalizedQuery(it.label) } + positions
        assertTrue(settingsSecondarySectionMatches("maxim", labels))
        labels.forEach { label ->
            assertTrue(settingsSecondarySectionMatches(label, labels))
            assertFalse(settingsSecondaryProviderMatches("Cloud", label))
            assertTrue(settingsSecondaryProviderMatches("Cloud $label", label))
        }
        assertFalse(settingsSecondarySectionMatches("cloud", labels))
        assertTrue(screen.contains("settingsSecondaryProviderMatches(it.name, normalizedQuery)"))
    }

    @Test
    fun pickerAndCaptureCancelRemainInsideTheScrollablePortal() {
        val screen = locateSettingsRoot().resolve("SettingsSecondaryScreen.kt").readText()
        val capture = screen.substringAfter("private fun BoxScope.CaptureMethodPortal(", "")
            .substringBefore("private fun BoxScope.ProviderPickerPortal(")
        val picker = screen.substringAfter("private fun BoxScope.ProviderPickerPortal(", "")
            .substringBefore("private fun BoxScope.ProviderConfigurationSheet(")
        assertTrue(capture.substringAfter("SettingsPortalSurface(SettingsSecondarySemantics.CAPTURE_METHOD_PORTAL)", "")
            .contains("CloseOverlayButton(onIntent)"))
        assertTrue(picker.substringAfter("SettingsPortalSurface(SettingsSecondarySemantics.PROVIDER_PICKER)", "")
            .contains("SettingsSecondaryIntent.CancelProviderPicker"))
        val portal = screen.substringAfter("private fun BoxScope.SettingsPortalSurface(", "")
            .substringBefore("private fun BoxScope.SettingsToast(")
        assertTrue(portal.substringAfter(".imePadding()", "")
            .substringAfter("val viewport = Modifier.verticalScroll(rememberScrollState())", "")
            .substringAfter(".then(viewport)", "").contains("content()"))
    }

    @Test
    fun engineChangeUsesToastOwnershipNotNotificationText() {
        val models = locateSettingsRoot().resolve("SettingsSecondaryModels.kt").readText()
        val selection = models.substringAfter("is SettingsSecondaryIntent.SelectVoiceEngine ->", "")
            .substringBefore("SettingsSecondaryIntent.CheckVoiceModel ->")
        assertTrue(selection.contains("engineChanged && state.modelToast"))
        assertTrue(selection.contains("state.copy(toast = null)"))
        assertTrue(models.contains("if (preserveNewerProviderRemoval) next else next.withModelToast(feedback)"))
        assertTrue(models.contains("if (preserveNewerProviderRemoval) next else next.withModelToast(message)"))
    }

    @Test
    fun echoAndRejectionChecksShareFullCaseMappingsAndClosedRetryGrammar() {
        val models = locateSettingsRoot().resolve("SettingsSecondaryModels.kt").readText()
        assertTrue(models.contains("internal fun revealForCredentialAdapter(): String = value"))
        assertTrue(models.contains("Normalizer.normalize(text, Normalizer.Form.NFD)"))
        assertTrue(models.contains("Normalizer.normalize(decomposed.lowercase().uppercase(), Normalizer.Form.NFD)"))
        assertTrue(models.contains("uppercase(DOT_LOCALE) == lower.uppercase(DOT_LOCALE)"))
        assertTrue(models.contains("mapped.filterIndexed { index, _ -> index !in optional }"))
        assertTrue(models.contains("evidence.codePointCount(0, evidence.length) < MIN_LENGTH / 2"))
        assertTrue(models.contains("when (Character.getType(point))"))
        assertTrue(models.contains("expandedFirst(text: String): String = folded(text.uppercase())"))
        assertTrue(models.contains("setOf(folded(text), expandedFirst(text))"))
        val guard = models.substringAfter("private fun containsForm(", "").substringBefore("internal fun redactFrom")
        assertTrue(guard.contains("val fields = comparisonForms(text)"))
        assertTrue(guard.contains("fields.any { field -> targets.any { target -> field.contains(target) } }"))
        val beforeBases = guard.substringBefore("val needle = bases(target)")
        assertTrue(beforeBases.contains("val projectedFields = fields.map(::withoutDots)"))
        assertTrue(beforeBases.contains("val projectedTargets = targets.mapNotNull(::dotlessTarget)"))
        assertTrue(beforeBases.contains("projectedTargets.any { key -> projectedFields.any { it.contains(key) } }"))
        val projection = guard.substringAfter("for (target in targets)", "")
        assertTrue(projection.contains("val needle = bases(target)"))
        assertTrue(projection.contains("for (field in fields)"))
        assertFalse(projection.contains("needle.codePointCount(0, needle.length) > 1"))
        assertTrue(projection.contains("if (hasMarkedSpan(field, target, needle)) return true"))
        assertTrue(projection.contains("val minimumDots = dots - optionalDots(target).size"))
        assertTrue(projection.contains("if (foundDots - optionalCount > dots && !outerRun) break"))
        assertTrue(projection.contains("needle.codePointAt(matched) != point"))
        assertTrue(projection.contains("if (count <= (required[point] ?: 0))"))
        assertTrue(projection.contains("matched == needle.length && remaining == 0 && foundDots >= minimumDots"))
        assertFalse(projection.contains("field.length - haystack.length"))
        assertFalse(projection.contains("MIN_LENGTH"))
        val matcher = models.substringAfter("private fun matchingSpans(").substringBefore("internal fun isEchoedIn")
        assertFalse(matcher.contains("bases("))
        assertTrue(models.contains("if (!isMark(point)) append(mapped, index, next)"))
        assertTrue(models.contains("containsForm(text, targets) || echoSpans(text, targets)?.isEmpty() != true"))
        assertTrue(models.contains("val targets = comparisonForms(value)"))
        assertTrue(models.contains("val spans = echoSpans(message, targets) ?: return VALIDATION_FALLBACK"))
        assertTrue(models.contains("matchingSpans(text, target, ::folded) ?: return null"))
        assertTrue(models.contains("matchingSpans(text, target, ::expandedFirst) ?: return null"))
        assertTrue(models.contains("weight(fold(text.substring(index, next)))"))
        assertTrue(models.contains("start = text.offsetByCodePoints(start, 1)"))
        assertTrue(models.contains("budget -= candidate - start"))
        assertTrue(models.contains("if (budget < 0) return null"))
        assertTrue(models.contains("val expected = dotlessTarget(target)"))
        assertTrue(models.contains("val mapped = fold(text.substring(start, candidate))"))
        assertTrue(models.contains("mapped == target || (expected != null && withoutDots(mapped) == expected)"))
        assertTrue(models.contains("if (span.first < copied) return VALIDATION_FALLBACK"))
        assertTrue(models.contains("if (containsForm(result, targets)) return VALIDATION_FALLBACK"))
        assertTrue(models.contains("if (isEchoedIn(redacted)) VALIDATION_FALLBACK"))
        assertTrue(models.contains("[0-9]{1,8} ?(?:ms|milliseconds?)"))
        assertTrue(models.contains("[0-9]{1,3} ?(?:s|sec|seconds?|min|minutes?|hours?)"))
        assertTrue(models.contains("hints.none() && SAFE_NETWORK_RETRY.matches(redacted)"))
        assertTrue(models.contains("val safeNetworkRetry = closedRetry && withoutSecrets == redacted"))
        assertTrue(models.contains("!safeNetworkRetry && !SAFE_LABELED_FEEDBACK.matches(withoutSecrets)"))
    }

    @Test
    fun admissionBoundsPrecedeScanningAndFallbackSelection() {
        val models = locateSettingsRoot().resolve("SettingsSecondaryModels.kt").readText()
        val row = models.substringAfter("data class ProviderUi(", "").substringBefore("\n}")
        val idLimit = row.indexOf("require(id.length <= 2 * SETTINGS_SECONDARY_MAX_PROVIDER_ID_CODE_POINTS)")
        val nameLimit = row.indexOf("require(name.length <= 2 * SETTINGS_SECONDARY_MAX_PROVIDER_NAME_CODE_POINTS)")
        assertTrue(idLimit >= 0 && nameLimit >= 0)
        val boundsEnd = maxOf(idLimit, nameLimit)
        for (scan in listOf(".isNotBlank(", ".isBlank(", ".trim(", ".codePointCount(")) {
            assertTrue(row.indexOf(scan) == -1 || row.indexOf(scan) > boundsEnd)
        }
        for (field in listOf("id", "name")) {
            assertTrue(row.indexOf("$field.isNotBlank()") > boundsEnd)
            assertTrue(row.indexOf("$field.codePointCount(0, $field.length)") > boundsEnd)
        }
        val admission = models.substringAfter("internal fun admitProviderId(", "").substringBefore("\n}")
        val ceiling = admission.indexOf("id.length > 2 * SETTINGS_SECONDARY_MAX_PROVIDER_ID_CODE_POINTS")
        val count = admission.indexOf("id.codePointCount(0, id.length)")
        assertTrue(ceiling >= 0 && count > ceiling)
        assertTrue(admission.indexOf("id.isBlank()") > count && admission.indexOf("id.trim()") > count)
        val prefix = models.substringAfter("internal fun String.takeCodePoints(", "").substringBefore("\n}")
        assertFalse(prefix.contains("codePointCount"))
        assertTrue(prefix.contains("repeat(maxCodePoints)"))
        assertTrue(models.contains("value?.takeCodePoints(SETTINGS_SECONDARY_MAX_VALIDATION_MESSAGE_CODE_POINTS)?.takeUnless { it.isBlank() }"))
        assertTrue(models.contains("return boundedCompletedModelCheckMessage(value) ?: fallback"))
    }

    private fun locateSettingsRoot(): Path {
        val cwd = Path.of(System.getProperty("user.dir")).toAbsolutePath().normalize()
        return generateSequence(cwd) { it.parent }
            .map { it.resolve("app/src/main/java/com/openless/app/mainui/compose/secondary/settings") }
            .firstOrNull { Files.isDirectory(it) }
            ?: error("Cannot locate settings secondary source root from $cwd")
    }
}

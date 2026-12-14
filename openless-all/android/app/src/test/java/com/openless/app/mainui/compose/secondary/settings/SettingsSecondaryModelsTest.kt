package com.openless.app.mainui.compose.secondary.settings

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class SettingsSecondaryModelsTest {
    @Test
    fun voiceChangesAutoSaveAndCapturePortalSelectionClosesPortal() {
        val voice = reduceSettingsSecondary(
            SettingsSecondaryUiState(),
            SettingsSecondaryIntent.SelectVoiceEngine(VoiceEngine.DICTUS),
        )
        assertEquals(VoiceEngine.DICTUS, voice.state.voice.engine)
        assertTrue(voice.effect is SettingsSecondaryEffect.AutoSave)

        val portal = reduceSettingsSecondary(
            voice.state,
            SettingsSecondaryIntent.OpenCaptureMethodPortal,
        )
        val selected = reduceSettingsSecondary(
            portal.state,
            SettingsSecondaryIntent.SelectCaptureMethod(CaptureMethod.AUTOMATIC),
        )
        assertEquals(CaptureMethod.AUTOMATIC, selected.state.voice.captureMethod)
        assertEquals(SettingsSecondaryOverlay.None, selected.state.overlay)
    }

    @Test
    fun keyboardResetRestoresFourStepDictusContractInPlace() {
        val changed = reduceSettingsSecondary(
            SettingsSecondaryUiState(),
            SettingsSecondaryIntent.SetKeyboardHeight(DictusSnapLevel.HIGH),
        ).state
        val reset = reduceSettingsSecondary(changed, SettingsSecondaryIntent.ResetKeyboard)
        assertEquals(KeyboardSettingsState.DEFAULT, reset.state.keyboard)
        assertEquals(DictusSnapLevel.entries.size, SettingsSecondaryStaticContract().keyboardSnapCount)
        assertTrue(reset.effect is SettingsSecondaryEffect.AutoSave)
    }

    @Test
    fun modelCheckUsesTypedEffectAndConfirmedOutcomeUpdatesInPlace() {
        val checking = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.CheckVoiceModel)
        assertTrue(checking.state.voice.model.checking)
        assertEquals(SettingsSecondaryEffect.CheckVoiceModel, checking.effect)
        val completed = reduceSettingsSecondary(
            checking.state,
            SettingsSecondaryIntent.ModelCheckCompleted(SettingsSecondaryModelCheckOutcome.Completed(true)),
        )
        assertTrue(completed.state.voice.model.available)
        assertFalse(completed.state.voice.model.checking)
        assertEquals("Model is ready", completed.state.toast)
    }

    @Test
    fun modelCheckBoundsUntrustedMessagesBeforeStateInsertion() {
        val checking = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.CheckVoiceModel)
        val completed = reduceSettingsSecondary(
            checking.state,
            SettingsSecondaryIntent.ModelCheckCompleted(
                SettingsSecondaryModelCheckOutcome.Completed(
                    available = false,
                    message = "x".repeat(SETTINGS_SECONDARY_MAX_VALIDATION_MESSAGE_CODE_POINTS + 1),
                ),
            ),
        )
        assertEquals(
            SETTINGS_SECONDARY_MAX_VALIDATION_MESSAGE_CODE_POINTS,
            completed.state.voice.model.message!!.codePointCount(0, completed.state.voice.model.message.length),
        )
        assertEquals(
            SETTINGS_SECONDARY_MAX_VALIDATION_MESSAGE_CODE_POINTS,
            completed.state.toast!!.codePointCount(0, completed.state.toast.length),
        )
    }

    @Test
    fun providerQueryBoundUsesCodePointsWithoutSplittingSupplementaryCharacters() {
        val source = "a".repeat(SETTINGS_SECONDARY_MAX_QUERY_CODE_POINTS - 1) + "😀"
        val bounded = source.takeCodePoints(SETTINGS_SECONDARY_MAX_QUERY_CODE_POINTS)
        assertEquals(SETTINGS_SECONDARY_MAX_QUERY_CODE_POINTS, bounded.codePointCount(0, bounded.length))
        assertFalse(bounded.toCharArray().lastOrNull()?.isHighSurrogate == true)
    }

    @Test
    fun providerDeleteAndUndoUseTypedEffectsWithoutInventingUnknownIds() {
        val provider = ProviderUi("asr:one", "One", ProviderKind.ASR)
        val initial = SettingsSecondaryUiState(providers = listOf(provider))
        val unknown = reduceSettingsSecondary(initial, SettingsSecondaryIntent.DeleteProvider("missing"))
        assertEquals(initial, unknown.state)
        assertNull(unknown.effect)

        val deleted = reduceSettingsSecondary(initial, SettingsSecondaryIntent.DeleteProvider(provider.id))
        assertTrue(deleted.state.providers.isEmpty())
        assertTrue(deleted.effect is SettingsSecondaryEffect.DeleteProvider)
        val restored = reduceSettingsSecondary(deleted.state, SettingsSecondaryIntent.UndoDeleteProvider)
        assertEquals(listOf(provider), restored.state.providers)
        assertEquals(SettingsSecondaryEffect.RestoreProvider, restored.effect)
    }

    @Test
    fun providerPickerPreservesDraftAndSelectionChangesKind() {
        val opened = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.OpenProviderConfiguration(null))
        val picked = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.OpenProviderPicker)
        assertTrue(picked.state.overlay is SettingsSecondaryOverlay.ProviderPickerPortal)
        val selected = reduceSettingsSecondary(picked.state, SettingsSecondaryIntent.SelectProviderKind(ProviderKind.LLM))
        assertEquals(ProviderKind.LLM, (selected.state.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft.kind)
    }

    @Test
    fun providerValidationRejectsBlankOrShortSecretsAndCancelClosesSheet() {
        val opened = reduceSettingsSecondary(
            SettingsSecondaryUiState(),
            SettingsSecondaryIntent.OpenProviderConfiguration(null),
        )
        val invalid = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.ValidateProvider)
        val draft = (invalid.state.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft
        assertEquals("Provider name is required.", draft.validationMessage)
        assertNull(invalid.effect)

        val named = reduceSettingsSecondary(invalid.state, SettingsSecondaryIntent.SetProviderName("Cloud"))
        val shortKey = reduceSettingsSecondary(named.state, SettingsSecondaryIntent.SetProviderApiKey("secret"))
        val rejected = reduceSettingsSecondary(shortKey.state, SettingsSecondaryIntent.ValidateProvider)
        assertEquals("Enter a valid API key.", (rejected.state.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft.validationMessage)
        assertNull(rejected.effect)

        val cancelled = reduceSettingsSecondary(rejected.state, SettingsSecondaryIntent.CloseOverlay)
        assertEquals(SettingsSecondaryOverlay.None, cancelled.state.overlay)
    }

    @Test
    fun acceptedCredentialClosesSheetAutosavesAndNeverExposesSecret() {
        val opened = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.OpenProviderConfiguration(null))
        val named = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.SetProviderName("Cloud"))
        val keyed = reduceSettingsSecondary(named.state, SettingsSecondaryIntent.SetProviderApiKey("secret-value"))
        val pending = reduceSettingsSecondary(keyed.state, SettingsSecondaryIntent.ValidateProvider)
        val effect = pending.effect as SettingsSecondaryEffect.Platform
        val credential = (effect.intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential).credential
        assertEquals("<redacted-credential>", credential.toString())
        val request = (effect.intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential)
        val accepted = reduceSettingsSecondary(
            pending.state,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                requestId = request.requestId,
                draft = request.draft,
                outcome = SettingsSecondaryCredentialOutcome.Accepted(null),
            ),
        )
        assertEquals(SettingsSecondaryOverlay.None, accepted.state.overlay)
        assertEquals("Cloud", accepted.state.providers.single().name)
        assertTrue(accepted.effect is SettingsSecondaryEffect.AutoSave)
        assertFalse(accepted.state.providers.single().name.contains("secret"))
    }

    @Test
    fun acceptedCredentialPreservesDisabledExistingProviderAndItsPosition() {
        val first = ProviderUi("asr:first", "First", ProviderKind.ASR)
        val existing = ProviderUi("llm:cloud", "Old cloud", ProviderKind.LLM, enabled = false)
        val opened = reduceSettingsSecondary(
            SettingsSecondaryUiState(providers = listOf(first, existing)),
            SettingsSecondaryIntent.OpenProviderConfiguration(existing.id),
        )
        val named = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.SetProviderName("Cloud"))
        val keyed = reduceSettingsSecondary(named.state, SettingsSecondaryIntent.SetProviderApiKey("secret-value"))
        val pending = reduceSettingsSecondary(keyed.state, SettingsSecondaryIntent.ValidateProvider)
        val request = (pending.effect as SettingsSecondaryEffect.Platform).intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential
        val accepted = reduceSettingsSecondary(
            pending.state,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                requestId = request.requestId,
                draft = request.draft,
                outcome = SettingsSecondaryCredentialOutcome.Accepted(existing.id),
            ),
        )
        assertEquals(listOf(first.id, existing.id), accepted.state.providers.map { it.id })
        assertFalse(accepted.state.providers[1].enabled)
        assertTrue(accepted.state.providers[1].configured)
    }

    @Test
    fun lateCredentialCompletionCannotMutateAReopenedOrChangedDraft() {
        val opened = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.OpenProviderConfiguration(null))
        val named = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.SetProviderName("Cloud"))
        val keyed = reduceSettingsSecondary(named.state, SettingsSecondaryIntent.SetProviderApiKey("secret-value"))
        val pending = reduceSettingsSecondary(keyed.state, SettingsSecondaryIntent.ValidateProvider)
        val request = (pending.effect as SettingsSecondaryEffect.Platform).intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential
        val reopened = reduceSettingsSecondary(pending.state, SettingsSecondaryIntent.CloseOverlay)
        val successor = reduceSettingsSecondary(reopened.state, SettingsSecondaryIntent.OpenProviderConfiguration(null))
        val late = reduceSettingsSecondary(
            successor.state,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                requestId = request.requestId,
                draft = request.draft,
                outcome = SettingsSecondaryCredentialOutcome.Accepted(null),
            ),
        )
        assertEquals(successor.state, late.state)
        assertNull(late.effect)
    }

    @Test
    fun rejectionAndProviderNameBoundsAreSafeForUnicodeAndUntrustedText() {
        val name = "😀".repeat(SETTINGS_SECONDARY_MAX_PROVIDER_NAME_CODE_POINTS + 1)
        val opened = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.OpenProviderConfiguration(null))
        val named = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.SetProviderName(name))
        val draft = (named.state.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft
        assertEquals(SETTINGS_SECONDARY_MAX_PROVIDER_NAME_CODE_POINTS, draft.name.codePointCount(0, draft.name.length))
        assertTrue(draft.name.toCharArray().lastOrNull()?.isHighSurrogate != true)

        val keyed = reduceSettingsSecondary(named.state, SettingsSecondaryIntent.SetProviderApiKey("secret-value"))
        val pending = reduceSettingsSecondary(keyed.state, SettingsSecondaryIntent.ValidateProvider)
        val request = (pending.effect as SettingsSecondaryEffect.Platform).intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential
        val rejected = reduceSettingsSecondary(
            pending.state,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                requestId = request.requestId,
                draft = request.draft,
                outcome = SettingsSecondaryCredentialOutcome.Rejected("x".repeat(1000)),
            ),
        )
        val rejectedDraft = (rejected.state.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft
        assertEquals(SETTINGS_SECONDARY_MAX_VALIDATION_MESSAGE_CODE_POINTS, rejected.state.toast!!.codePointCount(0, rejected.state.toast.length))
        assertEquals(SETTINGS_SECONDARY_MAX_VALIDATION_MESSAGE_CODE_POINTS, rejectedDraft.validationMessage!!.codePointCount(0, rejectedDraft.validationMessage.length))
    }

    @Test
    fun undoRestoresOriginalIndexAndDismissInvalidatesUndoTarget() {
        val first = ProviderUi("asr:first", "First", ProviderKind.ASR)
        val middle = ProviderUi("llm:middle", "Middle", ProviderKind.LLM, enabled = false)
        val last = ProviderUi("omni:last", "Last", ProviderKind.OMNI)
        val deleted = reduceSettingsSecondary(
            SettingsSecondaryUiState(providers = listOf(first, middle, last)),
            SettingsSecondaryIntent.DeleteProvider(middle.id),
        )
        val restored = reduceSettingsSecondary(deleted.state, SettingsSecondaryIntent.UndoDeleteProvider)
        assertEquals(listOf(first.id, middle.id, last.id), restored.state.providers.map { it.id })
        assertFalse(restored.state.providers[1].enabled)
        val dismissed = reduceSettingsSecondary(deleted.state, SettingsSecondaryIntent.DismissToast)
        assertNull(dismissed.state.lastDeletedProvider)
        assertEquals(dismissed.state, reduceSettingsSecondary(dismissed.state, SettingsSecondaryIntent.UndoDeleteProvider).state)
    }

    private fun pendingCredentialValidation(): Pair<SettingsSecondaryUiState, SettingsSecondaryPlatformIntent.ValidateProviderCredential> {
        val opened = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.OpenProviderConfiguration(null))
        val named = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.SetProviderName("Cloud"))
        val keyed = reduceSettingsSecondary(named.state, SettingsSecondaryIntent.SetProviderApiKey("secret-value"))
        val pending = reduceSettingsSecondary(keyed.state, SettingsSecondaryIntent.ValidateProvider)
        val request = (pending.effect as SettingsSecondaryEffect.Platform).intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential
        return pending.state to request
    }

    @Test
    fun acceptedCredentialRejectsBlankOrOversizedProviderIdentityBeforeStateInsertion() {
        val (pendingState, request) = pendingCredentialValidation()
        listOf(
            "",
            "   ",
            " padded-identity",
            "line\nbreak",
            "x".repeat(SETTINGS_SECONDARY_MAX_PROVIDER_ID_CODE_POINTS + 1),
        ).forEach { rejectedId ->
            val rejected = reduceSettingsSecondary(
                pendingState,
                SettingsSecondaryIntent.CredentialValidationCompleted(
                    requestId = request.requestId,
                    draft = request.draft,
                    outcome = SettingsSecondaryCredentialOutcome.Accepted(rejectedId),
                ),
            )
            assertTrue(rejected.state.providers.isEmpty())
            assertNull(rejected.effect)
            assertFalse(rejected.state.saving)
            assertEquals("Provider identity was rejected.", rejected.state.toast)
            val overlay = rejected.state.overlay as SettingsSecondaryOverlay.ProviderConfiguration
            assertEquals("Provider identity was rejected.", overlay.draft.validationMessage)
        }
    }

    @Test
    fun acceptedCredentialStillAdmitsABoundedProviderIdentity() {
        val (pendingState, request) = pendingCredentialValidation()
        val accepted = reduceSettingsSecondary(
            pendingState,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                requestId = request.requestId,
                draft = request.draft,
                outcome = SettingsSecondaryCredentialOutcome.Accepted("asr:cloud-1"),
            ),
        )
        assertEquals("asr:cloud-1", accepted.state.providers.single().id)
        assertEquals(SettingsSecondaryOverlay.None, accepted.state.overlay)
        assertTrue(accepted.effect is SettingsSecondaryEffect.AutoSave)
    }

    @Test
    fun providerIdentityModelBoundaryRejectsBlankAndOversizedIds() {
        assertThrows(IllegalArgumentException::class.java) { ProviderUi("  ", "One", ProviderKind.ASR) }
        assertThrows(IllegalArgumentException::class.java) {
            ProviderUi("x".repeat(SETTINGS_SECONDARY_MAX_PROVIDER_ID_CODE_POINTS + 1), "One", ProviderKind.ASR)
        }
    }

    @Test
    fun searchQueryBoundsDisplayAndFilterOnTheSameCodePointPrefix() {
        val raw = "a".repeat(SETTINGS_SECONDARY_MAX_QUERY_CODE_POINTS - 1) + "😀" + "b".repeat(64)
        val bounded = settingsSecondaryBoundedQuery(raw)
        val expanded = settingsSecondaryNormalizedQuery("İ".repeat(SETTINGS_SECONDARY_MAX_QUERY_CODE_POINTS))
        assertEquals(SETTINGS_SECONDARY_MAX_QUERY_CODE_POINTS, bounded.codePointCount(0, bounded.length))
        assertTrue(bounded.endsWith("😀"))
        assertEquals(bounded.trim().lowercase(), settingsSecondaryNormalizedQuery(raw))
        assertEquals(SETTINGS_SECONDARY_MAX_QUERY_CODE_POINTS, expanded.codePointCount(0, expanded.length))
    }
}

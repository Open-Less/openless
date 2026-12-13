package com.openless.app.mainui.compose.secondary.settings

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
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
        val accepted = reduceSettingsSecondary(
            pending.state,
            SettingsSecondaryIntent.CredentialValidationCompleted(SettingsSecondaryCredentialOutcome.Accepted(null)),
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
        val accepted = reduceSettingsSecondary(
            pending.state,
            SettingsSecondaryIntent.CredentialValidationCompleted(SettingsSecondaryCredentialOutcome.Accepted(existing.id)),
        )
        assertEquals(listOf(first.id, existing.id), accepted.state.providers.map { it.id })
        assertFalse(accepted.state.providers[1].enabled)
        assertTrue(accepted.state.providers[1].configured)
    }
}

package com.openless.app.mainui.compose.screens.settings

import com.openless.app.mainui.screens.NativeSettings
import com.openless.app.mainui.screens.NativeSettingsSnapshot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SettingsModelsTest {
    private fun snapshot(revision: Long = 7L) = SettingsSnapshot(
        theme = SettingsThemeMode.SYSTEM,
        retentionDays = 30,
        debugAudio = false,
        revision = revision,
    )

    @Test
    fun typedSaveRequestContainsOnlyChangedFields() {
        val current = snapshot()
        val state = SettingsUiState.ready(current).copy(
            draft = SettingsDraft(
                baseRevision = current.revision,
                theme = current.theme,
                retentionDaysText = "90",
                debugAudio = true,
            ),
        )

        val request = state.saveRequest()

        assertEquals(
            SettingsSaveRequest(
                expectedRevision = 7L,
                edits = SettingsEdits(retentionDays = 90, debugAudio = true),
            ),
            request,
        )
        assertTrue(state.canEdit)
    }

    @Test
    fun saveIntentEmitsTypedEffectAndEntersSavingState() {
        val current = snapshot()
        val state = SettingsUiState.ready(current).copy(
            draft = SettingsDraft(current.revision, SettingsThemeMode.DARK, "30", false),
        )

        val reduction = reduceSettings(state, SettingsIntent.Save)

        assertEquals(SettingsFeedback.Saving, reduction.state.feedback)
        assertEquals(
            SettingsEffect.Save(
                SettingsSaveRequest(7L, SettingsEdits(theme = SettingsThemeMode.DARK)),
            ),
            reduction.effect,
        )
    }

    @Test
    fun invalidAndOverlongRetentionInputFailsClosed() {
        val state = SettingsUiState.ready(snapshot())
        val edited = reduceSettings(
            state,
            SettingsIntent.SetRetentionDaysText("999999999999999"),
        ).state

        assertEquals("9999999999", edited.draft?.retentionDaysText)
        val reduction = reduceSettings(edited, SettingsIntent.Save)
        assertEquals(
            SettingsFeedback.ValidationError("Retention days must be a non-negative integer."),
            reduction.state.feedback,
        )
        assertNull(reduction.effect)
    }

    @Test
    fun staleDraftProducesRevisionConflictWithoutDispatch() {
        val current = snapshot()
        val stale = SettingsUiState.ready(current).copy(
            draft = SettingsDraft(6L, SettingsThemeMode.DARK, "90", true),
        )

        val reduction = reduceSettings(stale, SettingsIntent.Save)

        assertEquals(SettingsFeedback.RevisionConflict(6L, 7L), reduction.state.feedback)
        assertNull(reduction.effect)
    }

    @Test
    fun successfulSaveResetsDraftAndRejectsUnverifiableRevision() {
        val current = snapshot()
        val edited = SettingsUiState.ready(current).copy(
            draft = SettingsDraft(current.revision, SettingsThemeMode.DARK, "90", true),
        )
        val next = snapshot(8L).copy(theme = SettingsThemeMode.DARK, retentionDays = 90, debugAudio = true)

        val saved = applySettingsSaveOutcome(edited, SettingsSaveOutcome.Success(next))
        assertEquals(SettingsFeedback.Saved(8L), saved.feedback)
        assertEquals(SettingsDraft.from(next), saved.draft)

        val unverifiable = applySettingsSaveOutcome(
            edited,
            SettingsSaveOutcome.Success(current),
        )
        assertEquals(
            SettingsFeedback.Uncertain(
                "Save response did not reflect the requested settings; reload before retrying.",
            ),
            unverifiable.feedback,
        )
    }

    @Test
    fun newerSaveRevisionWithStaleValuesDoesNotReportSavedOrDropDraft() {
        val current = snapshot()
        val edited = SettingsUiState.ready(current).copy(
            draft = SettingsDraft(current.revision, SettingsThemeMode.DARK, "90", true),
        )
        val newerButStale = current.copy(revision = 8L)

        val result = applySettingsSaveOutcome(
            edited,
            SettingsSaveOutcome.Success(newerButStale),
        )

        assertEquals(
            SettingsFeedback.Uncertain(
                "Save response did not reflect the requested settings; reload before retrying.",
            ),
            result.feedback,
        )
        assertEquals(edited.draft, result.draft)
        assertEquals(current, result.snapshot)
    }

    @Test
    fun restoredDraftIsKeptOnlyWhenItsRevisionStillMatches() {
        val draft = SettingsDraft(7L, SettingsThemeMode.DARK, "90", true)
        val restored = reduceSettings(
            SettingsUiState(),
            SettingsIntent.Restore(SettingsRestoration(draft)),
        ).state

        val sameRevision = applySettingsLoadOutcome(
            restored,
            SettingsLoadOutcome.Success(snapshot(7L)),
        )
        assertEquals(draft, sameRevision.draft)
        assertEquals(SettingsFeedback.Idle, sameRevision.feedback)

        val newRevision = applySettingsLoadOutcome(
            restored,
            SettingsLoadOutcome.Success(snapshot(8L)),
        )
        assertEquals(SettingsFeedback.RevisionConflict(7L, 8L), newRevision.feedback)
        assertEquals(8L, newRevision.draft?.baseRevision)
    }

    @Test
    fun nativeUnknownThemeDoesNotBecomeAnInventedUiValue() {
        val native = NativeSettingsSnapshot(
            preferences = NativeSettings("future-theme", 30, false),
            revision = 7L,
        )

        assertNull(native.toSettingsSnapshotOrNull())
        assertFalse(SettingsThemeMode.values().any { it.wireValue == "future-theme" })
    }
}

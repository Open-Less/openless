package com.openless.app.mainui.compose.screens.settings

import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import com.openless.app.mainui.compose.foundation.OpenLessTheme
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

class SettingsScreenSemanticsTest {
    @get:Rule
    val composeTestRule = createComposeRule()

    private val snapshot = SettingsSnapshot(
        theme = SettingsThemeMode.SYSTEM,
        retentionDays = 30,
        debugAudio = false,
        revision = 7L,
    )

    @Test
    fun formRendersTypedThemeAndDebugAudioIntents() {
        val intents = mutableListOf<SettingsIntent>()
        composeTestRule.setContent {
            OpenLessTheme {
                SettingsScreen(SettingsUiState.ready(snapshot), intents::add)
            }
        }

        onNodeWithTag(SettingsSemantics.theme(SettingsThemeMode.DARK)).performClick()
        onNodeWithTag(SettingsSemantics.DEBUG_AUDIO).performClick()

        assertEquals(
            listOf(
                SettingsIntent.SetTheme(SettingsThemeMode.DARK),
                SettingsIntent.SetDebugAudio(true),
            ),
            intents,
        )
    }

    @Test
    fun saveButtonEmitsTypedSaveIntentOnlyForAChangedDraft() {
        val intents = mutableListOf<SettingsIntent>()
        val state = SettingsUiState.ready(snapshot).copy(
            draft = SettingsDraft(7L, SettingsThemeMode.DARK, "60", true),
        )
        composeTestRule.setContent {
            OpenLessTheme { SettingsScreen(state, intents::add) }
        }

        onNodeWithTag(SettingsSemantics.SAVE)
            .assertIsEnabled()
            .performClick()

        assertEquals(listOf(SettingsIntent.Save), intents)
    }

    @Test
    fun revisionConflictFeedbackIsVisibleAndStable() {
        val state = SettingsUiState.ready(snapshot).copy(
            feedback = SettingsFeedback.RevisionConflict(6L, 7L),
        )
        composeTestRule.setContent {
            OpenLessTheme { SettingsScreen(state, onIntent = {}) }
        }

        onNodeWithTag(SettingsSemantics.FEEDBACK)
            .assertTextEquals("Settings changed elsewhere. Reload before saving this draft.")
    }
}

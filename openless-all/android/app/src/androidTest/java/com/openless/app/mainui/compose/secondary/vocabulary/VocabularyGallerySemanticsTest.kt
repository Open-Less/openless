package com.openless.app.mainui.compose.secondary.vocabulary

import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createComposeRule
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

class VocabularyGallerySemanticsTest {
    @get:Rule val compose = createComposeRule()
    private val state = mutableStateOf(VocabularySecondaryState.open(listOf(
        VocabularyWord("first", "Alpha"), VocabularyWord("second", "Beta"),
    ), total = 2))

    private fun mount() {
        compose.setContent {
            OpenLessTheme {
                VocabularySecondary(state.value) { state.value = state.value.reduce(it).state }
            }
        }
    }

    @Test fun emptyMenuHasAccessibleCancelWhileBackgroundIsDisabled() {
        state.value = VocabularySecondaryState.open(emptyList(), total = 0)
        mount()
        compose.onNodeWithContentDescription("Vocabulary menu").performClick()
        compose.onNodeWithText("Select words").assertIsNotEnabled()
        compose.onNodeWithText("Sync to keyboard").assertIsNotEnabled()
        compose.onNodeWithText("Clear dictionary").assertIsNotEnabled()
        compose.onNodeWithContentDescription("Add word", useUnmergedTree = true).assertIsNotEnabled()
        compose.onNodeWithText("Cancel").assertHasClickAction().assertIsEnabled().performClick()
        compose.onNodeWithText("Cancel").assertDoesNotExist()
        compose.onNodeWithContentDescription("Add word").assertIsEnabled()
        compose.runOnIdle { assertEquals(VocabularyPanel.None, state.value.panel) }
    }

    @Test fun menuCancelRemainsLockedUntilSyncResolves() {
        mount()
        compose.onNodeWithContentDescription("Vocabulary menu").performClick()
        compose.onNodeWithText("Sync to keyboard").performClick()
        compose.onNodeWithText("Cancel").assertIsNotEnabled()
        compose.runOnIdle {
            val request = state.value.pending as VocabularyEffect.Sync
            state.value = state.value.reduce(VocabularyEvent.Reply(request, VocabularyResult.RejectedBeforeDispatch)).state
        }
        compose.onNodeWithText("Cancel").assertIsEnabled().performClick()
        compose.onNodeWithContentDescription("Vocabulary menu").assertIsEnabled()
    }

    @Test fun duplicateIsAnnouncedAndConfirmDisabledUntilCorrected() {
        mount()
        compose.onNodeWithContentDescription("Add word").performClick()
        compose.onNodeWithTag("vocabulary.input").performTextInput(" alpha ")
        compose.onNodeWithContentDescription("Confirm").assertIsNotEnabled()
        compose.onNodeWithTag("vocabulary.toast").assertExists().assertHasNoClickAction()
        compose.onNodeWithContentDescription("Add word", useUnmergedTree = true).assertIsNotEnabled()
        compose.onNodeWithTag("vocabulary.input").performTextReplacement("Another")
        compose.onNodeWithContentDescription("Confirm").assertIsEnabled()
        compose.onNodeWithContentDescription("Close").performClick()
        compose.onNodeWithTag("vocabulary.input").assertDoesNotExist()
    }

    @Test fun checkedRowsSurviveConfirmationCancelAndOnlyAcknowledgedRowsLeave() {
        mount()
        compose.onNodeWithContentDescription("Vocabulary menu").performClick()
        compose.onNodeWithText("Select words").performClick()
        compose.onNodeWithContentDescription("Delete selected").assertIsNotEnabled()
        compose.onNodeWithContentDescription("Select all").performClick()
        compose.onNodeWithTag("vocabulary.gallery.second").assertIsOn().performClick()
        compose.onNodeWithContentDescription("Share selected with keyboard").assertIsEnabled()
        compose.onNodeWithContentDescription("Delete selected").performClick()
        compose.onNodeWithText("Cancel").performClick()
        compose.onNodeWithTag("vocabulary.gallery.first").assertIsOn()
        compose.onNodeWithContentDescription("Delete selected").performClick()
        compose.onNodeWithText("Delete (1)").performClick()
        compose.runOnIdle {
            assertEquals(2, state.value.words.size)
            val request = state.value.pending as VocabularyEffect.Delete
            state.value = state.value.reduce(VocabularyEvent.Reply(request, VocabularyResult.Applied)).state
        }
        compose.onNodeWithTag("vocabulary.gallery.first").assertDoesNotExist()
        compose.onNodeWithTag("vocabulary.gallery.second").assertExists()
        compose.onNodeWithText("Undo").assertHasClickAction()
    }
}

package com.openless.app.mainui.compose.secondary.vocabulary

import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import com.openless.app.mainui.compose.designsystem.OpenLessAccessibilityPreferences
import com.openless.app.mainui.compose.designsystem.OpenLessAppearance
import com.openless.app.mainui.compose.designsystem.OpenLessMochiAdapter
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Rule
import org.junit.Test

class VocabularyGallerySemanticsTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val state = mutableStateOf(VocabularySecondaryState.open(listOf(
        VocabularyWord("first", "Alpha"), VocabularyWord("second", "Beta"),
    ), total = 2, supportsUndo = true))

    private fun mount() {
        compose.setContent {
            OpenLessTheme {
                VocabularySecondary(state.value) { state.value = state.value.reduce(it).state }
            }
        }
    }

    @Test fun onlyFreshUndoGetsAnotherDeadlineAcrossMotionChangesAndExit() {
        fun send(action: VocabularyAction) {
            state.value = state.value.reduce(state.value.input(action)).state
        }
        fun reply(result: VocabularyResult) {
            state.value = state.value.reduce(VocabularyEvent.Reply(requireNotNull(state.value.pending), result)).state
        }
        send(VocabularyAction.Menu)
        send(VocabularyAction.Clear)
        send(VocabularyAction.Confirm)
        reply(VocabularyResult.Applied)
        state.value = state.value.reduce(VocabularyEvent.Settled(requireNotNull(state.value.removal))).state
        val original = requireNotNull(state.value.toast)
        val reduced = mutableStateOf(false)
        val callback = mutableStateOf(0)
        val expiries = mutableListOf<Pair<Int, VocabularyToast>>()
        val clock = compose.mainClock
        clock.autoAdvance = false
        try {
            compose.setContent {
                val generation = callback.value
                val preferences = OpenLessAccessibilityPreferences(reduceMotion = reduced.value)
                OpenLessTheme(OpenLessMochiAdapter.tokens(OpenLessAppearance(accessibility = preferences))) {
                    VocabularySecondary(state.value) { event ->
                        if (event is VocabularyEvent.Expire) expiries.add(generation to event.toast)
                        state.value = state.value.reduce(event).state
                    }
                }
            }
            clock.advanceTimeBy(4000L)
            compose.runOnIdle {
                assertSame(original, state.value.toast)
                send(VocabularyAction.Undo)
                reply(VocabularyResult.RejectedBeforeDispatch)
            }
            clock.advanceTimeByFrame()
            val retry = compose.runOnIdle { requireNotNull(state.value.toast) }
            assertNotSame(original, retry)
            clock.advanceTimeBy(2000L)
            compose.runOnIdle {
                state.value = state.value.reduce(VocabularyEvent.Expire(original)).state
                assertSame(retry, state.value.toast)
                reduced.value = true
            }
            clock.advanceTimeBy(1000L)
            compose.runOnIdle { reduced.value = false }
            clock.advanceTimeBy(1360L)
            compose.runOnIdle {
                assertSame(retry, state.value.toast)
                callback.value = 1
            }
            // Cross 4500 ms, then snap during the normal 150 ms exit.
            clock.advanceTimeBy(192L)
            compose.runOnIdle { reduced.value = true }
            clock.advanceTimeBy(256L)
            compose.runOnIdle {
                assertEquals(listOf(1 to retry), expiries)
                assertNull(state.value.toast)
                assertNull(state.value.reduce(state.value.input(VocabularyAction.Undo)).effect)
            }
        } finally {
            clock.autoAdvance = true
        }
    }

    @Test fun rapidReopenRestoresFocusButDraftChangesDoNotStealIt() {
        compose.setContent {
            OpenLessTheme {
                VocabularySecondary(state.value) { state.value = state.value.reduce(it).state }
            }
        }
        val add = compose.onNodeWithContentDescription("Add word")
        val field = compose.onNodeWithTag("vocabulary.input")
        add.performClick()
        field.assertIsFocused()
        compose.mainClock.autoAdvance = false
        try {
            compose.onNodeWithContentDescription("Close").performClick()
            compose.mainClock.advanceTimeByFrame()
            compose.onNodeWithTag("vocabulary.input", useUnmergedTree = true)
                .assertIsNotEnabled()
            add.performClick()
            compose.mainClock.advanceTimeByFrame()
        } finally {
            compose.mainClock.autoAdvance = true
        }
        field.assertIsFocused().performTextInput("New")
        compose.onNodeWithContentDescription("Close").performSemanticsAction(androidx.compose.ui.semantics.SemanticsActions.RequestFocus)
        compose.runOnIdle {
            // The fork input now lives in the DecorView overlay, not the Activity content focus owner.
            state.value = state.value.reduce(state.value.input(VocabularyAction.Edit("Newer"))).state
        }
        field.assertIsNotFocused()
    }

    @Test fun backUsesLatestScopeAndHandlerAndYieldsWhenLockedIdleOrDisposed() {
        val mounted = mutableStateOf(true)
        val generation = mutableStateOf(0)
        val handled = mutableListOf<Int>()
        var hostBacks = 0
        val activity = compose.activity
        val dispatcher = activity.onBackPressedDispatcher
        compose.runOnUiThread {
            dispatcher.addCallback(activity, object : OnBackPressedCallback(true) {
                override fun handleOnBackPressed() { hostBacks++ }
            })
        }
        compose.setContent {
            val current = generation.value
            if (mounted.value) OpenLessTheme {
                VocabularySecondary(state.value) {
                    if (it is VocabularyEvent.Input && it.action == VocabularyAction.Cancel) handled.add(current)
                    state.value = state.value.reduce(it).state
                }
            }
        }
        fun back() = compose.runOnIdle { dispatcher.onBackPressed() }
        back()
        compose.onNodeWithContentDescription("Vocabulary menu").performClick()
        compose.onNodeWithText("Select words").performClick()
        compose.onNodeWithContentDescription("Select all").performClick()
        compose.onNodeWithContentDescription("Delete selected").performClick()
        compose.runOnIdle { generation.value = 1 }
        back()
        compose.onNodeWithTag("vocabulary.gallery.first").assertIsOn()
        compose.onNodeWithContentDescription("Exit selection").assertIsEnabled()
        compose.onNodeWithContentDescription("Share selected with keyboard").performClick()
        back() // Locked selection without a panel yields to the host.
        compose.runOnIdle {
            assertEquals(2, hostBacks)
            val share = state.value.pending as VocabularyEffect.Share
            state.value = state.value.reduce(VocabularyEvent.Reply(share, VocabularyResult.RejectedBeforeDispatch)).state
        }
        back()
        compose.onNodeWithContentDescription("Vocabulary menu").performClick()
        compose.onNodeWithText("Sync to keyboard").performClick()
        back() // The expanded fork menu consumes Back, but cannot cancel a pending request.
        compose.runOnIdle {
            assertEquals(2, hostBacks)
            assertEquals(listOf(1, 1), handled)
            val request = state.value.pending as VocabularyEffect.Sync
            state.value = state.value.reduce(VocabularyEvent.Reply(request, VocabularyResult.RejectedBeforeDispatch)).state
        }
        compose.onNodeWithText("Cancel").assertIsEnabled()
        compose.runOnIdle { mounted.value = false }
        back()
        compose.runOnIdle { assertEquals(3, hostBacks) }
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

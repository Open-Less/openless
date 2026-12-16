package com.openless.app

import android.view.KeyEvent
import android.view.View
import androidx.activity.ComponentActivity
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.requestFocus
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.findViewTreeLifecycleOwner
import androidx.savedstate.findViewTreeSavedStateRegistryOwner
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertSame
import org.junit.Rule
import org.junit.Test

/** Exercise the production window adapter, not a preview or a microphone port. */
class ComposeImeVoiceControlsTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val gestures = mutableListOf<ImeVoiceGesture>()
    private lateinit var slot: ComposeImeVoiceControls
    private val idle = ImeVoiceControlState(
        actions = ImeVoiceActions(1, 0, canStart = true, canFinish = false, canCancel = false,
            mode = ImeVoiceMode.DICTATION),
        label = "Start dictation", processingLabel = null, level = null, dark = true, english = true,
    )
    private val live = idle.copy(
        actions = idle.actions.copy(requestId = 42, canStart = false, canFinish = true, canCancel = true),
        label = "Finish dictation", level = 0f,
    )

    private fun show(state: ImeVoiceControlState) {
        compose.runOnUiThread {
            slot = ComposeImeVoiceControls(compose.activity) { gestures += it }
            slot.render(state)
            compose.activity.setContentView(slot)
        }
        compose.waitForIdle()
    }

    @Test fun releaseOwnsExactlyOneGestureAndLevelUpdatesDoNotRestartIt() {
        show(live)
        val mic = compose.onNodeWithContentDescription(live.label)
        mic.performTouchInput { down(center); cancel() }
        mic.performTouchInput { down(center); moveTo(center + Offset(0f, height.toFloat())); cancel() }
        compose.runOnIdle { assertEquals(emptyList<ImeVoiceGesture>(), gestures) }
        mic.performTouchInput { down(center) }
        compose.runOnIdle { slot.render(live.copy(level = 0.75f)) }
        mic.performTouchInput { up() }
        mic.performTouchInput { down(center); moveTo(center + Offset(0f, height.toFloat())); up() }
        mic.performClick()
        compose.runOnIdle {
            assertEquals(listOf(ImeVoiceGesture.TAP, ImeVoiceGesture.CANCEL, ImeVoiceGesture.TAP), gestures)
        }
    }

    @Test fun processingAndForeignCaptureNeverAdvertiseTheWrongOwner() {
        val processing = live.copy(actions = live.actions.copy(canFinish = false),
            label = "Voice input", processingLabel = "Transcribing", level = null)
        show(processing)
        compose.onNodeWithContentDescription("Transcribing").assert(SemanticsMatcher.expectValue(
            SemanticsProperties.ProgressBarRangeInfo, ProgressBarRangeInfo.Indeterminate))
        val primary = compose.onNodeWithContentDescription("Voice input")
        val cancel = compose.onNodeWithContentDescription("Cancel dictation")
        primary.assertIsNotEnabled().performTouchInput { click() }
        cancel.assertIsEnabled().performClick()
        compose.runOnIdle { slot.render(processing.copy(actions = processing.actions.copy(canCancel = false))) }
        cancel.assertIsNotEnabled().performTouchInput { click() }
        compose.runOnIdle { slot.render(idle.copy(processingLabel = "Submitting")) }
        // Cloud submission remains non-cancellable but the native contract allows another start.
        cancel.assertIsNotEnabled()
        compose.onNodeWithContentDescription(idle.label).assertIsEnabled().performClick()
        compose.runOnIdle { assertEquals(listOf(ImeVoiceGesture.CANCEL, ImeVoiceGesture.TAP), gestures) }
    }

    @Test fun targetReplacementAndHiddenWindowDiscardArmedActions() {
        show(idle)
        val mic = compose.onNodeWithContentDescription(idle.label)
        mic.performTouchInput { down(center) }
        compose.runOnIdle { slot.render(idle.copy(actions = idle.actions.copy(epoch = 2))) }
        mic.performTouchInput { up() }
        mic.requestFocus()
        compose.runOnIdle {
            val root = slot.getChildAt(0)
            val owner = checkNotNull(root.findViewTreeLifecycleOwner())
            assertNotSame(compose.activity, owner)
            assertSame(owner, root.findViewTreeSavedStateRegistryOwner())
            root.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER))
            root.dispatchKeyEvent(KeyEvent.changeFlags(KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_ENTER),
                KeyEvent.FLAG_CANCELED))
            slot.visibility = View.GONE
            assertEquals(Lifecycle.State.DESTROYED, owner.lifecycle.currentState)
            slot.visibility = View.VISIBLE
            assertNotSame(owner, slot.getChildAt(0).findViewTreeLifecycleOwner())
            assertEquals(emptyList<ImeVoiceGesture>(), gestures)
        }
        mic.performTouchInput { click() }
        compose.runOnIdle { assertEquals(listOf(ImeVoiceGesture.TAP), gestures) }
    }
}

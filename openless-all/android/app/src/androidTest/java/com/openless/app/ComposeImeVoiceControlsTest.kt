package com.openless.app

import android.os.SystemClock
import android.view.KeyEvent
import android.view.MotionEvent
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
    private val cloud = live.copy(actions = live.actions.copy(mode = ImeVoiceMode.CLOUD_NOTE))
    private val starting = cloud.copy(
        label = "Preparing recording; tap to finish", processingLabel = "Preparing recording", level = null,
    )

    private fun show(state: ImeVoiceControlState) {
        compose.runOnUiThread {
            slot = ComposeImeVoiceControls(compose.activity) { gestures += it }
            slot.render(state)
            compose.activity.setContentView(slot)
        }
        compose.waitForIdle()
    }

    @Test fun startingCloudSwipesDoNotStopButExplicitFinishAndCancelStillWork() {
        show(starting)
        val mic = compose.onNodeWithContentDescription(starting.label).assertIsEnabled()
        mic.performTouchInput { down(center); moveTo(center + Offset(0f, -height.toFloat())); up() }
        compose.runOnIdle { assertEquals(listOf(ImeVoiceGesture.RAW), gestures) }
        mic.performTouchInput { down(center); moveTo(center + Offset(0f, height.toFloat())); up() }
        compose.runOnIdle { assertEquals(listOf(ImeVoiceGesture.RAW), gestures) }
        mic.performTouchInput { click() }
        compose.runOnIdle { assertEquals(listOf(ImeVoiceGesture.RAW, ImeVoiceGesture.TAP), gestures) }
        compose.onNodeWithContentDescription("Cancel dictation").assertIsEnabled().performTouchInput { click() }
        compose.runOnIdle {
            assertEquals(listOf(ImeVoiceGesture.RAW, ImeVoiceGesture.TAP, ImeVoiceGesture.CANCEL), gestures)
        }
    }

    @Test fun confirmedZeroLevelAllowsCloudReviewAndCancelButDictationStillSelectsRaw() {
        show(cloud)
        val mic = compose.onNodeWithContentDescription(cloud.label)
        mic.performTouchInput { down(center); moveTo(center + Offset(0f, -height.toFloat())); up() }
        compose.runOnIdle { assertEquals(listOf(ImeVoiceGesture.REVIEW_CLOUD), gestures) }
        mic.performTouchInput { down(center); moveTo(center + Offset(0f, height.toFloat())); up() }
        compose.runOnIdle {
            assertEquals(listOf(ImeVoiceGesture.REVIEW_CLOUD, ImeVoiceGesture.CANCEL), gestures)
            slot.render(live)
        }
        mic.performTouchInput { down(center); moveTo(center + Offset(0f, -height.toFloat())); up() }
        compose.runOnIdle {
            assertEquals(listOf(ImeVoiceGesture.REVIEW_CLOUD, ImeVoiceGesture.CANCEL, ImeVoiceGesture.RAW), gestures)
        }
    }

    @Test fun heldSwipeSurvivesAcknowledgementAndAudioFramesUntilRelease() {
        show(starting)
        compose.onNodeWithContentDescription(starting.label).performTouchInput {
            down(center); moveTo(center + Offset(0f, height.toFloat()))
        }
        compose.runOnIdle { slot.render(cloud) }
        val mic = compose.onNodeWithContentDescription(cloud.label).assertIsEnabled()
        compose.runOnIdle { slot.render(cloud.copy(level = 0.5f)) }
        compose.runOnIdle { assertEquals(emptyList<ImeVoiceGesture>(), gestures) }
        mic.performTouchInput { up() }
        compose.runOnIdle { assertEquals(listOf(ImeVoiceGesture.CANCEL), gestures) }
    }

    // Deliver render and up in one UI turn: a remembered value from the last composition is stale.
    private fun releaseUpwardSwipeAfter(update: ImeVoiceControlState) {
        compose.runOnIdle {
            val start = SystemClock.uptimeMillis()
            fun touch(action: Int, dy: Float) {
                val event = MotionEvent.obtain(start, SystemClock.uptimeMillis(), action,
                    slot.width / 2f, slot.height / 2f + dy, 0)
                try {
                    slot.dispatchTouchEvent(event)
                } finally {
                    event.recycle()
                }
            }
            val dy = -48f * slot.resources.displayMetrics.density
            touch(MotionEvent.ACTION_DOWN, 0f)
            touch(MotionEvent.ACTION_MOVE, dy)
            slot.render(update)
            assertEquals(emptyList<ImeVoiceGesture>(), gestures)
            touch(MotionEvent.ACTION_UP, dy)
        }
    }

    @Test fun acknowledgementBeforeNextFrameIsAlreadyCaptureAtRelease() {
        show(starting)
        releaseUpwardSwipeAfter(cloud)
        compose.runOnIdle { assertEquals(listOf(ImeVoiceGesture.REVIEW_CLOUD), gestures) }
    }

    @Test fun cancelledSwipeAndReplacedRequestCannotReviewOrClick() {
        show(starting)
        compose.onNodeWithContentDescription(starting.label).performTouchInput {
            down(center); moveTo(center + Offset(0f, -height.toFloat())); cancel()
        }
        compose.runOnIdle { assertEquals(emptyList<ImeVoiceGesture>(), gestures) }
        releaseUpwardSwipeAfter(cloud.copy(actions = cloud.actions.copy(requestId = 43)))
        compose.runOnIdle { assertEquals(emptyList<ImeVoiceGesture>(), gestures) }
        compose.onNodeWithContentDescription(cloud.label).performTouchInput {
            down(center); moveTo(center + Offset(0f, -height.toFloat())); up()
        }
        compose.runOnIdle { assertEquals(listOf(ImeVoiceGesture.REVIEW_CLOUD), gestures) }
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

package com.openless.app.mainui.components

import android.app.Activity
import android.content.DialogInterface
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.os.Looper
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout
import com.openless.app.mainui.navigation.NativeEdgeBackGesture
import android.view.MotionEvent
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, qualifiers = "w400dp-h800dp-mdpi")
class NativePassTwoMotionTest {
    private fun settle() = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(500))
    @Test fun nightCanvasRemainsPureBlackForEveryAccentAndCanvasPreference() {
        val context = org.robolectric.RuntimeEnvironment.getApplication()
        for (canvas in listOf("sky", "plain")) for (accent in listOf("#FF0000", "#00FF00", "#2B5EED")) {
            context.getSharedPreferences("openless_main_appearance", 0).edit().putString("canvas", canvas).putString("accent", accent).commit()
            val drawable = MainUiTheme.appearance(context, "dark").canvasDrawable(context)
            assertTrue(drawable is ColorDrawable)
            assertEquals(Color.BLACK, (drawable as ColorDrawable).color)
        }
    }
    @Test fun dialogKeepsDisabledContentUntilExitAndCancelDismissAreExactlyOnce() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            for (cancel in listOf(false, true)) {
                var clicks = 0; var cancels = 0; var dismisses = 0
                val dialog = NativeSheetDialog.Builder(owner.get()).setPositiveButton("Save") { _, _ -> clicks++ }.create()
                dialog.setOnCancelListener { cancels++ }; dialog.setOnDismissListener { dismisses++ }
                dialog.show(); settle()
                val button = dialog.getButton(DialogInterface.BUTTON_POSITIVE)
                if (cancel) dialog.cancel() else button.performClick()
                assertTrue(dialog.isShowing)
                assertTrue(dialog.closing)
                assertFalse(button.isEnabled)
                button.performClick(); dialog.dismiss(); dialog.cancel()
                assertEquals(if (cancel) 0 else 1, clicks)
                settle()
                assertFalse(dialog.isShowing)
                assertEquals(if (cancel) 1 else 0, cancels)
                assertEquals(1, dismisses)
            }
        }
    }
    @Test fun segmentedTextRetainsOldCopyAndRetargetsWithoutStaleEndActions() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val text = android.widget.TextView(owner.get()).apply { this.text = "Old prompt" }
            owner.get().setContentView(text); text.layout(0, 0, 400, 200)
            val motion = NativeTextTransition(text)
            motion.bind("Intermediate examples")
            assertEquals("Old prompt", text.text.toString())
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(40))
            motion.bind("Latest prompt")
            settle()
            assertEquals("Latest prompt", text.text.toString()); assertEquals(1f, text.alpha)
            motion.bind("Disposed result"); motion.cancel(); settle()
            assertEquals("Latest prompt", text.text.toString()); assertEquals(1f, text.alpha)
        }
    }
    @Test fun outsideAndBackUseTheSameCancellableExit() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            for (outside in listOf(false, true)) {
                var cancels = 0
                val dialog = NativeSheetDialog.Builder(owner.get()).setMessage("Retain while exiting").create()
                dialog.setOnCancelListener { cancels++ }; dialog.show(); settle()
                if (outside) {
                    val event = MotionEvent.obtain(0, 100, MotionEvent.ACTION_OUTSIDE, -10f, -10f, 0)
                    dialog.onTouchEvent(event); event.recycle()
                } else dialog.onBackPressed()
                assertTrue(dialog.closing); assertTrue(dialog.isShowing)
                settle(); assertFalse(dialog.isShowing); assertEquals(1, cancels)
            }
        }
    }
    @Test fun dockClosingRowsCannotSubmitAnotherAction() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            var calls = 0
            val dock = FloatingMainDock(owner.get(), DockLabels("O", "H", "V", "S", "Style", "Mine", "Market", "Translation"), { calls++ }, { calls++ })
            val host = FrameLayout(owner.get()).apply { addView(dock, FrameLayout.LayoutParams(360, 56)) }
            owner.get().setContentView(host)
            host.measure(View.MeasureSpec.makeMeasureSpec(400, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(800, View.MeasureSpec.EXACTLY)); host.layout(0, 0, 400, 800)
            (dock.getChildAt(1) as LinearLayout).getChildAt(0).performClick(); settle()
            val menu = host.findViewWithTag<LinearLayout>("fab-menu")
            val first = menu.getChildAt(0); val second = menu.getChildAt(1)
            first.performClick()
            assertFalse(first.isEnabled); assertFalse(second.isEnabled)
            second.performClick(); first.performClick()
            assertEquals(1, calls)
            settle()
            assertNull(host.findViewWithTag<View>("fab-menu"))
        }
    }
    @Test fun attachedEdgeGestureSettlesBeforePopAndIgnoresDuplicateUp() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val stage = View(owner.get())
            owner.get().setContentView(stage); stage.layout(0, 0, 400, 800)
            var pops = 0
            val gesture = NativeEdgeBackGesture(stage, { true }, { pops++ })
            fun send(action: Int, x: Float) {
                MotionEvent.obtain(0, 100, action, x, 300f, 0).let { event -> gesture.dispatch(event) { true }; event.recycle() }
            }
            send(MotionEvent.ACTION_DOWN, 4f); send(MotionEvent.ACTION_MOVE, 240f)
            send(MotionEvent.ACTION_CANCEL, 240f)
            assertTrue(stage.translationX > 0f); assertEquals(0, pops)
            settle(); assertEquals(0f, stage.translationX)
            send(MotionEvent.ACTION_DOWN, 4f); send(MotionEvent.ACTION_MOVE, 240f); send(MotionEvent.ACTION_UP, 240f)
            send(MotionEvent.ACTION_UP, 240f); assertEquals(0, pops)
            settle(); assertEquals(1, pops); assertEquals(0f, stage.translationX)
        }
    }
}

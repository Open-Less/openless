package com.openless.app

import android.graphics.Rect
import android.graphics.Region
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class ImeDeviceFeedbackInstrumentedTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context get() = instrumentation.targetContext
    @Test fun typingAndPillExpansionKeepBodyGeometryIdentical() = instrumentation.runOnMainSync {
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), {}, {}, { false }, {})
        fun layout() {
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(1056, View.MeasureSpec.EXACTLY))
            panel.layout(0, 0, panel.measuredWidth, panel.measuredHeight)
        }
        panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
        layout()
        val body = panel.findViewWithTag<View>("ime-keyboard-body")
        fun bounds() = Rect(body.left, body.top, body.right, body.bottom)
        val idle = bounds()
        repeat(3) {
            panel.submitCandidates(listOf(ImeTypingPanel.Candidate("你好", {})), "nihao")
            layout(); assertEquals(idle, bounds())
            val pill = panel.findViewWithTag<View>("ime-preedit-pill")
            val smallHeight = pill.height
            pill.performClick(); layout()
            assertTrue(pill.height > smallHeight)
            assertEquals(idle, bounds())
            panel.submitCandidates(emptyList(), null); layout()
            assertEquals(idle, bounds())
        }
    }
    @Test fun huaweiGestureFallbackAndTouchableClip() = instrumentation.runOnMainSync {
        val view = View(context)
        val bottom = ImeGestureInsets.bottom(view, null)
        if (android.os.Build.MANUFACTURER.equals("HUAWEI", true) &&
            android.provider.Settings.Secure.getInt(context.contentResolver, "secure_gesture_navigation", 0) == 1) {
            assertTrue("EMUI zero-insets fallback must reserve bottom gesture strip", bottom > 0)
        }
        val host = ImeSurfaceHost(context)
        val keys = View(context).apply { minimumHeight = 600 }
        host.render(keys, null)
        host.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(1500, View.MeasureSpec.AT_MOST))
        host.layout(0, 0, host.measuredWidth, host.measuredHeight)
        assertEquals(bottom, host.paddingBottom)
        assertEquals("Even if framework consumed insets, keys end above the reserved strip", host.height - bottom, keys.bottom)
        val region = Region(0, 800, 1080, 2340)
        ImeGestureInsets.clip(region, 1080, 2340 - bottom)
        if (bottom > 0) assertFalse(region.contains(500, 2339))
        assertTrue(region.contains(500, 900))
        OpenLessImeService.excludeFromSystemGestures(view)
        if (android.os.Build.VERSION.SDK_INT >= 29) assertTrue(view.systemGestureExclusionRects.isEmpty())
        android.util.Log.i("ImeDeviceFeedbackTest", "bottomGestureReservationPx=$bottom")
    }
    @Test fun ordinaryAndLivePortBackspaceSendDelWithoutPlainTextAdmission() {
        val events = mutableListOf<Int>()
        lateinit var port: AndroidImeLivePort
        instrumentation.runOnMainSync {
            val connection = object : BaseInputConnection(View(context), false) {
                override fun getSelectedText(flags: Int): CharSequence? = null
                override fun sendKeyEvent(event: KeyEvent): Boolean { assertEquals(KeyEvent.KEYCODE_DEL, event.keyCode); events += event.action; return true }
                override fun deleteSurroundingTextInCodePoints(beforeLength: Int, afterLength: Int): Boolean = error("must use DEL")
            }
            ImeOrdinaryBackspace.send(connection)
            port = AndroidImeLivePort(connection, "1", { true }, { true })
            assertNull(port.readNow()) // An atomic-span editor need not expose a verifiable plain document.
        }
        port.legacyBackspace().get(2, java.util.concurrent.TimeUnit.SECONDS)
        assertEquals(listOf(KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP, KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP), events)
    }
}

package com.openless.app

import android.app.Activity
import android.app.Application
import android.view.View
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
class ImeVoiceErrorVisibilityTest {
    @Test fun chineseRecordingFailureRemainsVisibleAfterBusy() = checkFailure("录音失败，请重试", false)
    @Test fun englishRecordingFailureRemainsVisibleAfterBusy() = checkFailure("Recording failed; please retry", true)

    private fun checkFailure(message: String, english: Boolean) {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val context = owner.get()
            val header = ImeKeyboardHeader(context, ImePalette.resolve(false), View(context), null, {}, {}, {}, {})
            val panel = ImeTypingPanel(context, ImePalette.resolve(false), header, {}, {}, { false }, {}, interfaceEnglish = english)
            owner.get().setContentView(panel)
            panel.submitCandidates(listOf(ImeTypingPanel.Candidate("candidate", {})), "preedit")
            val error = panel.findViewWithTag<TextView>("ime-voice-error")
            panel.renderVoice("Preparing recording", false, true)
            assertEquals(View.GONE, error.visibility)
            panel.renderVoice(message, false, false, error = true)
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.EXACTLY))
            panel.layout(0, 0, 1080, 900)
            assertTrue(error.isShown)
            assertTrue(error.height > 0)
            assertEquals(message, error.text.toString())
            assertEquals(View.ACCESSIBILITY_LIVE_REGION_POLITE, error.accessibilityLiveRegion)
            assertNotSame(header.parent, error.parent)
            panel.renderVoice("Tap to start speaking", false, false, error = false)
            assertEquals(View.GONE, error.visibility)
            assertEquals("", error.text.toString())
            panel.renderVoice(message, false, false, error = true)
            panel.renderVoice("Recording", true, false, error = false)
            assertEquals(View.GONE, error.visibility)
        }
    }
}

package com.openless.app

import android.app.Activity
import android.app.Application
import android.view.View
import android.widget.Toast
import org.robolectric.shadows.ShadowToast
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
            val count = ShadowToast.shownToastCount()
            panel.renderVoice("Preparing recording", false, true)
            assertEquals(count, ShadowToast.shownToastCount())
            panel.renderVoice(message, false, false, error = true)
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.EXACTLY))
            panel.layout(0, 0, 1080, 900)
            assertNull(panel.findViewWithTag<View>("ime-voice-error"))
            assertEquals(message, ShadowToast.getTextOfLatestToast())
            assertEquals(Toast.LENGTH_SHORT, ShadowToast.getLatestToast().duration)
            panel.renderVoice(message, false, false, error = true)
            assertEquals(count + 1, ShadowToast.shownToastCount())
            panel.renderVoice("Tap to start speaking", false, false, error = false)
            panel.renderVoice(message, false, false, error = true)
            assertEquals(count + 2, ShadowToast.shownToastCount())
            panel.renderVoice("Recording", true, false, error = false)
            assertTrue(panel.findViewWithTag<View>("ime-voice-sheet").isShown)
        }
    }
}

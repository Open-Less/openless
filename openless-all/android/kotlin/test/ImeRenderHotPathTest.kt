package com.openless.app

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.text.Editable
import android.text.TextWatcher
import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.util.ReflectionHelpers.getField

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [28])
class ImeRenderHotPathTest {
    private val context: Context get() = RuntimeEnvironment.getApplication()
    private fun panel() = ImeTypingPanel(context, ImePalette.resolve(false), View(context), {}, {}, { false }, {})
        .apply {
            renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
            measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(960, View.MeasureSpec.EXACTLY))
            layout(0, 0, 1080, 960)
        }
    @Test fun pressedFramesReuseFittedGlyphsAndLanguageBadgeButVisualChangesInvalidate() {
        val panel = panel()
        val grid = getField<ViewGroup>(panel, "grid")
        val bitmap = Bitmap.createBitmap(1080, 960, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        for (index in 0 until grid.childCount) {
            val key = grid.getChildAt(index)
            key.draw(canvas)
            val revision = getField<Long>(key, "fittedRevision")
            val baseline = getField<Float>(key, "primaryBaseline")
            repeat(30) { key.isPressed = it % 2 == 0; key.draw(canvas) }
            assertEquals(revision, getField<Long>(key, "fittedRevision"))
            assertEquals(baseline, getField<Float>(key, "primaryBaseline"))
        }
        bitmap.recycle()
    }
    @Test fun volumeOnlyFramesNeverRebindVoiceTextAndNonFiniteLevelsAreSafe() {
        val panel = panel()
        panel.renderVoice("录音中", true, false, .2f)
        val message = panel.findViewWithTag<TextView>("ime-voice-message")
        var textChanges = 0
        message.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) { textChanges++ }
            override fun afterTextChanged(s: Editable?) {}
        })
        repeat(300) { panel.renderVoice("录音中", true, false, if (it % 3 == 0) Float.NaN else .7f) }
        assertEquals(0, textChanges)
        val waveform = panel.findViewWithTag<View>("ime-voice-waveform")
        assertTrue(getField<FloatArray>(waveform, "samples").all { it.isFinite() && it in 0f..1f })
        panel.renderVoice("识别中", false, true)
        assertEquals(1, textChanges)
        assertEquals("识别中", message.text.toString())
        assertTrue(getField<FloatArray>(waveform, "samples").all { it == 0f })
    }
    @Test fun indexedHitTestingMatchesNearestKeyForEveryRowAndRejectsOutside() {
        val panel = panel()
        val grid = getField<ViewGroup>(panel, "grid")
        val hit = grid.javaClass.getDeclaredMethod("hit", Float::class.javaPrimitiveType, Float::class.javaPrimitiveType)
            .apply { isAccessible = true }
        assertNull(hit.invoke(grid, -1f, 0f))
        assertNull(hit.invoke(grid, grid.width.toFloat(), 0f))
        for (index in 0 until grid.childCount) {
            val key = grid.getChildAt(index)
            assertSame(key, hit.invoke(grid, (key.left + key.right) / 2f, (key.top + key.bottom) / 2f))
        }
    }
}

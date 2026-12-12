package com.openless.app

import android.content.Context
import android.graphics.Rect
import android.graphics.Region
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [28])
class ImeDeviceFeedbackRegressionTest {
    private val context: Context get() = RuntimeEnvironment.getApplication()
    private fun layout(view: View) {
        view.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(960, View.MeasureSpec.EXACTLY))
        view.layout(0, 0, view.measuredWidth, view.measuredHeight)
    }
    @Test fun bottomGestureStripIsRemovedAfterAllTouchableUnions() {
        for (floating in listOf(false, true)) {
            val region = Region(if (floating) Rect(100, 500, 900, 1920) else Rect(0, 800, 1080, 1920))
            region.op(Rect(0, 1800, 1080, 1920), Region.Op.UNION)
            ImeGestureInsets.clip(region, 1080, 1860)
            assertTrue(region.contains(500, 1800))
            for (y in 1860 until 1920) assertFalse(region.contains(500, y))
        }
    }

    @Test fun preeditAndCandidatesNeverMoveToolbarOrKeysAndClickExpandsEditor() {
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context),
            onAction = {}, onFeedback = {}, onVoiceStart = { false }, onVoiceEnd = {})
        panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
        layout(panel)
        val body = panel.findViewWithTag<View>("ime-keyboard-body")
        val before = Rect(body.left, body.top, body.right, body.bottom)
        val height = panel.height
        panel.submitCandidates(listOf(ImeTypingPanel.Candidate("你好", {})), "nihao")
        layout(panel)
        assertEquals(height, panel.height)
        assertEquals(before, Rect(body.left, body.top, body.right, body.bottom))
        val pill = panel.findViewWithTag<View>("ime-preedit-pill")
        val collapsedWidth = pill.width
        val collapsedHeight = pill.height
        assertTrue(pill.performClick())
        layout(panel)
        assertTrue(pill.width > collapsedWidth)
        assertTrue(pill.height > collapsedHeight)
        assertEquals(before, Rect(body.left, body.top, body.right, body.bottom))
        panel.submitCandidates(emptyList(), null)
        layout(panel)
        assertEquals(before, Rect(body.left, body.top, body.right, body.bottom))
        assertEquals(View.INVISIBLE, pill.visibility)
    }

    @Test fun ordinaryBackspaceAlwaysSendsDelEvenWhenCodePointApiWouldSucceed() {
        val events = mutableListOf<Pair<Int, Int>>()
        var deletes = 0
        val connection = object : BaseInputConnection(View(context), false) {
            override fun getSelectedText(flags: Int): CharSequence? = null
            override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean { deletes++; return true }
            override fun deleteSurroundingTextInCodePoints(beforeLength: Int, afterLength: Int): Boolean { deletes++; return true }
            override fun sendKeyEvent(event: KeyEvent): Boolean { events += event.action to event.keyCode; return true }
        }
        ImeOrdinaryBackspace.send(connection)
        assertEquals(0, deletes)
        assertEquals(listOf(KeyEvent.ACTION_DOWN to KeyEvent.KEYCODE_DEL, KeyEvent.ACTION_UP to KeyEvent.KEYCODE_DEL), events)
    }

    @Test fun selectionReplacementDoesNotSendAnotherDelete() {
        val commits = mutableListOf<String>()
        val connection = object : BaseInputConnection(View(context), false) {
            override fun getSelectedText(flags: Int): CharSequence = "😀选区"
            override fun commitText(text: CharSequence, newCursorPosition: Int): Boolean { commits += text.toString(); return true }
            override fun sendKeyEvent(event: KeyEvent): Boolean = error("must not delete twice")
        }
        ImeOrdinaryBackspace.send(connection)
        assertEquals(listOf(""), commits)
    }
}

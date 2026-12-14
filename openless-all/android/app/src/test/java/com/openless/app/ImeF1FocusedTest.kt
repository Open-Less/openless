package com.openless.app

import android.app.Activity
import android.app.Application
import android.text.InputType
import android.text.style.UnderlineSpan
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.widget.EditText
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
class ImeF1FocusedTest {
    @Test fun rankedReadingSurvivesCollisionsPrefixesAndTypedBoundaries() {
        val index = ImeChineseIndex("pinyin9") { path ->
            (if (path.endsWith("zh.tsv")) "mihao\t米号\t1\nnihao\t你好\t99\nxian\t西安\t100"
            else "米\tmi\t1\n号\thao\t1\n你\tni\t3\n好\thao\t5\n西\txi\t1\n安\tan\t1").byteInputStream()
        }
        for (raw in listOf("64426", "64'426", "6442")) {
            val result = index.decode(raw)
            assertEquals("你好", result.words.first())
            assertEquals("ni'hao", result.spelling)
            val display = ImePinyinDisplay.from(raw, result.spelling)
            assertEquals("ni'hao│", display.render(raw.length))
            assertEquals(raw.length, display.hit(raw.length, 6))
        }
        assertEquals("xi'an", index.decode("9426").spelling)
        assertEquals("ni'ni", index.decode("64'64").spelling)
        assertNull(index.decode("99999").spelling)
        assertEquals("99999", ImePinyinDisplay.from("99999", "nihao").text)
    }

    @Test fun punctuationInkIsHorizontallyCenteredAndFourDpBelowCenter() {
        for (density in listOf(1f, 1.5f, 2.75f, 4f)) for (bottom in listOf(0, 6)) {
            val baseline = ImeKeyGeometry.punctuationBaseline(131, -9, bottom, density)
            assertEquals(65.5f + 4 * density, baseline + (bottom - 9) / 2f, .001f)
            assertEquals(49.5f, ImeKeyGeometry.inkOrigin(99, 3, 11) + 7, .001f)
        }
    }

    @Test fun exactStrokeBeforeCompletionsAndOneWildcardConsumesOneStroke() {
        val entries = listOf("你" to "pspzspn", "人" to "pn", "八" to "pn", "八" to "pn", "他" to "pszsz")
        assertEquals(listOf("人", "八", "你", "他"), strokeMatches("p*", entries, 5))
        assertEquals(listOf("你"), strokeMatches("p*p", entries, 5))
        assertTrue(strokeMatches("px", entries, 5).isEmpty())
    }

    @Test fun segmentUndoRestoresRemainingStrokesAndSelectionIsOneShot() {
        val requests = mutableListOf<(List<String>) -> Unit>()
        lateinit var state: StrokeComposition
        val commits = mutableListOf<String>()
        state = StrokeComposition({ _, _, done -> requests.add(done) }, {
            assertFalse(state.confirm()); commits.add(it)
        }, { _, _, _ -> }) {}
        assertFalse(state.select(state.revision, "外来候选"))
        "psh".forEach { state.append(it.toString()) }
        requests.last()(listOf("任")); state.segment()
        assertTrue(state.backspace()); assertEquals("ps", state.code)
        requests.last()(listOf("你", "他")); requests.last()(listOf("旧"))
        val ticket = state.revision
        assertTrue(state.select(ticket, "他")); assertFalse(state.select(ticket, "他"))
        assertFalse(state.composing); assertEquals(listOf("他"), commits)
    }

    @Test fun strokePreviewIsActuallyVisibleWithoutCandidates() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val a = owner.get()
            val panel = ImeStrokePanel(a, ImePalette.resolve(false), View(a), false, {}, {}, {})
            a.setContentView(panel)
            fun draw(code: String) = panel.render(code, false, false, false, 0, 1, emptyList(), emptyList())
            draw("丿丨一")
            val label = panel.findViewWithTag<TextView>("ime-stroke-preedit")
            assertTrue(label.isShown); assertEquals("丿丨一", label.text.toString())
            draw(""); assertFalse(label.isShown)
        }
    }

    private fun editor(run: (EditText, InputConnection) -> Unit) {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val field = EditText(owner.get()).apply { inputType = InputType.TYPE_CLASS_TEXT; setText("甲乙"); setSelection(1) }
            owner.get().setContentView(field); field.requestFocus()
            run(field, requireNotNull(field.onCreateInputConnection(EditorInfo())))
        }
    }

    @Test fun streamReplacesUnicodeTailAndFinalizesOnlyCleanedResult() = editor { field, connection ->
        val preview = ImeStreamingPreview(connection)
        val partial = ImeTranscript()
        for ((offset, text) in listOf(0L to "你🙂号", 2L to "好", 0L to "你好")) {
            assertTrue(partial.update(offset, text)); preview.update(connection, partial.text)
            assertEquals("甲${partial.text}乙", field.text.toString())
            assertEquals(1, BaseInputConnection.getComposingSpanStart(field.text))
            assertTrue(field.text.getSpans(0, field.length(), UnderlineSpan::class.java).isNotEmpty())
        }
        assertTrue(preview.finish(connection, ImeSpeechOutput.punctuate("你好")))
        assertEquals("甲你好。乙", field.text.toString())
        assertEquals(-1, BaseInputConnection.getComposingSpanStart(field.text))
        assertFalse(preview.finish(connection, "重复"))
    }

    @Test fun cancellationRemovesOnlyOwnedPreviewAndCursorMoveRevokesFinal() = editor { field, connection ->
        val first = ImeStreamingPreview(connection)
        first.update(connection, "试".repeat(50)); assertEquals(52, field.length())
        assertTrue(first.finish(connection, null)); assertEquals("甲乙", field.text.toString())
        val next = ImeStreamingPreview(connection)
        next.update(connection, "临时"); field.setSelection(0)
        assertFalse(next.finish(connection, "不应上屏")); assertEquals("甲临时乙", field.text.toString())
    }
}

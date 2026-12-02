package com.openless.app

import android.content.Context
import android.content.ContextWrapper
import android.view.KeyEvent
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.ExtractedText
import android.view.inputmethod.ExtractedTextRequest
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputConnectionWrapper
import android.widget.EditText
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Only fake editor connections; no service onCreate, Native, microphone or user text. */
@RunWith(AndroidJUnit4::class)
class ImeEditingSafetyInstrumentedTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context get() = instrumentation.targetContext
    private fun onMain(block: () -> Unit) = instrumentation.runOnMainSync(block)
    private fun set(service: OpenLessImeService, name: String, value: Any?) {
        OpenLessImeService::class.java.getDeclaredField(name).apply { isAccessible = true }.set(service, value)
    }
    private fun service(edit: EditText, connection: InputConnection): OpenLessImeService {
        val service = OpenLessImeService()
        ContextWrapper::class.java.getDeclaredMethod("attachBaseContext", Context::class.java)
            .apply { isAccessible = true }.invoke(service, context)
        set(service, "draftEdit", edit)
        set(service, "draftConnection", connection)
        return service
    }
    private fun base(edit: EditText) = object : BaseInputConnection(edit, true) {
        override fun getEditable() = edit.text
    }

    @Test fun backspaceDeletesAnEntireSupplementaryCodepoint() {
        var text = ""
        onMain {
            val edit = EditText(context).apply { setText("a😀"); setSelection(length()) }
            service(edit, base(edit)).deleteBackward()
            text = edit.text.toString()
        }
        assertEquals("a", text)
    }

    @Test fun repeatedBackspaceKeepsExactlyOneEditorMutationPerKey() = onMain {
        val prefix = "keep"
        val suffix = "x😀".repeat(49) + "文"
        val edit = EditText(context).apply { setText(prefix + suffix + "selected"); setSelection(prefix.length + suffix.length, length()) }
        val ime = service(edit, base(edit))
        ime.deleteBackward() // One press deletes the whole selection, then 99 code points.
        var expected = suffix
        assertEquals(prefix + expected, edit.text.toString())
        repeat(99) {
            expected = expected.substring(0, expected.offsetByCodePoints(expected.length, -1))
            ime.deleteBackward()
            assertEquals(prefix + expected, edit.text.toString())
        }
    }

    @Test fun backspacePreservesSelectionReplacementSemantics() {
        var text = ""
        onMain {
            val edit = EditText(context).apply { setText("abc"); setSelection(1, 2) }
            service(edit, base(edit)).deleteBackward()
            text = edit.text.toString()
        }
        assertEquals("ac", text)
    }

    @Test fun unsupportedCodepointDeletionFallsBackToCapturedConnectionKeyEvents() {
        val events = mutableListOf<Pair<Int, Int>>()
        onMain {
            val edit = EditText(context).apply { setText("a"); setSelection(1) }
            val connection = object : InputConnectionWrapper(base(edit), false) {
                override fun deleteSurroundingTextInCodePoints(beforeLength: Int, afterLength: Int) = false
                override fun sendKeyEvent(event: KeyEvent): Boolean {
                    events += event.action to event.keyCode
                    return true
                }
            }
            service(edit, connection).deleteBackward()
        }
        assertEquals(listOf(KeyEvent.ACTION_DOWN to KeyEvent.KEYCODE_DEL, KeyEvent.ACTION_UP to KeyEvent.KEYCODE_DEL), events)
    }

    @Test fun rangeSelectionAddsPartialOffsetAndDoesNotSplitEmoji() {
        val selections = mutableListOf<Pair<Int, Int>>()
        onMain {
            val edit = EditText(context)
            val connection = object : InputConnectionWrapper(base(edit), false) {
                override fun getExtractedText(request: ExtractedTextRequest?, flags: Int) = ExtractedText().apply {
                    text = "a😀b"
                    startOffset = 10
                    selectionStart = 1
                    selectionEnd = 1
                }
                override fun setSelection(start: Int, end: Int): Boolean {
                    selections += start to end
                    return true
                }
            }
            val service = service(edit, connection)
            set(service, "clipboardSelectionMode", true)
            OpenLessImeService::class.java.getDeclaredMethod("sendClipboardCursorKey", Int::class.javaPrimitiveType)
                .apply { isAccessible = true }.invoke(service, KeyEvent.KEYCODE_DPAD_RIGHT)
        }
        assertEquals(listOf(11 to 13), selections)
    }

    @Test fun unknownExtractedTextDoesNotSelectFromGuessedZero() {
        val selections = mutableListOf<Pair<Int, Int>>()
        onMain {
            val edit = EditText(context)
            val connection = object : InputConnectionWrapper(base(edit), false) {
                override fun getExtractedText(request: ExtractedTextRequest?, flags: Int): ExtractedText? = null
                override fun setSelection(start: Int, end: Int): Boolean { selections += start to end; return true }
            }
            val service = service(edit, connection)
            set(service, "clipboardSelectionMode", true)
            OpenLessImeService::class.java.getDeclaredMethod("sendClipboardCursorKey", Int::class.javaPrimitiveType)
                .apply { isAccessible = true }.invoke(service, KeyEvent.KEYCODE_DPAD_RIGHT)
        }
        assertTrue(selections.isEmpty())
    }

    // ---- PR1508 P1: pinyin composing span ownership across text targets ----

    private fun bareService(): OpenLessImeService {
        val service = OpenLessImeService()
        ContextWrapper::class.java.getDeclaredMethod("attachBaseContext", Context::class.java)
            .apply { isAccessible = true }.invoke(service, context)
        return service
    }

    /** Injects the host field's connection into the service's InputMethodService connection fields. */
    private fun attachHostConnection(service: OpenLessImeService, connection: InputConnection) {
        var attached = 0
        var cls: Class<*>? = service.javaClass
        while (cls != null) {
            cls.declaredFields.forEach { field ->
                if (!java.lang.reflect.Modifier.isStatic(field.modifiers) &&
                    field.type == InputConnection::class.java
                ) {
                    field.isAccessible = true
                    if (runCatching { field.set(service, connection) }.isSuccess) attached++
                }
            }
            cls = cls.superclass
        }
        assertTrue("InputMethodService must expose an InputConnection field", attached > 0)
    }

    private fun clearPinyinComposing(service: OpenLessImeService) {
        OpenLessImeService::class.java.getDeclaredMethod("clearPinyinComposingInEditor")
            .apply { isAccessible = true }.invoke(service)
    }

    private fun composingSpanStart(edit: EditText): Int =
        BaseInputConnection.getComposingSpanStart(edit.text)

    /** Counts empty composing writes so a regression fails loudly, not silently. */
    private class CountingConnection(base: InputConnection) : InputConnectionWrapper(base, false) {
        var emptyComposingWrites = 0
        override fun setComposingText(text: CharSequence?, newCursorPosition: Int): Boolean {
            if (text.isNullOrEmpty()) emptyComposingWrites++
            return super.setComposingText(text, newCursorPosition)
        }
    }

    @Test
    fun staleDraftComposingIsNotWrittenToNewHostConnection() {
        onMain {
            val hostEdit = EditText(context).apply { setText("host original"); setSelection(1, 5) }
            val host = CountingConnection(base(hostEdit))
            val draftEdit = EditText(context).apply { setText("draft") }
            val draft = base(draftEdit)
            val service = bareService()
            attachHostConnection(service, host)
            draft.setComposingText("ni", 1)
            set(service, "pinyinComposingActive", true)
            set(service, "pinyinComposingConnection", draft)
            // Target already flipped back to the host while the old code still
            // believed the draft composition was live (PR1508 review path).
            set(service, "draftEdit", null)
            set(service, "draftConnection", null)
            clearPinyinComposing(service)
            assertEquals("host original", hostEdit.text.toString())
            assertEquals(1, hostEdit.selectionStart)
            assertEquals(5, hostEdit.selectionEnd)
            assertEquals(0, host.emptyComposingWrites)
        }
    }

    @Test
    fun closeDraftClearsDraftComposingOnItsOwnConnectionBeforeTargetFlip() {
        var spanAfterCleanup = 0
        var hostText = ""
        var hostStart = -1
        var hostEnd = -1
        var hostWrites = 0
        onMain {
            val hostEdit = EditText(context).apply { setText("host original"); setSelection(2, 6) }
            val host = CountingConnection(base(hostEdit))
            val draftEdit = EditText(context).apply { setText("draft") }
            val draft = base(draftEdit)
            val service = bareService()
            attachHostConnection(service, host)
            draft.setComposingText("ni", 1)
            set(service, "draftEdit", draftEdit)
            set(service, "draftConnection", draft)
            set(service, "pinyinComposingActive", true)
            set(service, "pinyinComposingConnection", draft)
            // First step of closeDraft(): clear while the draft is still current.
            clearPinyinComposing(service)
            spanAfterCleanup = composingSpanStart(draftEdit)
            // Then the target flips back to the host; the later reset must be a no-op.
            set(service, "draftEdit", null)
            set(service, "draftConnection", null)
            clearPinyinComposing(service)
            hostText = hostEdit.text.toString()
            hostStart = hostEdit.selectionStart
            hostEnd = hostEdit.selectionEnd
            hostWrites = host.emptyComposingWrites
        }
        assertEquals(-1, spanAfterCleanup)
        assertEquals("host original", hostText)
        assertEquals(2, hostStart)
        assertEquals(6, hostEnd)
        assertEquals(0, hostWrites)
    }
}

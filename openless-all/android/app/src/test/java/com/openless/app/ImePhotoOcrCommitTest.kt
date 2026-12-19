package com.openless.app

import android.app.Application
import android.content.ClipboardManager
import android.inputmethodservice.InputMethodService
import android.os.Looper
import android.text.Editable
import android.text.InputType
import android.text.Selection
import android.text.SpannableStringBuilder
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import java.time.Duration
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/**
 * Photo-input OCR commits often arrive after the capture card has released the
 * IME's input session. The text must be held instead of silently dropped, then
 * land in the original host editor when input restarts; a different editor or
 * an exhausted retry budget must fall back to the clipboard instead.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
class ImePhotoOcrCommitTest {
    private class Editor(service: OpenLessImeService, text: String = "") :
        BaseInputConnection(View(service), true) {
        val document = SpannableStringBuilder(text).apply { Selection.setSelection(this, length) }
        val commits = mutableListOf<String>()
        override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean {
            commits += text?.toString().orEmpty()
            return super.commitText(text, newCursorPosition)
        }
        override fun getEditable(): Editable = document
    }

    private fun buildService() = Robolectric.buildService(OpenLessImeService::class.java).get()

    private fun setField(service: OpenLessImeService, name: String, value: Any?) {
        OpenLessImeService::class.java.getDeclaredField(name).apply { isAccessible = true }.set(service, value)
    }

    @Suppress("UNCHECKED_CAST")
    private fun <T> field(service: OpenLessImeService, name: String): T? =
        OpenLessImeService::class.java.getDeclaredField(name).apply { isAccessible = true }.get(service) as T?

    private fun setConnection(service: OpenLessImeService, connection: InputConnection?) {
        InputMethodService::class.java.getDeclaredField("mStartedInputConnection")
            .apply { isAccessible = true }.set(service, connection)
    }

    private fun setEditorInfo(service: OpenLessImeService, info: EditorInfo?) {
        InputMethodService::class.java.getDeclaredField("mInputEditorInfo")
            .apply { isAccessible = true }.set(service, info)
    }

    private fun insertOcrOrCopy(service: OpenLessImeService, text: String) {
        OpenLessImeService::class.java.getDeclaredMethod("insertOcrOrCopy", String::class.java)
            .apply { isAccessible = true }.invoke(service, text)
    }

    private fun editorInfo(pkg: String, id: Int) = EditorInfo().apply {
        packageName = pkg
        fieldId = id
        inputType = InputType.TYPE_CLASS_TEXT
    }

    private fun clipboardText(service: OpenLessImeService): String? =
        service.getSystemService(ClipboardManager::class.java)?.primaryClip
            ?.getItemAt(0)?.text?.toString()

    @Test fun pendingOcrCommitLandsInSameEditorWhenInputRestarts() {
        val service = buildService()
        val host = Editor(service)
        setField(service, "photoCaptureEditor", "host.pkg" to 7)
        insertOcrOrCopy(service, "识别文字")
        assertEquals("识别文字", field<String>(service, "pendingOcrCommit"))
        assertEquals("", host.document.toString())

        setConnection(service, host)
        val info = editorInfo("host.pkg", 7)
        setEditorInfo(service, info)
        service.onStartInput(info, false)

        assertEquals(listOf("识别文字"), host.commits)
        assertEquals("识别文字", host.document.toString())
        assertNull(field<String>(service, "pendingOcrCommit"))
    }

    @Test fun pendingOcrCommitNeverWritesIntoAnotherEditor() {
        val service = buildService()
        val host = Editor(service)
        setField(service, "photoCaptureEditor", "host.pkg" to 7)
        insertOcrOrCopy(service, "识别文字")

        setConnection(service, host)
        // currentInputEditorInfo still names the original field; the actual
        // onStartInput callback announces a different field, which must win.
        setEditorInfo(service, editorInfo("host.pkg", 7))
        service.onStartInput(editorInfo("host.pkg", 9), false)

        assertTrue(host.commits.isEmpty())
        assertEquals("", host.document.toString())
        assertEquals("识别文字", clipboardText(service))
        assertNull(field<String>(service, "pendingOcrCommit"))
    }

    @Test fun pendingOcrCommitFallsBackToClipboardAfterRetryBudget() {
        val service = buildService()
        setField(service, "photoCaptureEditor", "host.pkg" to 7)
        insertOcrOrCopy(service, "识别文字")
        assertEquals("识别文字", field<String>(service, "pendingOcrCommit"))

        // 150 retries x 200ms = 30s budget (see OCR_COMMIT_MAX_RETRIES).
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(31_000))

        assertEquals("识别文字", clipboardText(service))
        assertNull(field<String>(service, "pendingOcrCommit"))
    }
}

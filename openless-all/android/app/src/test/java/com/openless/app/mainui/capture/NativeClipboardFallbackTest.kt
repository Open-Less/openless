package com.openless.app.mainui.capture

import android.app.Application
import android.content.ClipboardManager
import com.openless.app.CaptureFailureNotice
import com.openless.app.OpenLessAppContext
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.util.concurrent.FutureTask

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[33], application=Application::class, manifest=Config.NONE)
class NativeClipboardFallbackTest {
    private fun worker(text:String):String {
        val task=FutureTask { NativeCapturedInsertion.copyFallback(text) }
        Thread(task).start()
        return task.get()
    }
    @Test fun noEditorResultCopiesExactTextWithoutAccessibilityAndMarksClipboardSensitive() {
        val app=RuntimeEnvironment.getApplication() as Application
        OpenLessAppContext.initialize(app)
        val text="识别结果 \uD83D\uDE00"
        assertEquals("copied",worker(text))
        val clip=app.getSystemService(ClipboardManager::class.java).primaryClip!!
        assertEquals(text,clip.getItemAt(0).text.toString())
        assertTrue(clip.description.extras!!.getBoolean(android.content.ClipDescription.EXTRA_IS_SENSITIVE))
        assertEquals("unavailable",worker(""))
        assertEquals("unavailable",worker("x".repeat(131073)))
        assertEquals(text,app.getSystemService(ClipboardManager::class.java).primaryClip!!.getItemAt(0).text.toString())
    }
    @Test fun silentRecordingHasActionableNoticeInsteadOfGenericBrokenControlError() {
        val category=CaptureFailureNotice.category(IllegalStateException("no speech in the recording"),"CaptureFinishFailed")
        assertEquals("NoSpeech",category)
        assertTrue(CaptureFailureNotice.message(category).contains("未检测到语音"))
        assertEquals("CaptureFinishFailed",CaptureFailureNotice.category(IllegalStateException("no speech in the recording SECRET"),"CaptureFinishFailed"))
    }
    @Test fun diagnosticsNeverEchoProviderBodiesOrCredentials() {
        assertEquals("InsertionUnavailable",CaptureFailureNotice.category(IllegalStateException("strict captured accessibility insertion unavailable"),"CaptureFinishFailed"))
        val secret="Omni provider failed: HTTP 401 Bearer SECRET dictated-content"
        val category=CaptureFailureNotice.category(IllegalStateException(secret),"CaptureFinishFailed")
        assertEquals("ProviderFailed",category)
        assertFalse(CaptureFailureNotice.message(category).contains("SECRET"))
        assertEquals("CaptureFinishFailed",CaptureFailureNotice.category(IllegalStateException("unknown SECRET"),"CaptureFinishFailed"))
    }
}

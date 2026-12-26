package com.openless.app

import android.os.Looper
import android.os.SystemClock
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.LooperMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE)
@LooperMode(LooperMode.Mode.PAUSED)
class ImeToolCaptureDeadlineTest {
    @Test fun slowMountPreservesPrivateCaptureButNotExpiredSendOrRevokedOwner() {
        val main = shadowOf(Looper.getMainLooper())
        var active = true
        val port = ImeToolPort("1", { active }) { error("expired insertion") }
        val preview = port.previewTranslation("译文")
        main.idle()
        assertTrue(preview.get())
        val capture = port.capture()
        val send = port.finishTranslation()
        SystemClock.sleep(900) // Robolectric advances virtual time without draining the paused main queue.
        main.idle()
        assertEquals("", checkNotNull(capture.get()).state.getString("document"))
        assertFalse(send.get())
        val revoked = port.capture()
        active = false
        main.idle()
        assertNull(revoked.get())
    }
}

package com.openless.app

import android.content.Intent
import android.os.SystemClock
import android.view.View
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Opt-in real WindowManager traversal regression; no microphone, settings or editor writes. */
@RunWith(AndroidJUnit4::class)
class OverlayWindowRegistrationTest {
    @Test fun repeatedShowAndHideBeforeTraversalNeverOrphanAWindowOrRevokeItsControl() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("floatingOverlayAcceptance") == "true")
        val instrumentation=InstrumentationRegistry.getInstrumentation()
        val context=instrumentation.targetContext
        context.startActivity(Intent(context,MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        val deadline=SystemClock.uptimeMillis()+15000
        while(!com.openless.app.mainui.core.NativeRuntime.canRunOverlay() && SystemClock.uptimeMillis()<deadline) Thread.sleep(100)
        context.startService(Intent(context,OpenLessOverlayService::class.java).setAction(OpenLessOverlayService.ACTION_SHOW))
        instrumentation.waitForIdleSync()
        val service=OpenLessOverlayService.instance
        assertNotNull("Overlay must be enabled and permitted for this opt-in check",service)
        val rootField=OpenLessOverlayService::class.java.getDeclaredField("rootView").apply{isAccessible=true}
        var startId=10000
        fun action(action:String) {
            service!!.onStartCommand(Intent(context,OpenLessOverlayService::class.java).setAction(action),0,++startId)
        }
        instrumentation.runOnMainSync {
            repeat(3) {
                action(OpenLessOverlayService.ACTION_HIDE)
                action(OpenLessOverlayService.ACTION_SHOW)
                val root=rootField.get(service) as View
                assertFalse("First traversal must not run inside this main-thread callback",root.isAttachedToWindow)
                assertNotNull("WindowManager already owns this root",root.parent)
                repeat(3) { action(OpenLessOverlayService.ACTION_SHOW) }
                assertSame(root,rootField.get(service))
                assertTrue("Pending root must retain its touch/control binding",root.isEnabled)
                // HIDE must remove even this not-yet-attached WindowManager registration.
                action(OpenLessOverlayService.ACTION_HIDE)
                assertNull(root.parent)
            }
            action(OpenLessOverlayService.ACTION_SHOW)
        }
        instrumentation.waitForIdleSync()
        instrumentation.runOnMainSync {
            val root=rootField.get(service) as View
            assertTrue(root.isAttachedToWindow)
            assertTrue(root.isEnabled)
        }
        val dump=instrumentation.uiAutomation.executeShellCommand("dumpsys window windows").use { fd ->
            android.os.ParcelFileDescriptor.AutoCloseInputStream(fd).bufferedReader().use { it.readText() }
        }
        assertEquals("Count OS windows, not just our own registry",1,
            Regex("package=com\\.openless\\.app appop=SYSTEM_ALERT_WINDOW").findAll(dump).count())
    }
}
